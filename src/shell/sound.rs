//! Event sounds from the user's freedesktop sound theme (no bundled audio), off by default.
//! `gtk::MediaFile` plays them, as GNOME Shell ignores the `sound-name` hint.

use crate::support::i18n::N_;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    MessageIn,
    MessageSent,
    /// Message that names the user or matches a keyword.
    Mention,
    InviteIn,
    SendFailed,
    CallIn,
}

impl Event {
    // True for events that come from another user. The user's own actions are not alerts.
    fn is_alert(self) -> bool {
        match self {
            Self::MessageIn | Self::Mention | Self::InviteIn | Self::CallIn => true,
            Self::MessageSent | Self::SendFailed => false,
        }
    }

    // Each name must exist in the `freedesktop` fallback theme.
    fn sound_name(self) -> &'static str {
        match self {
            Self::MessageIn => "message-new-instant",
            Self::MessageSent | Self::InviteIn => "message",
            Self::Mention => "window-attention",
            Self::SendFailed => "dialog-error",
            Self::CallIn => "phone-incoming-call",
        }
    }
}

/// True when the pending invite count rose. The first count has no previous value and no cue.
pub(crate) fn invite_cue_due(previous: Option<u32>, now: u32) -> bool {
    previous.is_some_and(|previous| now > previous)
}

const FALLBACK_THEME: &str = "freedesktop";

// Sound-theme file types, in order of preference.
const SOUND_EXTENSIONS: [&str; 3] = ["oga", "ogg", "wav"];

// Candidate paths for the sound `name` from the user's theme, then the fallback. Each theme is
// searched in its stereo profile, then at its root, across `data_dirs` (user directory first).
fn sound_candidates(name: &str, theme: &str, data_dirs: &[PathBuf]) -> Vec<PathBuf> {
    let theme = theme.trim();
    let mut themes = Vec::new();
    // Theme must be one path component. Separators and `..` could escape the data dir.
    if !theme.is_empty() && !theme.contains(['/', '\\']) && theme != ".." && theme != "." {
        themes.push(theme);
    }
    if theme != FALLBACK_THEME {
        themes.push(FALLBACK_THEME);
    }
    let mut found = Vec::new();
    for theme in themes {
        for dir in data_dirs.iter().filter(|dir| dir.is_absolute()) {
            let root = dir.join("sounds").join(theme);
            for place in [root.join("stereo"), root] {
                for extension in SOUND_EXTENSIONS {
                    found.push(place.join(format!("{name}.{extension}")));
                }
            }
        }
    }
    found
}

fn data_dirs() -> Vec<PathBuf> {
    std::iter::once(glib::user_data_dir())
        .chain(glib::system_data_dirs())
        .collect()
}

// The desktop sound theme and whether event sounds are on. GTK reads both from
// `org.gnome.desktop.sound`, through the portal in a sandbox.
fn desktop_sounds() -> (String, bool) {
    use gtk::prelude::ObjectExt;
    let Some(settings) = gtk::Settings::default() else {
        return (FALLBACK_THEME.to_owned(), true);
    };
    let theme = settings
        .property::<Option<String>>("gtk-sound-theme-name")
        .unwrap_or_default();
    (theme, settings.property::<bool>("gtk-enable-event-sounds"))
}

// First file for the sound `name`, or `None` if the desktop turned event sounds off.
fn resolve_name(name: &str) -> Option<PathBuf> {
    let (theme, enabled) = desktop_sounds();
    if !enabled {
        return None;
    }
    sound_candidates(name, &theme, &data_dirs())
        .into_iter()
        .find(|path| path.is_file())
}

