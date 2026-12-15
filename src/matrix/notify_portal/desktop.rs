use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use matrix_sdk::ruma::OwnedRoomId;
use tokio::sync::mpsc::UnboundedSender;
use zbus::zvariant::Value;
use zbus::Connection;

use crate::matrix::notifications::{NoticeKind, Notification};
use crate::matrix::notify_actions::NotifEvent;
use crate::matrix::notify_actions::{buttons, parse, typed_reply, INLINE_REPLY};

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications"
)]
trait Notifications {
    // A non-zero `replaces_id` updates that notification in place.
    #[expect(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;

    async fn close_notification(&self, id: u32) -> zbus::Result<()>;

    async fn get_capabilities(&self) -> zbus::Result<Vec<String>>;

    #[zbus(signal)]
    async fn action_invoked(&self, id: u32, action_key: String) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
}

// A server can keep a notice and send no signal, so the wait for a press is capped.
const NOTICE_WAIT: std::time::Duration = std::time::Duration::from_hours(1);

// zbus waits forever by default, and a hung server would block the notification queue.
const CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

static NOTICE_BUS: tokio::sync::OnceCell<Connection> = tokio::sync::OnceCell::const_new();

async fn open_bus() -> zbus::Result<Connection> {
    zbus::connection::Builder::session()?
        .method_timeout(CALL_TIMEOUT)
        .build()
        .await
}

async fn notice_bus() -> zbus::Result<&'static Connection> {
    NOTICE_BUS.get_or_try_init(open_bus).await
}

#[derive(Debug, PartialEq, Eq)]
enum NoticeSignal {
    Other,
    Pressed,
    Gone,
}

fn notice_signal(id: u32, signal_id: u32, pressed: bool) -> NoticeSignal {
    match (signal_id == id, pressed) {
        (false, _) => NoticeSignal::Other,
        (true, true) => NoticeSignal::Pressed,
        (true, false) => NoticeSignal::Gone,
    }
}

// Maps live notification IDs to rooms for routing a click back. Shared by `Portal::show` and
// the action listener.
type RoomsById = Arc<Mutex<HashMap<u32, OwnedRoomId>>>;

// `default` is a click on the body. Without it GNOME Shell starts the launcher, which can open
// another profile.
fn notice_actions(button: &str) -> [&str; 4] {
    ["default", button, "download", button]
}

/// Posts a roomless notification (new version, verification request) on its own connection;
/// [`Portal`] needs a session. Its button sends once over `clicked`, which drops on a press, the
/// notice ending, a dropped receiver or [`NOTICE_WAIT`].
pub(crate) async fn show_update(
    summary: String,
    body: String,
    button: String,
    clicked: UnboundedSender<()>,
) -> zbus::Result<()> {
    let connection = notice_bus().await?;
    let proxy = NotificationsProxy::new(connection).await?;
    let mut presses = proxy.receive_action_invoked().await?;
    let mut closes = proxy.receive_notification_closed().await?;
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert(
        "desktop-entry",
        Value::from(crate::profile::desktop_entry()),
    );
    let actions = notice_actions(&button);
    let id = proxy
        .notify(
            "Breve",
            0,
            crate::config::APP_ID,
            &summary,
            &body,
            &actions,
            hints,
            -1,
        )
        .await?;

    let deadline = tokio::time::sleep(NOTICE_WAIT);
    tokio::pin!(deadline);
    loop {
        let signal = tokio::select! {
            () = clicked.closed() => break,
            () = &mut deadline => break,
            Some(press) = presses.next() => {
                press.args().ok().map(|args| notice_signal(id, args.id, true))
            }
            Some(close) = closes.next() => {
                close.args().ok().map(|args| notice_signal(id, args.id, false))
            }
            else => break,
        };
        match signal {
            Some(NoticeSignal::Pressed) => {
                clicked.send(()).ok();
                break;
            }
            Some(NoticeSignal::Gone) => break,
            Some(NoticeSignal::Other) | None => {}
        }
    }
    Ok(())
}

