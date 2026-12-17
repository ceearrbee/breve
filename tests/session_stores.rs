// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Guards the process-wide stores. A `static` with a `Mutex` or `RefCell` outlives a session; it must be a
//! `Scoped` or `LocalScoped` store from `support::session_scope`, or be listed below with its clear or reason.

use std::path::{Path, PathBuf};

enum Kept {
    // Call that clears the store at session end, or at sign-out for a store that an expiry keeps
    // for the same account. The test looks for it under `src/application/`.
    ClearedBy(&'static str),
    // Lives for the whole run; the reason says why the next account learns nothing from it.
    Process(&'static str),
}

use Kept::{ClearedBy, Process};

const UI: &str = "it holds windows, widgets or a timer for the UI, not account data";
const PACE: &str = "it paces requests to a host, keyed by host and not by account";
const ONE_WRITE: &str =
    "a lock: one write at a time, and a held entry belongs to a write in progress";
const DEVICE: &str = "a setting of this device, not of an account";
const MEDIA_VERDICT: &str = "crate::models::forget_all_media_failures";

const LISTED: &[(&str, &str, Kept)] = &[
    ("src/dialogs/crop/mod.rs", "CROPPING", Process(UI)),
    ("src/matrix/heartbeat.rs", "RESTARTING", Process(ONE_WRITE)),
    ("src/moderation/bot/list.rs", "WRITING", Process(ONE_WRITE)),
    (
        "src/roster/space_view/manage_detail.rs",
        "BANNING",
        Process(ONE_WRITE),
    ),
    ("src/roster/invite.rs", "RESPONDING", Process(ONE_WRITE)),
    ("src/appearance/mod.rs", "MOTION_WAITERS", Process(UI)),
    ("src/appearance/zoom.rs", "ROOM_ZOOM", Process(DEVICE)),
    ("src/appearance/zoom.rs", "APP_ZOOM_TIMER", Process(UI)),
    (
        "src/appearance/zoom.rs",
        "APP_ZOOM_PENDING",
        Process(DEVICE),
    ),
    (
        "src/application/performance.rs",
        "MACHINE",
        Process("facts about this machine, probed once"),
    ),
    (
        "src/application/restore.rs",
        "OPENING",
        Process("the abort handle of the newest session restore; it holds no account data"),
    ),
    (
        "src/application/route.rs",
        "PENDING",
        Process("addresses the desktop sent before a window opened"),
    ),
    (
        "src/chat/drafts/mod.rs",
        "DRAFTS",
        ClearedBy("crate::chat::clear_drafts"),
    ),
    (
        "src/chat/drafts/mod.rs",
        "DIRTY",
        ClearedBy("crate::chat::clear_drafts"),
    ),
    (
        "src/chat/drafts/mod.rs",
        "FAILS",
        ClearedBy("crate::chat::clear_drafts"),
    ),
    (
        "src/chat/drafts/mod.rs",
        "CLIENT",
        ClearedBy("crate::chat::clear_drafts"),
    ),
    (
        "src/chat/voice/kept/mod.rs",
        "STORE",
        ClearedBy("crate::chat::clear_drafts"),
    ),
    (
        "src/chat/voice/kept/mod.rs",
        "KEYS",
        ClearedBy("crate::chat::clear_drafts"),
    ),
    (
        "src/chat/voice/failed_send.rs",
        "SENDING",
        ClearedBy("crate::chat::clear_drafts"),
    ),
    (
        "src/settings/stamps.rs",
        "UNSEEN",
        Process("change times of this device's settings, not yet written; settings are per device"),
    ),
    (
        "src/chat/row/actions/media.rs",
        "OPENING",
        Process("a guard: an entry belongs to a download in progress, keyed by the media"),
    ),
    (
        "src/chat/stickers/personal.rs",
        "PERSONAL_EDIT",
        Process(ONE_WRITE),
    ),
    (
        "src/chat/stickers/pending.rs",
        "PENDING",
        ClearedBy("crate::chat::clear_sticker_removals"),
    ),
    ("src/chat_window/recording_close.rs", "PENDING", Process(UI)),
    ("src/chat_window/recording_close.rs", "ASKING", Process(UI)),
    ("src/chat_window/tab_icon.rs", "RENDERER", Process(UI)),
    ("src/settings/home_thread.rs", "MIRROR", Process(DEVICE)),
    (
        "src/support/surfaces/mod.rs",
        "SERVICE",
        Process("the string editor socket, in builds with string-pick only"),
    ),
    (
        "src/contacts/mod.rs",
        "STORE",
        ClearedBy("crate::contacts::clear_client"),
    ),
    (
        "src/saved/mod.rs",
        "STORE",
        ClearedBy("crate::saved::clear_client"),
    ),
    ("src/dialogs/about/mod.rs", "LAND", Process(UI)),
    (
        "src/dialogs/room_export/live.rs",
        "RUNNING",
        Process("the stop flags of running exports, which a quit waits for"),
    ),
    (
        "src/domain/recent_emoji.rs",
        "STORE",
        ClearedBy("crate::domain::recent_emoji::clear_client"),
    ),
    (
        "src/domain/spaces_store.rs",
        "STORE",
        ClearedBy("crate::domain::spaces_store::clear_client"),
    ),
    (
        "src/domain/spaces_store.rs",
        "PENDING_MUTE",
        ClearedBy("crate::domain::spaces_store::clear_client"),
    ),
    (
        "src/gif/key.rs",
        "STORED",
        Process("the user's GIF keys, which belong to the profile and not to the account"),
    ),
    (
        "src/gif/saved.rs",
        "KLIPY_STORE",
        ClearedBy("crate::gif::saved::clear_client"),
    ),
    (
        "src/gif/saved.rs",
        "GIPHY_STORE",
        ClearedBy("crate::gif::saved::clear_client"),
    ),
    (
        "src/identity/index.rs",
        "ROOMS",
        ClearedBy("crate::identity::index::forget_all"),
    ),
    (
        "src/identity/index.rs",
        "LOADING",
        ClearedBy("crate::identity::index::forget_all"),
    ),
    (
        "src/logging/crash.rs",
        "ENDED",
        Process("whether this run shut down cleanly; it holds no account data"),
    ),
    ("src/manual/mod.rs", "OPEN", Process(UI)),
    ("src/manual/view.rs", "VIEW", Process(UI)),
    (
        "src/matrix/dehydrated.rs",
        "RENEWING",
        ClearedBy("crate::matrix::forget_session_memos"),
    ),
    (
        "src/matrix/export/collect/mod.rs",
        "CACHE_OPENS",
        Process("tests only"),
    ),
    (
        "src/matrix/export/sweep.rs",
        "LIVE",
        Process("the folders of running exports, so a sweep keeps them"),
    ),
    (
        "src/matrix/heartbeat.rs",
        "LAST_OWN_STOP",
        Process("when the sync last stopped, for the watchdog"),
    ),
    (
        "src/matrix/heartbeat.rs",
        "CURRENT",
        Process("the sync heartbeat, which a new session replaces"),
    ),
    ("src/matrix/image_pack_edit.rs", "EDIT", Process(ONE_WRITE)),
    (
        "src/matrix/image_packs.rs",
        "PACK_RESPONSES",
        ClearedBy("crate::matrix::forget_all_image_packs"),
    ),
    (
        "src/matrix/media_limiter.rs",
        "NEXT_MEDIA_START",
        Process(PACE),
    ),
    (
        "src/matrix/media_limiter.rs",
        "PACE_MEDIA_UNTIL",
        Process(PACE),
    ),
    (
        "src/matrix/media_limiter.rs",
        "RATE_LIMITED_UNTIL",
        Process(PACE),
    ),
    (
        "src/matrix/media_limiter.rs",
        "HINTLESS_TRIPS",
        Process(PACE),
    ),
    (
        "src/matrix/media_preview.rs",
        "CURRENT",
        ClearedBy("crate::matrix::media_preview::clear_client"),
    ),
    (
        "src/matrix/media_preview.rs",
        "WATCH",
        ClearedBy("crate::matrix::media_preview::clear_client"),
    ),
    (
        "src/matrix/media_preview.rs",
        "REVEALED",
        ClearedBy("crate::matrix::media_preview::clear_client"),
    ),
    (
        "src/matrix/notification_rules.rs",
        "SHARED",
        ClearedBy("crate::matrix::forget_notification_settings"),
    ),
    ("src/matrix/room_keywords.rs", "RULES", Process(ONE_WRITE)),
    (
        "src/matrix/room_avatars.rs",
        "WATCH",
        Process("one watcher for a picture change, which ends by itself after its wait"),
    ),
    (
        "src/matrix/session/mod.rs",
        "CACHE_STORE",
        Process("the path of the cache store, which each sign-in sets"),
    ),
    (
        "src/matrix/support_contact.rs",
        "KEPT",
        Process("a server's public support file, keyed by server and not by account"),
    ),
    ("src/matrix/support_contact.rs", "FETCH", Process(ONE_WRITE)),
    ("src/support/net/proxy.rs", "SYSTEM_HOSTS", Process(DEVICE)),
    ("src/support/net/proxy.rs", "PROXY_CACHE", Process(DEVICE)),
    (
        "src/matrix/support.rs",
        "VERDICTS",
        Process("what each homeserver supports, keyed by homeserver, until the next start"),
    ),
    (
        "src/matrix/sync.rs",
        "NOTICE_QUEUE",
        ClearedBy("crate::matrix::withdraw_notifications"),
    ),
    ("src/matrix/sync.rs", "SUBSCRIBING", Process(ONE_WRITE)),
    (
        "src/matrix/widgets/cache.rs",
        "ROOM_STATE",
        ClearedBy("crate::matrix::forget_session_memos"),
    ),
    ("src/matrix/widgets/lock.rs", "LOCKS", Process(ONE_WRITE)),
    ("src/models/avatar/animated.rs", "LIVE", Process(UI)),
    ("src/models/avatar/giveup.rs", "HOSTS", Process(PACE)),
    (
        "src/models/avatar/giveup.rs",
        "TALLY",
        ClearedBy(MEDIA_VERDICT),
    ),
    (
        "src/models/avatar/giveup.rs",
        "GIVEN_UP",
        ClearedBy(MEDIA_VERDICT),
    ),
    ("src/models/avatar/giveup.rs", "PENDING", Process(PACE)),
    ("src/models/avatar/giveup.rs", "WRITING", Process(ONE_WRITE)),
    (
        "src/models/avatar/mod.rs",
        "AVATAR_CACHE",
        Process("keyed by the picture bytes, so only someone who has the bytes can find an entry"),
    ),
    (
        "src/models/avatar/suppression.rs",
        "FAILED_MXCS",
        ClearedBy(MEDIA_VERDICT),
    ),
    (
        "src/models/avatar/suppression.rs",
        "DEFERRED_MXCS",
        ClearedBy(MEDIA_VERDICT),
    ),
    (
        "src/models/avatar/suppression.rs",
        "DEFERRED_SERVERS",
        Process(PACE),
    ),
    (
        "src/models/avatar/suppression.rs",
        "DRAIN_SLOTS",
        Process(PACE),
    ),
    (
        "src/models/avatar/suppression.rs",
        "IN_FLIGHT",
        Process(ONE_WRITE),
    ),
    (
        "src/models/avatar/suppression.rs",
        "SERVER_GATES",
        Process(PACE),
    ),
    ("src/models/invite_risk.rs", "FILTERS", Process(UI)),
    ("src/models/roster/dropped.rs", "FILTERS", Process(UI)),
    ("src/models/roster/standalone.rs", "STANDALONE", Process(UI)),
    ("src/moderation/power_queue.rs", "LOCKS", Process(ONE_WRITE)),
    ("src/onboarding/card.rs", "TARGETS", Process(UI)),
    ("src/onboarding/mod.rs", "RUNNING", Process(UI)),
    ("src/onboarding/checklist_card.rs", "CARDS", Process(UI)),
    ("src/onboarding/coachmarks.rs", "CURRENT", Process(UI)),
    ("src/onboarding/tips.rs", "WAITING", Process(UI)),
    ("src/onboarding/walks/run.rs", "OPEN", Process(UI)),
    ("src/onboarding/walks/run.rs", "CURRENT", Process(UI)),
    ("src/onboarding/walks/run.rs", "PENDING", Process(UI)),
    (
        "src/player/mod.rs",
        "UNSAVED_VOLUME",
        Process("a sound level waiting to be saved to this device's settings"),
    ),
    (
        "src/roster/identity.rs",
        "DISMISSED",
        Process("a session generation; the next session has another, so the banner shows"),
    ),
    (
        "src/roster/identity.rs",
        "PROMPTED",
        Process("the session generation number, which names no account and only grows"),
    ),
    (
        "src/room_tab/zoom.rs",
        "RESETS",
        Process("a per-room count that only grows, so an old view step never applies"),
    ),
    ("src/settings/mod.rs", "BOOL_CACHE", Process(DEVICE)),
    ("src/settings/mod.rs", "CHOICE_CACHE", Process(DEVICE)),
    (
        "src/shell/connection.rs",
        "STATE",
        Process("the state of the network, which the next session reads again"),
    ),
    ("src/shell/connection.rs", "CHIPS", Process(UI)),
    (
        "src/shell/connection.rs",
        "CONNECTION",
        Process("the state of the network, which the next session reads again"),
    ),
    ("src/shell/keyring_setup/mod.rs", "OPEN", Process(UI)),
    (
        "src/shell/tray.rs",
        "HOST",
        Process("whether the desktop shows the tray icon, which no account changes"),
    ),
    (
        "src/chat/voice/expiry.rs",
        "SHOWN",
        Process("weak references to open views; the entry of a closed view reads as gone"),
    ),
    (
        "src/support/mac_keychain.rs",
        "ASKING",
        Process("a lock that holds no data: one keychain prompt at a time"),
    ),
    (
        "src/profile/keyring/mod.rs",
        "WRITES",
        Process("a lock that holds no data: one keyring write at a time"),
    ),
    (
        "src/profile/keyring/mod.rs",
        "FILE",
        Process("the keyring file of this device, shared by every profile"),
    ),
    (
        "src/shell/space_window.rs",
        "OPEN",
        ClearedBy("crate::shell::space_window::close_all"),
    ),
    (
        "src/shell/settings_sync.rs",
        "STORE",
        ClearedBy("crate::shell::settings_sync::clear_client"),
    ),
    (
        "src/shell/settings_sync.rs",
        "TRIGGER",
        Process("the quiet period for local changes, which reads the switch on every run"),
    ),
    ("src/shell/sound.rs", "PLAYER", Process(UI)),
    (
        "src/shell/sound.rs",
        "LAST_CUE",
        Process("when the last cue played, which paces cues"),
    ),
    ("src/support/debounce.rs", "KEPT", Process(UI)),
    ("src/support/desktop_setting.rs", "WATCHES", Process(DEVICE)),
    ("src/support/one_window.rs", "OPEN", Process(UI)),
    (
        "src/support/runtime.rs",
        "LAST",
        Process("when the last stopped-task toast showed, which paces them"),
    ),
    (
        "src/support/paths.rs",
        "HANDED",
        ClearedBy("crate::support::paths::sweep_decrypted"),
    ),
    (
        "src/support/paths.rs",
        "HELD",
        Process("cache files a view or dialog of this run holds; each hold ends with its holder"),
    ),
    (
        "src/support/session_scope.rs",
        "SHARED",
        Process("the list of session stores itself"),
    ),
    (
        "src/support/session_scope.rs",
        "LOCAL",
        Process("the list of session stores itself"),
    ),
    ("src/widgets_embed/host.rs", "HOSTS", Process(UI)),
    (
        "src/widgets_embed/window.rs",
        "SESSIONS",
        ClearedBy("crate::widgets_embed::forget_account"),
    ),
    (
        "src/widgets_embed/window.rs",
        "WINDOWS",
        ClearedBy("crate::widgets_embed::close_windows"),
    ),
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("a source folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

fn production_part(source: &str) -> String {
    let mut kept = String::new();
    let mut rest = source;
    while let Some(at) = rest.find("#[cfg(test)]") {
        kept.push_str(&rest[..at]);
        let after = &rest[at + "#[cfg(test)]".len()..];
        let head = after.trim_start();
        let module = head.starts_with("mod ")
            || head.starts_with("pub(super) mod ")
            || head.starts_with("pub(crate) mod ");
        let open = head
            .find('{')
            .filter(|open| module && !head[..*open].contains(';'));
        let Some(open) = open else {
            rest = after;
            continue;
        };
        let mut depth = 0usize;
        let mut end = head.len();
        for (index, c) in head[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + index + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &head[end..];
    }
    kept.push_str(rest);
    kept
}

// Names of `static`s in `source` whose type holds a `Mutex`, `RefCell`, `RwLock` or
// `Cell<Option<` and isn't a `Scoped` store.
fn stores(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find("static ") {
        rest = &rest[at + "static ".len()..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
            .collect();
        let after = &rest[name.len()..];
        if name.is_empty() || !after.trim_start().starts_with(':') {
            continue;
        }
        let ty = after.split(" = ").next().unwrap_or_default();
        let ty: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
        let scoped = ty.contains("Scoped<");
        // `Cell<Option<` can hold data and counts as a store; a plain `Cell` flag doesn't.
        let store = ["Mutex<", "RefCell<", "RwLock<", "Cell<Option<"]
            .iter()
            .any(|t| ty.contains(t));
        if store && !scoped {
            found.push(name);
        }
    }
    found
}

fn relative(path: &Path) -> String {
    path.strip_prefix(root())
        .expect("under the root")
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn stores_session_scoped_or_listed() {
    let mut files = Vec::new();
    sources(&root().join("src"), &mut files);
    let mut unlisted = Vec::new();
    let mut seen = Vec::new();
    for file in &files {
        let name = relative(file);
        if name.ends_with("/tests.rs") || name.contains("/tests/") {
            continue;
        }
        let source = std::fs::read_to_string(file).expect("a source file");
        for store in stores(&production_part(&source)) {
            if LISTED.iter().any(|(f, s, _)| *f == name && *s == store) {
                seen.push((name.clone(), store));
            } else {
                unlisted.push(format!("{name}: {store}"));
            }
        }
    }
    assert!(
        unlisted.is_empty(),
        "make each store a session_scope store, or list it with the reason: {unlisted:#?}"
    );
    let stale: Vec<_> = LISTED
        .iter()
        .filter(|(f, s, _)| !seen.iter().any(|(sf, ss)| sf == f && ss == s))
        .map(|(f, s, _)| format!("{f}: {s}"))
        .collect();
    assert!(
        stale.is_empty(),
        "the list names a store that is gone: {stale:#?}"
    );
}

#[test]
fn session_end_runs_listed_clears() {
    let mut files = Vec::new();
    sources(&root().join("src/application"), &mut files);
    let application: String = files
        .iter()
        .map(|file| std::fs::read_to_string(file).expect("a source file"))
        .collect();
    for (file, store, kept) in LISTED {
        match kept {
            ClearedBy(call) => assert!(
                application.contains(&format!("{call}(")),
                "{file}: {store}: no call of {call} under src/application"
            ),
            Process(reason) => assert!(!reason.is_empty(), "{file}: {store}"),
        }
    }
}

#[test]
fn scan_flags_raw_store_only() {
    let source = "static A: Mutex<Vec<u8>> = Mutex::new(Vec::new());\n\
                  static B: Scoped<Vec<u8>> = Scoped::new(Vec::new);\n\
                  static C: AtomicU64 = AtomicU64::new(0);\n\
                  thread_local! { static D: RefCell<\n    HashMap<u8, u8>,\n> = RefCell::default(); }\n\
                  #[cfg(test)]\nmod tests { static E: Mutex<u8> = Mutex::new(0); }\n\
                  static F: RefCell<u8> = RefCell::new(0);\n\
                  static G: Cell<Option<u64>> = Cell::new(None);\n\
                  static H: Cell<bool> = Cell::new(false);\n\
                  static I: LocalScoped<Option<bool>> = LocalScoped::new(|| None);\n";
    assert_eq!(stores(&production_part(source)), ["A", "D", "F", "G"]);
}
