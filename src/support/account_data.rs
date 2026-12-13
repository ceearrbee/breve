//! An in-memory copy of one global account-data event that widgets read at once.
//! A write replaces the whole event on the homeserver, so it waits until the copy is known.

use std::cell::RefCell;
use std::thread::LocalKey;

use matrix_sdk::event_handler::EventHandlerHandle;
use matrix_sdk::ruma::events::{
    False, GlobalAccountDataEvent, GlobalAccountDataEventContent, StaticEventContent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::Client;
use serde::de::DeserializeOwned;
use serde::Serialize;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

pub(crate) trait Content:
    GlobalAccountDataEventContent
    + StaticEventContent<IsPrefix = False>
    + DeserializeOwned
    + Serialize
    + Clone
    + Default
    + Send
    + Sync
    + 'static
{
}

impl<C> Content for C where
    C: GlobalAccountDataEventContent
        + StaticEventContent<IsPrefix = False>
        + DeserializeOwned
        + Serialize
        + Clone
        + Default
        + Send
        + Sync
        + 'static
{
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Loaded<C> {
    Content(C),
    Missing,
    /// The read failed or the event doesn't parse, so the copy stays as it is.
    Unknown,
}

pub(crate) struct Synced<C> {
    content: C,
    known: bool,
    loading: bool,
    // Tracks the write in flight. Sync content waits during one: it can echo an older write.
    write: Write,
    missed_sync: bool,
    load_failures: u32,
    // Changes with each session, so a late answer from the last one is dropped.
    epoch: u64,
    client: Option<Client>,
    handler: Option<EventHandlerHandle>,
    // Runs on the GTK thread after each new copy.
    changed: Option<fn()>,
}

impl<C: Default> Default for Synced<C> {
    fn default() -> Self {
        Self {
            content: C::default(),
            known: false,
            loading: false,
            write: Write::Idle,
            missed_sync: false,
            load_failures: 0,
            epoch: 0,
            client: None,
            handler: None,
            changed: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    Idle,
    Running,
    /// An edit arrived mid-write, so the newest copy goes out next.
    RunningWithEdit,
}

#[derive(Debug, PartialEq, Eq)]
enum After {
    Again,
    Done,
    /// The homeserver didn't take the write, so the copy is no longer known.
    Failed,
    /// Written, but sync brought content during the write, so read the event again.
    Reload,
}

impl<C: Default> Synced<C> {
    // Takes a read's answer, ignoring it if `epoch` is stale. Returns whether the copy changed.
    fn adopt(&mut self, epoch: u64, loaded: Loaded<C>) -> bool {
        if epoch != self.epoch {
            return false;
        }
        self.loading = false;
        match loaded {
            Loaded::Content(content) => self.content = content,
            Loaded::Missing => self.content = C::default(),
            Loaded::Unknown => return false,
        }
        self.known = true;
        true
    }

    // Takes content from sync, except during a write, whose end reads the event again. Returns
    // whether the copy changed.
    fn adopt_synced(&mut self, epoch: u64, content: C) -> bool {
        if self.write != Write::Idle {
            self.missed_sync |= epoch == self.epoch;
            return false;
        }
        self.adopt(epoch, Loaded::Content(content))
    }

    // Whether a write can go out. With no client nothing goes out, and the copy alone takes
    // the edit.
    fn writable(&self) -> bool {
        self.known || self.client.is_none()
    }

    // Whether a write must start now. False while one is in flight. That write sends the newest
    // copy after its answer.
    fn begin_write(&mut self) -> bool {
        if self.write == Write::Idle {
            self.write = Write::Running;
            return true;
        }
        self.write = Write::RunningWithEdit;
        false
    }

    fn written(&mut self, epoch: u64, ok: bool) -> After {
        if epoch != self.epoch {
            return After::Done;
        }
        if !ok {
            self.write = Write::Idle;
            self.known = false;
            self.missed_sync = false;
            return After::Failed;
        }
        if self.write == Write::RunningWithEdit {
            self.write = Write::Running;
            return After::Again;
        }
        self.write = Write::Idle;
        if std::mem::take(&mut self.missed_sync) {
            // The copy lacks the synced content until the reload answers.
            self.known = false;
            return After::Reload;
        }
        After::Done
    }

    fn reset(&mut self) -> Option<(Client, EventHandlerHandle)> {
        self.epoch += 1;
        self.content = C::default();
        self.known = false;
        self.loading = false;
        self.write = Write::Idle;
        self.missed_sync = false;
        self.load_failures = 0;
        self.changed = None;
        let client = self.client.take();
        let handler = self.handler.take();
        client.zip(handler)
    }
}

pub(crate) type Cell<C> = LocalKey<RefCell<Synced<C>>>;

pub(crate) fn read<C: Content, T>(cell: &'static Cell<C>, f: impl FnOnce(&C) -> T) -> T {
    cell.with(|s| f(&s.borrow().content))
}

/// Whether an edit of `cell` can go out now. False starts a read.
pub(crate) fn writable<C: Content>(cell: &'static Cell<C>) -> bool {
    let writable = cell.with(|s| s.borrow().writable());
    if !writable {
        start_load(cell, Source::Store);
    }
    writable
}

/// Applies `f` to the copy and writes it to account data. Returns false with no change while the
/// copy isn't known, and a read starts. A failed write reloads the copy and tells the user.
pub(crate) fn edit<C: Content>(
    cell: &'static Cell<C>,
    what: &'static str,
    f: impl FnOnce(&mut C),
) -> bool {
    if !writable(cell) {
        tracing::warn!(what, "account data not loaded; change refused");
        return false;
    }
    let start = cell.with(|s| {
        let mut s = s.borrow_mut();
        f(&mut s.content);
        s.client.is_some() && s.begin_write()
    });
    if start {
        write(cell, what);
    }
    true
}

// Writes the copy until no edit waits. One write per cell is in flight. The homeserver gets
// the edits in order.
fn write<C: Content>(cell: &'static Cell<C>, what: &'static str) {
    let hold = crate::support::quit::hold();
    glib::spawn_future_local(async move {
        let _hold = hold;
        loop {
            let Some((client, epoch, content)) = cell.with(|s| {
                let s = s.borrow();
                s.client
                    .clone()
                    .map(|client| (client, s.epoch, s.content.clone()))
            }) else {
                return;
            };
            let result = crate::support::runtime::spawn_tokio_try(async move {
                client.account().set_account_data(content).await.map(drop)
            })
            .await;
            if let Err(error) = &result {
                tracing::warn!(what, %error, "account data write failed");
            }
            match cell.with(|s| s.borrow_mut().written(epoch, result.is_ok())) {
                After::Again => {}
                After::Done => return,
                After::Reload => {
                    start_load(cell, Source::Homeserver);
                    return;
                }
                After::Failed => {
                    start_load(cell, Source::Homeserver);
                    crate::support::widgets::toast_in_active_window(&gettextrs::gettext(
                        "Breve couldn't save the change",
                    ));
                    return;
                }
            }
        }
    });
}

/// Takes the session client, reads the event and follows it in sync. `changed` runs on the GTK
/// thread after each new copy.
pub(crate) fn attach<C: Content>(cell: &'static Cell<C>, client: Client, changed: fn()) {
    detach(cell);
    let (handler, mut updates) = watch::<C>(&client);
    let epoch = cell.with(|s| {
        let mut s = s.borrow_mut();
        s.client = Some(client);
        s.handler = Some(handler);
        s.changed = Some(changed);
        s.epoch
    });
    glib::spawn_future_local(async move {
        while let Some(content) = updates.recv().await {
            if cell.with(|s| s.borrow_mut().adopt_synced(epoch, content)) {
                changed();
            }
        }
    });
    start_load(cell, Source::Store);
}

/// Removes the handler and empties the copy.
pub(crate) fn detach<C: Content>(cell: &'static Cell<C>) {
    if let Some((client, handler)) = cell.with(|s| s.borrow_mut().reset()) {
        client.remove_event_handler(handler);
    }
}

/// Gives `cell` a client and no copy, the state before the first read answers.
#[cfg(test)]
pub(crate) fn hold_unloaded<C: Content>(cell: &'static Cell<C>, client: Client) {
    cell.with(|s| {
        let mut s = s.borrow_mut();
        s.reset();
        s.client = Some(client);
        // No read starts from a test.
        s.loading = true;
    });
}

// Reads the event in the background unless a read is running. The `changed` of [`attach`] runs
// after a new copy.
fn start_load<C: Content>(cell: &'static Cell<C>, source: Source) {
    let Some((client, epoch)) = cell.with(|s| {
        let mut s = s.borrow_mut();
        if s.loading {
            return None;
        }
        let client = s.client.clone()?;
        s.loading = true;
        Some((client, s.epoch))
    }) else {
        return;
    };
    glib::spawn_future_local(async move {
        let loaded =
            crate::support::runtime::spawn_tokio(
                async move { load_from::<C>(&client, source).await },
            )
            .await
            .unwrap_or(Loaded::Unknown);
        let failed = matches!(loaded, Loaded::Unknown);
        let (changed, retry) = cell.with(|s| {
            let mut s = s.borrow_mut();
            if s.epoch != epoch {
                return (None, None);
            }
            s.loading = false;
            if failed {
                s.load_failures = s.load_failures.saturating_add(1);
                return (None, Some(load_retry_pause(s.load_failures)));
            }
            s.load_failures = 0;
            (s.adopt(epoch, loaded).then_some(s.changed).flatten(), None)
        });
        if let Some(changed) = changed {
            changed();
        }
        if let Some(pause) = retry {
            glib::timeout_future(pause).await;
            // A sign-out in the pause made a new epoch, and the copy of the next session has
            // its own read.
            if cell.with(|s| s.borrow().epoch == epoch && !s.borrow().known) {
                start_load(cell, source);
            }
        }
    });
}

fn load_retry_pause(failures: u32) -> std::time::Duration {
    let exponent = failures.saturating_sub(1).min(16);
    std::time::Duration::from_secs(30)
        .saturating_mul(1 << exponent)
        .min(std::time::Duration::from_mins(10))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Store,
    /// `set_account_data` doesn't write the store, which can hold content older than a
    /// write until its echo syncs.
    Homeserver,
}

/// The event from the store, else from the homeserver. After a new sign-in the
/// store holds no account data until the first sync.
pub(crate) async fn load<C: Content>(client: &Client) -> Loaded<C> {
    load_from(client, Source::Store).await
}

async fn load_from<C: Content>(client: &Client, source: Source) -> Loaded<C> {
    if source == Source::Store {
        match client.account().account_data::<C>().await {
            Ok(Some(raw)) => return parsed(&raw),
            Ok(None) => {}
            Err(error) => tracing::warn!(%error, kind = C::TYPE, "account data: store read failed"),
        }
    }
    match client.account().fetch_account_data_static::<C>().await {
        Ok(Some(raw)) => parsed(&raw),
        Ok(None) => Loaded::Missing,
        Err(error) => {
            tracing::warn!(%error, kind = C::TYPE, "account data: fetch failed");
            Loaded::Unknown
        }
    }
}

fn parsed<C: Content>(raw: &Raw<C>) -> Loaded<C> {
    raw.deserialize().map_or_else(
        |error| {
            tracing::warn!(%error, kind = C::TYPE, "account data does not parse");
            Loaded::Unknown
        },
        Loaded::Content,
    )
}

/// Each new content of `C` that sync brings. The receiver ends when the handler is
/// removed.
pub(crate) fn watch<C: Content>(client: &Client) -> (EventHandlerHandle, UnboundedReceiver<C>) {
    let (tx, rx) = unbounded_channel();
    let handle = client.add_event_handler(move |event: GlobalAccountDataEvent<C>| {
        let tx = tx.clone();
        async move {
            // The receiver is gone after a sign-out, and nothing waits.
            tx.send(event.content).ok();
        }
    });
    (handle, rx)
}

#[cfg(test)]
mod tests {
    use super::{load, load_from, watch, After, Loaded, Source, Synced, Write};
    use matrix_sdk::ruma::events::macros::EventContent;
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde::{Deserialize, Serialize};
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, EventContent)]
    #[ruma_event(type = "io.github.ceearrbee.test_data", kind = GlobalAccountData)]
    struct TestEventContent {
        #[serde(default)]
        items: Vec<String>,
    }

    const PATH: &str = r"/account_data/io\.github\.ceearrbee\.test_data$";

    fn content(items: &[&str]) -> TestEventContent {
        TestEventContent {
            items: items.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    async fn remote(server: &MatrixMockServer, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(PATH))
            .respond_with(response)
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_copy_refuses_early_write() {
        let server = MatrixMockServer::new().await;
        let mut synced = Synced::<TestEventContent>::default();
        assert!(synced.writable(), "no client: the copy takes the edit");
        synced.client = Some(server.client_builder().build().await);
        assert!(!synced.writable());
        assert!(!synced.adopt(0, Loaded::Unknown));
        assert!(!synced.writable(), "refusal kept");
        assert!(synced.adopt(0, Loaded::Missing));
        assert!(synced.writable());
    }

    // The copy a write ends with lacks what sync brought during it. Edits are refused until the
    // reload answers, and a failed reload tries again.
    #[async_test]
    async fn test_copy_awaiting_reload_refuses_edit() {
        let server = MatrixMockServer::new().await;
        let mut synced = Synced::<TestEventContent> {
            client: Some(server.client_builder().build().await),
            ..Default::default()
        };
        assert!(synced.adopt(0, Loaded::Missing));
        assert!(synced.begin_write());
        assert!(!synced.adopt_synced(0, content(&["other"])));
        assert_eq!(synced.written(0, true), After::Reload);
        assert!(!synced.writable(), "the reload hasn't answered");

        assert!(synced.begin_write());
        assert!(!synced.adopt_synced(0, content(&["other"])));
        assert_eq!(synced.written(0, false), After::Failed);
        assert!(synced.adopt(0, Loaded::Missing));
        assert!(synced.begin_write());
        assert_eq!(
            synced.written(0, true),
            After::Done,
            "failed write ends wait"
        );
    }

    #[test]
    fn old_session_answer_dropped() {
        let mut synced = Synced::<TestEventContent>::default();
        let epoch = synced.epoch;
        synced.reset();
        assert!(!synced.adopt(epoch, Loaded::Content(content(&["old"]))));
        assert_eq!(synced.content, TestEventContent::default());
        assert!(!synced.known);
    }

    #[test]
    fn new_copy_replaces_old_one() {
        let mut synced = Synced::<TestEventContent>::default();
        assert!(synced.adopt(0, Loaded::Content(content(&["a"]))));
        assert!(synced.adopt(0, Loaded::Content(content(&["b"]))));
        assert_eq!(synced.content, content(&["b"]));
        assert!(synced.adopt(0, Loaded::Missing));
        assert_eq!(synced.content, TestEventContent::default());
    }

    #[test]
    fn reset_forgets_copy() {
        let mut synced = Synced::<TestEventContent>::default();
        synced.adopt(0, Loaded::Content(content(&["a"])));
        synced.reset();
        assert_eq!(synced.content, TestEventContent::default());
        assert!(!synced.known);
        assert_eq!(synced.epoch, 1);
    }

    #[test]
    fn failed_read_backs_off() {
        use super::load_retry_pause;
        use std::time::Duration;
        assert_eq!(load_retry_pause(1), Duration::from_secs(30));
        assert_eq!(load_retry_pause(2), Duration::from_mins(1));
        assert_eq!(load_retry_pause(9), Duration::from_mins(10));
        assert_eq!(load_retry_pause(u32::MAX), Duration::from_mins(10));
    }

    #[test]
    fn writes_serialized_newer_edit_waits() {
        let mut synced = Synced::<TestEventContent>::default();
        assert!(synced.begin_write(), "the first write goes");
        assert!(!synced.begin_write(), "second edit waits");
        assert_eq!(
            synced.written(0, true),
            After::Again,
            "newer copy goes next"
        );
        assert_eq!(synced.written(0, true), After::Done);
        assert_eq!(synced.write, Write::Idle);
        assert!(synced.begin_write(), "write allowed again");
    }

    #[test]
    fn echo_during_write_ignored() {
        let mut synced = Synced::<TestEventContent>::default();
        synced.adopt(0, Loaded::Content(content(&["a"])));
        synced.content = content(&["a", "b"]);
        assert!(synced.begin_write());
        assert!(
            !synced.adopt_synced(0, content(&["a"])),
            "ignored during write"
        );
        assert_eq!(synced.content, content(&["a", "b"]));
        assert_eq!(synced.written(0, true), After::Reload, "reload after write");
        assert_eq!(synced.written(0, true), After::Done, "only once");
        assert!(synced.adopt_synced(0, content(&["a", "b", "c"])));
        assert_eq!(synced.content, content(&["a", "b", "c"]));
    }

    #[test]
    fn failed_write_makes_copy_unknown() {
        let mut synced = Synced::<TestEventContent>::default();
        synced.adopt(0, Loaded::Content(content(&["a"])));
        assert!(synced.begin_write());
        assert!(!synced.begin_write());
        assert_eq!(synced.written(0, false), After::Failed);
        assert!(!synced.known, "copy reloaded");
        assert_eq!(synced.write, Write::Idle);
    }

    #[test]
    fn old_session_write_ends_quietly() {
        let mut synced = Synced::<TestEventContent>::default();
        assert!(synced.begin_write());
        synced.reset();
        assert_eq!(synced.written(0, false), After::Done);
        assert_eq!(synced.write, Write::Idle, "reset ends write");
    }

    #[async_test]
    async fn test_empty_store_reads_homeserver() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({"items": ["a"]})),
        )
        .await;
        assert_eq!(
            load::<TestEventContent>(&client).await,
            Loaded::Content(content(&["a"]))
        );
    }

    #[async_test]
    async fn test_absent_event_is_missing() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(
            &server,
            ResponseTemplate::new(404)
                .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no"})),
        )
        .await;
        assert_eq!(load::<TestEventContent>(&client).await, Loaded::Missing);
    }

    #[async_test]
    async fn test_failed_fetch_is_unknown() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(
            &server,
            ResponseTemplate::new(500)
                .set_body_json(json!({"errcode": "M_UNKNOWN", "error": "down"})),
        )
        .await;
        assert_eq!(load::<TestEventContent>(&client).await, Loaded::Unknown);
    }

    #[async_test]
    async fn test_unparsable_content_is_unknown() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({"items": "not a list"})),
        )
        .await;
        assert_eq!(load::<TestEventContent>(&client).await, Loaded::Unknown);
    }

    #[async_test]
    async fn test_store_answers_without_fetch() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_custom_global_account_data(json!({
                    "type": "io.github.ceearrbee.test_data",
                    "content": {"items": ["synced"]}
                }));
            })
            .await;
        // No GET is mounted, so a fetch fails and reads as unknown.
        assert_eq!(
            load::<TestEventContent>(&client).await,
            Loaded::Content(content(&["synced"]))
        );
    }

    #[async_test]
    async fn test_reload_after_write_reads_homeserver() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_custom_global_account_data(json!({
                    "type": "io.github.ceearrbee.test_data",
                    "content": {"items": ["older"]}
                }));
            })
            .await;
        remote(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({"items": ["written"]})),
        )
        .await;
        // The store has no echo of the write yet, but the homeserver has the write.
        assert_eq!(
            load_from::<TestEventContent>(&client, Source::Homeserver).await,
            Loaded::Content(content(&["written"]))
        );
    }

    #[async_test]
    async fn test_sync_notifies_watcher() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let (handle, mut updates) = watch::<TestEventContent>(&client);
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_custom_global_account_data(json!({
                    "type": "io.github.ceearrbee.test_data",
                    "content": {"items": ["from another device"]}
                }));
            })
            .await;
        assert_eq!(
            updates.try_recv().ok(),
            Some(content(&["from another device"]))
        );

        client.remove_event_handler(handle);
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_custom_global_account_data(json!({
                    "type": "io.github.ceearrbee.test_data",
                    "content": {"items": ["after"]}
                }));
            })
            .await;
        assert!(updates.try_recv().is_err(), "the handler is gone");
    }
}