const MAX_LINES: usize = 5;

pub(crate) struct Portal {
    proxy: NotificationsProxy<'static>,
    last_id: HashMap<OwnedRoomId, u32>,
    lines: HashMap<OwnedRoomId, VecDeque<String>>,
    by_id: RoomsById,
    inline_reply: bool,
}

impl Portal {
    pub(crate) async fn connect(events: UnboundedSender<NotifEvent>) -> zbus::Result<Self> {
        let connection = notice_bus().await?;
        let proxy = NotificationsProxy::new(connection).await?;
        let by_id: RoomsById = Arc::new(Mutex::new(HashMap::new()));
        // On WSL a server that doesn't answer counts as absent, and the caller shows a Windows
        // toast instead.
        let capabilities = match proxy.get_capabilities().await {
            Err(error) if crate::support::wsl::is_wsl() => return Err(error),
            other => other,
        };
        let inline_reply =
            capabilities.is_ok_and(|caps| caps.iter().any(|cap| cap == INLINE_REPLY));

        crate::support::runtime::spawn_detached(listen(proxy.clone(), by_id.clone(), events));

        Ok(Self {
            proxy,
            last_id: HashMap::new(),
            lines: HashMap::new(),
            by_id,
            inline_reply,
        })
    }

    /// Updates the room's bubble with its recent lines. The app plays the sound: GNOME Shell
    /// ignores `sound-name`.
    pub(crate) async fn show(&mut self, notification: &Notification) {
        let room_id = &notification.room_id;
        let removal = notification.kind == NoticeKind::Removal;
        let replaces = if removal {
            0
        } else {
            standing_id(&mut self.last_id, &mut self.lines, &self.by_id, room_id)
        };
        let (summary, body) = bubble_text(&mut self.lines, notification);

        let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
        hints.insert(
            "desktop-entry",
            Value::from(crate::profile::desktop_entry()),
        );
        if notification.kind == (NoticeKind::Message { mention: true }) {
            hints.insert("urgency", Value::from(2u8));
        }
        // The main image is the message image, else the sender's avatar, and the app badge is the
        // room's. The compare and the synced write go to the blocking pool: the runtime has few
        // workers and sync runs on them.
        let (sender_icon, room_icon, picture) = {
            let room_id = room_id.clone();
            let sender = notification.sender_avatar.clone();
            let room = notification.room_avatar.clone();
            let picture = notification.message_image.clone();
            crate::support::runtime::spawn_blocking_tokio(move || {
                (
                    avatar_uri(&room_id, "sender", sender.as_ref()),
                    avatar_uri(&room_id, "room", room.as_ref()),
                    avatar_uri(&room_id, "picture", picture.as_ref()),
                )
            })
            .await
            .unwrap_or_default()
        };
        if let Some(path) = picture.as_ref().or(sender_icon.as_ref()) {
            hints.insert("image-path", Value::from(path.clone()));
        }
        let app_icon = room_icon
            .or_else(|| sender_icon.clone())
            .unwrap_or_default();

        let pairs = buttons(
            matches!(notification.kind, NoticeKind::Invite | NoticeKind::Removal),
            self.inline_reply,
            notification.kind == (NoticeKind::Call { ring: true }),
        );
        let actions: Vec<&str> = pairs
            .iter()
            .flat_map(|(key, label)| [*key, label.as_str()])
            .collect();
        match self
            .proxy
            .notify(
                "Breve", replaces, &app_icon, &summary, &body, &actions, hints, -1,
            )
            .await
        {
            Ok(id) => {
                if !removal {
                    self.last_id.insert(room_id.clone(), id);
                }
                crate::support::locks::lock(&self.by_id).insert(id, room_id.clone());
            }
            Err(error) => tracing::warn!(%error, "failed to post desktop notification"),
        }
    }

    pub(crate) async fn clear(&mut self, room_id: &OwnedRoomId) {
        self.lines.remove(room_id);
        if let Some(id) = self.last_id.remove(room_id) {
            crate::logging::warn_err(
                "failed to close notification",
                self.proxy.close_notification(id).await,
            );
            crate::support::locks::lock(&self.by_id).remove(&id);
        }
    }