thread_local! {
    // The cue that plays now, held so playback doesn't stop. Use it on the main thread only.
    static PLAYER: std::cell::RefCell<Option<gtk::MediaFile>> = const { std::cell::RefCell::new(None) };
    // Set at quit, so a cue that starts later is not held.
    static RELEASED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_CUE: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

// Shortest time between two cues. A burst, such as after waking from suspend, plays one.
const CUE_GAP: std::time::Duration = std::time::Duration::from_secs(1);

fn too_soon(last: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    last.is_some_and(|last| now.saturating_duration_since(last) < CUE_GAP)
}

// Only a cue that plays updates `last`.
fn admit(last: &std::cell::Cell<Option<std::time::Instant>>, now: std::time::Instant) -> bool {
    if too_soon(last.get(), now) {
        return false;
    }
    last.set(Some(now));
    true
}

fn silenced(event: Event, do_not_disturb: bool) -> bool {
    do_not_disturb && event.is_alert()
}

/// Plays the theme sound for `event` at low volume. A missing sound is skipped. The caller checks
/// the event's setting.
pub(crate) fn play(event: Event) {
    if silenced(event, crate::support::do_not_disturb::is_on()) {
        return;
    }
    if let Some(path) =
        LAST_CUE.with(|last| admitted_path(last, now(), || resolve_name(event.sound_name())))
    {
        play_path(path);
    }
}

/// Plays the sound `name` from the user's theme for a contact cue. Skipped if the theme lacks
/// it. Do Not Disturb silences it, like an incoming message cue.
pub(crate) fn play_named(name: &str) {
    if silenced(Event::MessageIn, crate::support::do_not_disturb::is_on()) {
        return;
    }
    if let Some(path) = LAST_CUE.with(|last| admitted_path(last, now(), || resolve_name(name))) {
        play_path(path);
    }
}

fn now() -> std::time::Instant {
    std::time::Instant::now()
}

// Path of a cue the throttle admits. A cue with no file doesn't take the throttle's slot.
fn admitted_path(
    last: &std::cell::Cell<Option<std::time::Instant>>,
    now: std::time::Instant,
    resolve: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if too_soon(last.get(), now) {
        return None;
    }
    let path = resolve()?;
    admit(last, now).then_some(path)
}

fn play_path(path: PathBuf) {
    use gtk::prelude::MediaStreamExt;

    let media = crate::support::media::open_path(path);
    media.set_volume(0.6);
    hold(&media);
    media.play();
}

// Holds `media` in [`PLAYER`] until it ends or fails, then releases it. An idle player keeps its
// media pipeline and threads alive.
fn hold(media: &gtk::MediaFile) {
    use glib::object::ObjectExt;
    use gtk::prelude::MediaStreamExt;

    let done = |media: &gtk::MediaFile| {
        if media.is_ended() || media.error().is_some() {
            // Release later, not inside the player's own signal.
            let media = media.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(media) = media.upgrade() {
                    release(&media);
                }
            });
        }
    };
    if RELEASED.get() {
        crate::support::media::retire(media.clone());
        return;
    }
    media.connect_ended_notify(done);
    media.connect_error_notify(done);
    // Retire a cue that is still playing instead of dropping it while its pause is queued.
    if let Some(older) = PLAYER.with(|player| player.replace(Some(media.clone()))) {
        crate::support::media::retire(older);
    }
}

// Empties [`PLAYER`] if it holds `media`. A newer cue stays.
fn release(media: &gtk::MediaFile) {
    let gone = PLAYER.with(|player| player.borrow_mut().take_if(|held| held == media));
    if let Some(gone) = gone {
        crate::support::media::retire(gone);
    }
}

/// Releases the cue that is playing. Call it at quit while GTK still runs, or the thread-local
/// drops the player in the process's exit handlers.
pub(crate) fn release_at_quit() {
    RELEASED.set(true);
    if let Some(gone) = PLAYER.with(std::cell::RefCell::take) {
        crate::support::media::retire(gone);
    }
}

/// Cues a contact can use, as (sound-theme name, label). Names exist in the `freedesktop` theme.
pub(crate) const CONTACT_SOUNDS: [(&str, &str); 6] = [
    ("message", N_("A message")),
    ("message-new-instant", N_("A new message")),
    ("bell", N_("A bell")),
    ("complete", N_("A chime")),
    ("dialog-information", N_("A note")),
    ("device-added", N_("A click")),
];

/// `None` for a name this build doesn't offer.
pub(crate) fn contact_sound_label(name: &str) -> Option<&'static str> {
    CONTACT_SOUNDS
        .iter()
        .find(|(id, _)| *id == name)
        .map(|(_, label)| *label)
}

/// Picks the message cue from the contact's cue, then the room's. A name this build doesn't
/// offer is ignored. `None` means the shared cue.
pub(crate) fn message_cue(person: Option<&str>, room: Option<&str>) -> Option<&'static str> {
    [person, room]
        .into_iter()
        .flatten()
        .find_map(|name| CONTACT_SOUNDS.iter().find(|(id, _)| *id == name))
        .map(|(id, _)| *id)
}