    /// Closes every notification this session showed and drops the lines. A late press can't then
    /// act on the next account.
    pub(crate) async fn clear_all(&mut self) {
        let ids = standing_ids(&self.last_id, &self.by_id);
        self.last_id.clear();
        self.lines.clear();
        crate::support::locks::lock(&self.by_id).clear();
        for id in ids {
            crate::logging::warn_err(
                "failed to close notification",
                self.proxy.close_notification(id).await,
            );
        }
    }
}

// A message joins its room's recent lines. A removal keeps its own sentence and adds no line to
// the messages bubble.
fn bubble_text(
    lines: &mut HashMap<OwnedRoomId, VecDeque<String>>,
    notification: &Notification,
) -> (String, String) {
    if notification.kind == NoticeKind::Removal {
        return (notification.title.clone(), notification.body.clone());
    }
    let lines = lines.entry(notification.room_id.clone()).or_default();
    lines.push_back(notification.body.clone());
    while lines.len() > MAX_LINES {
        lines.pop_front();
    }
    let body = lines.iter().cloned().collect::<Vec<_>>().join("\n");
    let count = lines.len();
    let summary = if count > 1 {
        format!("{} ({count})", notification.title)
    } else {
        notification.title.clone()
    };
    (summary, body)
}

fn standing_ids(last_id: &HashMap<OwnedRoomId, u32>, routes: &RoomsById) -> Vec<u32> {
    let mut ids: Vec<u32> = last_id.values().copied().collect();
    ids.extend(crate::support::locks::lock(routes).keys().copied());
    ids.sort_unstable();
    ids.dedup();
    ids
}

// 0 means a new notification. A dismissed one has no route left, so its ID and lines are dropped
// and old lines don't come back, including on the lock screen.
fn standing_id(
    last_id: &mut HashMap<OwnedRoomId, u32>,
    lines: &mut HashMap<OwnedRoomId, VecDeque<String>>,
    routes: &RoomsById,
    room_id: &OwnedRoomId,
) -> u32 {
    let Some(id) = last_id.get(room_id).copied() else {
        return 0;
    };
    if crate::support::locks::lock(routes).contains_key(&id) {
        return id;
    }
    last_id.remove(room_id);
    lines.remove(room_id);
    0
}

// A new notification server counts IDs from 1 again, so an old ID would name a new notice.
fn forget_stale(routes: &RoomsById, tokens: &mut HashMap<u32, String>) {
    crate::support::locks::lock(routes).clear();
    tokens.clear();
}

// An `ActivationToken` arrives before the press it belongs to, and the press takes it.
async fn listen(
    proxy: NotificationsProxy<'static>,
    routes: RoomsById,
    events: UnboundedSender<NotifEvent>,
) {
    let mut stream = match proxy.inner().receive_all_signals().await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!(%error, "notification clicks won't reach Breve this session");
            return;
        }
    };
    let mut tokens: HashMap<u32, String> = HashMap::new();
    let mut owners = proxy.inner().receive_owner_changed().await.ok();
    loop {
        // An old notice from an ended session sends nothing on a press. A closed receiver must
        // therefore end the loop here, not only on a send.
        let wake = next_wake(&mut stream, owners.as_mut());
        let Some(wake) = crate::support::runtime::unless_closed(&events, wake).await else {
            break;
        };
        let message = match wake {
            Wake::Signal(Some(message)) => message,
            Wake::Signal(None) => break,
            Wake::OwnerChanged => {
                forget_stale(&routes, &mut tokens);
                continue;
            }
            Wake::OwnersEnded => {
                owners = None;
                continue;
            }
        };
        let header = message.header();
        let Some(member) = header.member() else {
            continue;
        };
        let body = message.body();
        let Some(event) = signal_to_event(member.as_str(), &body, &mut tokens, &routes) else {
            continue;
        };
        if events.send(event).is_err() {
            break;
        }
    }
}

enum Wake {
    Signal(Option<zbus::Message>),
    OwnerChanged,
    // The owners watch ended, but the signals go on.
    OwnersEnded,
}

async fn next_wake<S, O>(stream: &mut S, owners: Option<&mut O>) -> Wake
where
    S: futures_util::Stream<Item = zbus::Message> + Unpin,
    O: futures_util::Stream + Unpin,
{
    match owners {
        Some(owners) => tokio::select! {
            message = stream.next() => Wake::Signal(message),
            owner = owners.next() => owner.map_or(Wake::OwnersEnded, |_| Wake::OwnerChanged),
        },
        None => Wake::Signal(stream.next().await),
    }
}

// The token is taken even when the press routes nowhere.
fn signal_to_event(
    member: &str,
    body: &zbus::message::Body,
    tokens: &mut HashMap<u32, String>,
    routes: &RoomsById,
) -> Option<NotifEvent> {
    let (id, action) = match member {
        "ActivationToken" => {
            if let Ok((id, token)) = body.deserialize::<(u32, String)>() {
                tokens.insert(id, token);
            }
            return None;
        }
        "NotificationClosed" => {
            if let Ok((id, _reason)) = body.deserialize::<(u32, u32)>() {
                tokens.remove(&id);
                crate::support::locks::lock(routes).remove(&id);
            }
            return None;
        }
        "ActionInvoked" => {
            let (id, key) = body.deserialize::<(u32, String)>().ok()?;
            (id, parse(&key))
        }
        "NotificationReplied" => {
            let (id, text) = body.deserialize::<(u32, String)>().ok()?;
            (id, Some(typed_reply(&text)))
        }
        _ => return None,
    };
    let token = tokens.remove(&id);
    let room = crate::support::locks::lock(routes).get(&id).cloned();
    Some(NotifEvent {
        room_id: room?,
        action: action?,
        token,
    })
}

// A readable part plus a hash of the whole room ID, so `!a:b.c` and `!a_b:c` don't share a file.
fn cache_stem(room_id: &str) -> String {
    use std::hash::{Hash, Hasher};

    let readable: String = room_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(32)
        .collect();
    let mut hasher = std::hash::DefaultHasher::new();
    room_id.hash(&mut hasher);
    format!("{readable}_{:016x}", hasher.finish())
}

// Writes avatar `bytes` to a cache file per room, `kind` and picture, and returns its `file://`
// URI, or `None` with no bytes or a failed write. The shell caches icons by path, so a new picture
// gets a new path. The 0700 dir hides room-derived names from other users.
fn avatar_uri(room_id: &OwnedRoomId, kind: &str, bytes: Option<&Vec<u8>>) -> Option<String> {
    use std::hash::{Hash, Hasher};

    let bytes = bytes?;
    let dir = crate::support::paths::private_cache_dir("avatars")?;
    let mut hasher = std::hash::DefaultHasher::new();
    bytes.hash(&mut hasher);
    let prefix = format!("{}_{kind}_", cache_stem(room_id.as_str()));
    let name = format!("{prefix}{:016x}.img", hasher.finish());
    let path = dir.join(&name);
    if !file_has_bytes(&path, bytes) {
        crate::support::paths::write_private(&path, bytes).ok()?;
    }
    crate::support::paths::mark_handed(&path);
    drop_older(&dir, &prefix, &name);
    file_uri(&path)
}

// A `file://` URI with the path percent-encoded to keep a space or `#` in the cache path intact.
fn file_uri(path: &std::path::Path) -> Option<String> {
    match url::Url::from_file_path(path) {
        Ok(uri) => Some(uri.into()),
        Err(()) => None,
    }
}