pub(crate) fn muted_for_focused_room(
    notifying_room: &str,
    focused_room: Option<&str>,
    window_active: bool,
) -> bool {
    window_active && focused_room == Some(notifying_room)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttled_cue_skips_lookup() {
        let last = std::cell::Cell::new(None);
        let start = std::time::Instant::now();
        assert_eq!(admitted_path(&last, start, || None), None);
        assert_eq!(last.get(), None);
        let found = admitted_path(&last, start, || Some(PathBuf::from("/a.oga")));
        assert_eq!(found, Some(PathBuf::from("/a.oga")));
        let soon = start + std::time::Duration::from_millis(300);
        let looked = std::cell::Cell::new(false);
        let throttled = admitted_path(&last, soon, || {
            looked.set(true);
            Some(PathBuf::from("/b.oga"))
        });
        assert_eq!(throttled, None);
        assert!(!looked.get(), "no lookup while throttled");
    }

    #[test]
    fn cue_within_one_second_silent() {
        let start = std::time::Instant::now();
        assert!(!too_soon(None, start));
        assert!(too_soon(
            Some(start),
            start + std::time::Duration::from_millis(300)
        ));
        assert!(!too_soon(Some(start), start + CUE_GAP));
    }

    #[test]
    fn steady_stream_one_cue_second() {
        let start = std::time::Instant::now();
        let last = std::cell::Cell::new(None);
        let at = |ms| start + std::time::Duration::from_millis(ms);
        let played: Vec<bool> = [0, 900, 1_800, 2_700, 3_600]
            .into_iter()
            .map(|ms| admit(&last, at(ms)))
            .collect();
        assert_eq!(played, [true, false, true, false, true]);
    }

    #[test]
    fn dnd_silences_incoming_only() {
        for event in [
            Event::MessageIn,
            Event::Mention,
            Event::InviteIn,
            Event::CallIn,
        ] {
            assert!(silenced(event, true), "{event:?}");
            assert!(!silenced(event, false), "{event:?}");
        }
        for event in [Event::MessageSent, Event::SendFailed] {
            assert!(!silenced(event, true), "own action: {event:?}");
        }
    }

    #[test]
    fn sound_follows_theme_then_dirs() {
        let dirs = [
            PathBuf::from("/home/u/.local/share"),
            PathBuf::from("/usr/share"),
        ];
        let candidates = sound_candidates("bell", "ocean", &dirs);
        assert_eq!(
            candidates.first(),
            Some(&PathBuf::from(
                "/home/u/.local/share/sounds/ocean/stereo/bell.oga"
            )),
            "user data theme first"
        );
        let ocean_last = candidates
            .iter()
            .rposition(|path| path.starts_with("/usr/share/sounds/ocean"));
        let fallback_first = candidates
            .iter()
            .position(|path| path.starts_with("/home/u/.local/share/sounds/freedesktop"));
        assert!(ocean_last < fallback_first, "fallback last");
        assert!(candidates.contains(&PathBuf::from(
            "/usr/share/sounds/freedesktop/stereo/bell.oga"
        )));
        assert!(candidates.contains(&PathBuf::from("/usr/share/sounds/ocean/bell.wav")));
    }

    #[test]
    fn sound_rejects_path_relative_dirs() {
        let dirs = [PathBuf::from("relative"), PathBuf::from("/usr/share")];
        for theme in ["../../etc", "a/b", "..", "", "  "] {
            let candidates = sound_candidates("bell", theme, &dirs);
            assert!(
                candidates
                    .iter()
                    .all(|path| path.starts_with("/usr/share/sounds/freedesktop")),
                "{theme}: {candidates:?}"
            );
        }
        let once = sound_candidates("bell", "freedesktop", &dirs);
        assert_eq!(once.len(), 2 * SOUND_EXTENSIONS.len());
    }

    // Names in the `freedesktop` sound theme. Every cue in this build must be one of them.
    const SHIPPED: [&str; 9] = [
        "message-new-instant",
        "message",
        "window-attention",
        "dialog-error",
        "bell",
        "complete",
        "dialog-information",
        "device-added",
        "phone-incoming-call",
    ];

    #[test]
    fn every_cue_in_sound_theme() {
        for event in [
            Event::MessageIn,
            Event::MessageSent,
            Event::Mention,
            Event::InviteIn,
            Event::SendFailed,
            Event::CallIn,
        ] {
            let name = event.sound_name();
            assert!(SHIPPED.contains(&name), "{name} not in theme");
        }
        // The theme has no `message-sent-instant`.
        assert_ne!(Event::MessageSent.sound_name(), "message-sent-instant");
        for name in CONTACT_SOUNDS {
            assert!(SHIPPED.contains(&name.0), "{} is not in the theme", name.0);
        }
    }

    #[test]
    fn person_cue_before_room_cue() {
        assert_eq!(message_cue(Some("bell"), Some("complete")), Some("bell"));
        assert_eq!(message_cue(None, Some("complete")), Some("complete"));
        assert_eq!(message_cue(Some("bell"), None), Some("bell"));
        assert_eq!(message_cue(None, None), None);
        assert_eq!(
            message_cue(Some("a-sound-we-never-offer"), Some("complete")),
            Some("complete"),
            "falls back to room"
        );
        assert_eq!(message_cue(Some("nothing"), Some("else")), None);
    }

    #[test]
    fn mention_not_plain_message_cue() {
        assert_ne!(Event::Mention.sound_name(), Event::MessageIn.sound_name());
    }

    #[test]
    fn invite_chimes_on_arrival() {
        assert!(!invite_cue_due(None, 3));
        assert!(invite_cue_due(Some(0), 1));
        assert!(invite_cue_due(Some(2), 3));
        assert!(!invite_cue_due(Some(3), 2));
        assert!(!invite_cue_due(Some(1), 1));
        assert!(!invite_cue_due(Some(0), 0));
    }

    fn held() -> Option<gtk::MediaFile> {
        PLAYER.with(|player| player.borrow().clone())
    }

    #[test]
    fn quit_releases_player() {
        use gtk::prelude::MediaStreamExt;
        skip_without_gtk!();
        let media = gtk::MediaFile::new();
        hold(&media);
        release_at_quit();
        assert_eq!(held(), None, "thread-local holds cue");
        assert!(!media.is_playing());
        let late = gtk::MediaFile::new();
        hold(&late);
        assert_eq!(held(), None, "cue held after release");
    }

    #[test]
    fn ended_cue_releases_its_player() {
        use gtk::prelude::MediaStreamExt;
        skip_without_gtk!();
        let media = gtk::MediaFile::new();
        hold(&media);
        assert_eq!(held(), Some(media.clone()));
        media.stream_prepared(true, false, false, 0);
        media.stream_ended();
        crate::test_support::pump();
        assert_eq!(held(), None);
    }

    #[test]
    fn failed_cue_releases_its_player() {
        use gtk::prelude::MediaStreamExtManual;
        skip_without_gtk!();
        let media = gtk::MediaFile::new();
        hold(&media);
        media.set_error(glib::Error::new(glib::FileError::Noent, "gone"));
        crate::test_support::pump();
        assert_eq!(held(), None);
    }

    // The older cue is paused, not dropped mid-play and not muted. The sound server would keep the
    // mute for the next cue.
    #[test]
    fn newer_cue_retires_older_one() {
        use gtk::prelude::MediaStreamExt;
        skip_without_gtk!();
        let older = gtk::MediaFile::new();
        hold(&older);
        hold(&gtk::MediaFile::new());
        assert!(!older.is_playing(), "older cue retired");
        assert!(!older.is_muted());
    }

    #[test]
    fn older_cue_end_leaves_newer_held() {
        use gtk::prelude::MediaStreamExt;
        skip_without_gtk!();
        let older = gtk::MediaFile::new();
        let newer = gtk::MediaFile::new();
        hold(&older);
        hold(&newer);
        older.stream_prepared(true, false, false, 0);
        older.stream_ended();
        crate::test_support::pump();
        assert_eq!(held(), Some(newer));
    }

    #[test]
    fn incoming_mutes_focused_room_only() {
        assert!(muted_for_focused_room(
            "!a:example.org",
            Some("!a:example.org"),
            true
        ));
        // A chime plays when the room matches but the window isn't focused.
        assert!(!muted_for_focused_room(
            "!a:example.org",
            Some("!a:example.org"),
            false
        ));
        assert!(!muted_for_focused_room(
            "!a:example.org",
            Some("!b:example.org"),
            true
        ));
        assert!(!muted_for_focused_room("!a:example.org", None, true));
    }
}