// Removes files of `prefix` other than `keep`, which the room's bubble now shows.
fn drop_older(dir: &std::path::Path, prefix: &str, keep: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with(prefix) && name != keep {
            // Before the deletion, while the real path still resolves.
            crate::support::paths::unmark_handed(&entry.path());
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn file_has_bytes(path: &std::path::Path, bytes: &[u8]) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.len() == bytes.len() as u64)
        && std::fs::read(path).is_ok_and(|held| held == bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Skipped with no session bus, as in a bare container.
    #[tokio::test]
    async fn silent_server_times_out() {
        let Ok(connection) = open_bus().await else {
            return;
        };
        assert_eq!(connection.method_timeout(), Some(CALL_TIMEOUT));
    }

    // A deleted file left on the list would keep a name that the quit sweep treats as in use.
    #[test]
    fn older_avatar_leaves_handed_list() {
        let dir = tempfile::tempdir().expect("a folder");
        // Use the real path, so the list's entry and the check use one name.
        let dir = dir.path().canonicalize().expect("a real path");
        let (old, new) = (
            dir.join("room_icon_0001.img"),
            dir.join("room_icon_0002.img"),
        );
        let other = dir.join("other_icon_0001.img");
        for path in [&old, &new, &other] {
            std::fs::write(path, b"x").expect("a write");
            crate::support::paths::mark_handed(path);
        }
        super::drop_older(&dir, "room_icon_", "room_icon_0002.img");
        assert!(!old.exists());
        assert!(
            !crate::support::paths::is_handed(&old),
            "deleted file unlisted"
        );
        for kept in [&new, &other] {
            assert!(kept.exists());
            assert!(crate::support::paths::is_handed(kept));
        }
    }

    #[test]
    fn rooms_get_separate_cache_files() {
        let (one, two) = (super::cache_stem("!a:b.c"), super::cache_stem("!a_b:c"));
        assert_ne!(one, two);
        assert_eq!(one, super::cache_stem("!a:b.c"));
        assert!(one.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    }

    #[test]
    fn dismissed_notification_clears_lines() {
        let room = matrix_sdk::ruma::room_id!("!room:example.org").to_owned();
        let routes: RoomsById = Arc::new(Mutex::new(HashMap::from([(7, room.clone())])));
        let mut last_id = HashMap::from([(room.clone(), 7_u32)]);
        let mut lines = HashMap::from([(room.clone(), VecDeque::from(["old line".to_owned()]))]);

        assert_eq!(standing_id(&mut last_id, &mut lines, &routes, &room), 7);
        assert_eq!(lines[&room].len(), 1, "standing keeps lines");

        routes.lock().expect("the routes").remove(&7);
        assert_eq!(standing_id(&mut last_id, &mut lines, &routes, &room), 0);
        assert!(last_id.is_empty(), "the dead id goes");
        assert!(lines.is_empty(), "old lines gone");
    }

    #[test]
    fn new_owner_drops_stale_routes() {
        let room = matrix_sdk::ruma::room_id!("!room:example.org").to_owned();
        let routes: RoomsById = Arc::new(Mutex::new(HashMap::from([(7, room.clone())])));
        let mut tokens = HashMap::from([(7_u32, "token".to_owned())]);
        let mut last_id = HashMap::from([(room.clone(), 7_u32)]);
        let mut lines = HashMap::from([(room.clone(), VecDeque::from(["old".to_owned()]))]);
        forget_stale(&routes, &mut tokens);
        assert!(routes.lock().expect("the routes").is_empty());
        assert!(tokens.is_empty());
        assert_eq!(standing_id(&mut last_id, &mut lines, &routes, &room), 0);
        assert!(lines.is_empty());
    }

    #[test]
    fn removal_has_own_bubble() {
        let room = matrix_sdk::ruma::room_id!("!room:example.org").to_owned();
        let note = |body: &str, is_removal| Notification {
            room_id: room.clone(),
            title: "Book club".to_owned(),
            room_name: "Book club".to_owned(),
            body: body.to_owned(),
            kind: if is_removal {
                NoticeKind::Removal
            } else {
                NoticeKind::Message { mention: false }
            },
            sender_avatar: None,
            message_image: None,
            room_avatar: None,
            event_id: None,
            sender: String::new(),
            sender_id: String::new(),
            timestamp_ms: 0,
            content: String::new(),
            emote: false,
        };
        let mut lines = HashMap::new();
        bubble_text(&mut lines, &note("hello", false));
        let removal = bubble_text(&mut lines, &note("Bob removed you", true));
        assert_eq!(
            removal,
            ("Book club".to_owned(), "Bob removed you".to_owned())
        );
        assert_eq!(lines[&room], ["hello"], "removal adds no line");
        let next = bubble_text(&mut lines, &note("again", false));
        assert_eq!(
            next,
            ("Book club (2)".to_owned(), "hello\nagain".to_owned())
        );
    }

    #[test]
    fn sign_out_closes_each_once() {
        let one = matrix_sdk::ruma::room_id!("!one:example.org").to_owned();
        let two = matrix_sdk::ruma::room_id!("!two:example.org").to_owned();
        let last_id = HashMap::from([(one.clone(), 9_u32), (two.clone(), 4_u32)]);
        let routes: RoomsById = Arc::new(Mutex::new(HashMap::from([(9, one), (12, two)])));
        assert_eq!(standing_ids(&last_id, &routes), vec![4, 9, 12]);
        let none: RoomsById = Arc::new(Mutex::new(HashMap::new()));
        assert!(standing_ids(&HashMap::new(), &none).is_empty());
    }

    #[test]
    fn no_notification_replaces_nothing() {
        let room = matrix_sdk::ruma::room_id!("!quiet:example.org").to_owned();
        let routes: RoomsById = Arc::new(Mutex::new(HashMap::new()));
        let mut lines = HashMap::from([(room.clone(), VecDeque::from(["a line".to_owned()]))]);
        assert_eq!(
            standing_id(&mut HashMap::new(), &mut lines, &routes, &room),
            0
        );
        assert_eq!(lines[&room].len(), 1);
    }

    #[test]
    fn notice_body_acts_as_button() {
        let actions = notice_actions("Show");
        assert_eq!(actions[..], ["default", "Show", "download", "Show"]);
    }

    #[test]
    fn press_or_close_ends_notice() {
        assert_eq!(notice_signal(7, 7, true), NoticeSignal::Pressed);
        assert_eq!(notice_signal(7, 7, false), NoticeSignal::Gone);
        assert_eq!(notice_signal(7, 8, true), NoticeSignal::Other);
        assert_eq!(notice_signal(7, 8, false), NoticeSignal::Other);
    }

    #[test]
    fn avatar_uri_writes_private_cache() {
        let _dirs = crate::test_support::isolate_user_dirs();
        let room_id = OwnedRoomId::try_from("!privacyprobe:example.org").expect("room id");
        let bytes = vec![0u8; 4];

        let uri = avatar_uri(&room_id, "test", Some(&bytes)).expect("uri");

        // Room-derived file names must not be enumerable by other local users. The file therefore
        // lives in the 0700 app cache, not the shared tmp.
        let dir = crate::support::paths::private_cache_dir("avatars").expect("cache dir");
        let path = url::Url::parse(&uri)
            .expect("uri")
            .to_file_path()
            .expect("file uri");
        assert!(path.starts_with(&dir));
        assert!(path.is_file());

        std::fs::remove_file(path).ok();
    }

    #[test]
    fn icon_uri_encodes_path() {
        let path = std::path::Path::new("/home/a b/#cache/x.img");
        let uri = super::file_uri(path).expect("uri");
        assert_eq!(uri, "file:///home/a%20b/%23cache/x.img");
        let back = url::Url::parse(&uri)
            .expect("parse")
            .to_file_path()
            .expect("path");
        assert_eq!(back, path);
    }

    #[test]
    fn new_picture_removes_old_file() {
        let _dirs = crate::test_support::isolate_user_dirs();
        let room_id = OwnedRoomId::try_from("!iconprobe:example.org").expect("room id");
        let path = |uri: String| {
            url::Url::parse(&uri)
                .expect("uri")
                .to_file_path()
                .expect("file")
        };
        let first = path(avatar_uri(&room_id, "sender", Some(&vec![1u8; 4])).expect("uri"));
        let again = path(avatar_uri(&room_id, "sender", Some(&vec![1u8; 4])).expect("uri"));
        assert_eq!(first, again, "same picture, same path");
        let room = path(avatar_uri(&room_id, "room", Some(&vec![3u8; 4])).expect("uri"));
        let second = path(avatar_uri(&room_id, "sender", Some(&vec![2u8; 4])).expect("uri"));
        assert_ne!(first, second, "new picture, new path");
        assert!(
            !std::path::Path::new(&first).exists(),
            "old sender file removed"
        );
        assert!(std::path::Path::new(&room).is_file(), "another kind stays");
        std::fs::remove_file(second).ok();
        std::fs::remove_file(room).ok();
    }

    #[test]
    fn cache_file_holds_same_picture() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let path = dir.path().join("room_avatar.img");
        assert!(!super::file_has_bytes(&path, b"face"));
        std::fs::write(&path, b"face").expect("the file is written");
        assert!(super::file_has_bytes(&path, b"face"));
        assert!(!super::file_has_bytes(&path, b"fact"));
        assert!(!super::file_has_bytes(&path, b"a longer face"));
    }

    fn signal_body<B>(body: &B) -> zbus::message::Body
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        zbus::Message::signal(
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "ActionInvoked",
        )
        .and_then(|builder| builder.build(body))
        .expect("a signal")
        .body()
    }

    #[test]
    fn typed_reply_routes_with_token() {
        let room = matrix_sdk::ruma::room_id!("!room:example.org").to_owned();
        let routes: RoomsById = Arc::new(Mutex::new(HashMap::from([(7, room.clone())])));
        let mut tokens = HashMap::from([(7, "token".to_owned())]);
        let body = signal_body(&(7_u32, "hi".to_owned()));
        let event =
            signal_to_event("NotificationReplied", &body, &mut tokens, &routes).expect("an event");
        assert_eq!(event.room_id, room);
        assert_eq!(event.token.as_deref(), Some("token"));
        assert!(matches!(
            event.action,
            crate::matrix::notify_actions::NotifAction::ReplyText(ref text) if text == "hi"
        ));
        assert!(tokens.is_empty(), "token consumed");
    }

    #[test]
    fn press_without_route_takes_token() {
        let routes: RoomsById = Arc::default();
        let mut tokens = HashMap::from([(7, "token".to_owned())]);
        let body = signal_body(&(7_u32, "hi".to_owned()));
        assert!(signal_to_event("NotificationReplied", &body, &mut tokens, &routes).is_none());
        assert!(tokens.is_empty());
    }

    #[test]
    fn closed_notice_drops_route_token() {
        let room = matrix_sdk::ruma::room_id!("!room:example.org").to_owned();
        let routes: RoomsById = Arc::new(Mutex::new(HashMap::from([(7, room)])));
        let mut tokens = HashMap::from([(7, "token".to_owned())]);
        let body = signal_body(&(7_u32, 2_u32));
        assert!(signal_to_event("NotificationClosed", &body, &mut tokens, &routes).is_none());
        assert!(tokens.is_empty());
        assert!(routes.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn owner_signals_wake_listener() {
        let mut signals = futures_util::stream::pending::<zbus::Message>();
        let mut changed = futures_util::stream::iter([()]);
        let woke = next_wake(&mut signals, Some(&mut changed)).await;
        assert!(matches!(woke, Wake::OwnerChanged));
        let mut ended = futures_util::stream::empty::<()>();
        let woke = next_wake(&mut signals, Some(&mut ended)).await;
        assert!(matches!(woke, Wake::OwnersEnded));
    }

    #[tokio::test]
    async fn ended_signal_stream_wakes_none() {
        let mut signals = futures_util::stream::empty::<zbus::Message>();
        let woke = next_wake(&mut signals, None::<&mut futures_util::stream::Empty<()>>).await;
        assert!(matches!(woke, Wake::Signal(None)));
    }
}
