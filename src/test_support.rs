//! Test-only helpers for widget tests.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use gtk::gio;
use gtk::prelude::*;

use crate::config::PKGDATADIR;

#[cfg(test)]
mod alone;

macro_rules! skip_without_gtk {
    () => {
        if !$crate::test_support::gtk_init_or_skip() {
            return;
        }
    };
}

const REQUIRE_GTK: &str = "BREVE_REQUIRE_GTK";

/// Initializes GTK and Adwaita and registers the gresource once. `false` (no display or bundle)
/// skips the test, and `BREVE_REQUIRE_GTK=1` panics instead. GTK is single-threaded, so these
/// tests need nextest's per-test process.
pub(crate) fn gtk_init_or_skip() -> bool {
    static INIT: OnceLock<Result<(), String>> = OnceLock::new();
    let state = INIT.get_or_init(|| {
        gtk::init().map_err(|error| error.to_string())?;
        let _ = adw::init();
        gio::resources_register(&load_resource()?);
        alone::install();
        Ok(())
    });
    match state {
        Ok(()) => true,
        Err(reason) if gtk_is_required(std::env::var_os(REQUIRE_GTK).as_deref()) => {
            panic!("{REQUIRE_GTK}=1, but GTK can't start: {reason}")
        }
        Err(reason) => {
            eprintln!("SKIPPED: GTK can't start: {reason}");
            false
        }
    }
}

fn gtk_is_required(value: Option<&OsStr>) -> bool {
    value == Some(OsStr::new("1"))
}

fn load_resource() -> Result<gio::Resource, String> {
    let installed = PathBuf::from(format!("{PKGDATADIR}/breve.gresource"));
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("_build/src/breve.gresource");
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let found = candidate(built, installed);
    let path = current_bundle(found.as_ref(), &sources).usable()?;
    gio::Resource::load(path).map_err(|error| error.to_string())
}

// The build dir of this tree wins whenever it holds a bundle: an installed one can come from
// another checkout, with templates that a timestamp can't tell apart.
fn candidate(built: PathBuf, installed: PathBuf) -> Option<PathBuf> {
    [built, installed].into_iter().find(|path| path.is_file())
}

// A widget test can load this bundle. One older than a template lacks a template child that the
// Rust side binds. The panic in `instance_init`, a C callback, aborts the test with a core dump.
#[derive(Debug, PartialEq)]
enum Bundle<'a> {
    Current(&'a PathBuf),
    Stale {
        bundle: &'a PathBuf,
        template: PathBuf,
    },
    None,
}

impl<'a> Bundle<'a> {
    // `Err` lets `gtk_is_required` choose between a skip and a panic.
    fn usable(self) -> Result<&'a PathBuf, String> {
        match self {
            Self::Current(path) => Ok(path),
            Self::Stale { bundle, template } => Err(format!(
                "{} is older than {}. Run `just resources`, then test again",
                bundle.display(),
                template.display()
            )),
            Self::None => {
                Err("no gresource bundle. Run `just resources`, then test again".to_owned())
            }
        }
    }
}

// `Stale` names the bundle and a template newer than it.
fn current_bundle<'a>(found: Option<&'a PathBuf>, sources: &Path) -> Bundle<'a> {
    let Some(bundle) = found else {
        return Bundle::None;
    };
    let built = bundle.metadata().and_then(|meta| meta.modified());
    match built
        .ok()
        .and_then(|built| template_newer_than(built, sources))
    {
        Some(template) => Bundle::Stale { bundle, template },
        None => Bundle::Current(bundle),
    }
}

fn template_newer_than(built: SystemTime, dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension() == Some(OsStr::new("blp")))
        .find(|path| {
            path.metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified > built)
        })
}

pub(crate) fn test_app() -> adw::Application {
    adw::Application::builder()
        .application_id("io.github.ceearrbee.BreveTest")
        .build()
}

/// A registered [`test_app`]; `windows()` lists its windows. The flag keeps the ID off the
/// session bus.
pub(crate) fn registered_app() -> adw::Application {
    use gtk::prelude::*;

    let app = adw::Application::builder()
        .application_id("io.github.ceearrbee.BreveTest")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(gio::Cancellable::NONE)
        .expect("a registered test application");
    app
}

/// [`crate::support::runtime::spawn_tokio`] for a test: a panic in `fut` fails the test.
pub(crate) async fn on_runtime<T: Send + 'static>(
    fut: impl std::future::Future<Output = T> + Send + 'static,
) -> T {
    crate::support::runtime::spawn_tokio(fut)
        .await
        .expect("the task ends")
}

/// Runs `test` on the app runtime. An SDK future built on one runtime hangs on another. A
/// panic in `test` fails the caller with the panic's own message.
pub(crate) fn on_app_runtime(test: impl std::future::Future<Output = ()> + Send + 'static) {
    use futures_util::FutureExt;

    let context = glib::MainContext::new();
    let outcome = context.block_on(on_runtime(
        std::panic::AssertUnwindSafe(test).catch_unwind(),
    ));
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

/// An empty file keyring that only this test holds. oo7 keeps it in memory.
#[cfg(not(windows))]
pub(crate) async fn file_keyring() -> oo7::Keyring {
    let secret = oo7::Secret::text("test");
    let file = oo7::file::UnlockedKeyring::temporary(secret.clone())
        .await
        .expect("a keyring");
    let file = tokio::sync::RwLock::new(Some(oo7::file::Keyring::Unlocked(file)));
    oo7::Keyring::File(std::sync::Arc::new(file), secret)
}

#[cfg(windows)]
pub(crate) async fn file_keyring() -> crate::support::windows_keyring::Keyring {
    use crate::support::windows_keyring::{Keyring, Secret};
    let dir = tempfile::tempdir().expect("a folder").keep();
    Keyring::sandboxed_with_path(dir.join("test.keyring"), Secret::text("test"))
        .await
        .expect("a keyring")
}

/// A client with no network. Its homeserver URL is never contacted.
pub(crate) fn offline_client() -> matrix_sdk::Client {
    glib::MainContext::new().block_on(on_runtime(async {
        matrix_sdk::Client::builder()
            .homeserver_url("http://localhost:1")
            .build()
            .await
            .expect("a client with no network")
    }))
}

/// The first local minute of the day after `from_ms`, by [`crate::support::time::day_key`]. Zone
/// offsets are whole minutes, so a minute-by-minute scan finds local midnight in any zone.
pub(crate) fn local_midnight_after(from_ms: u64) -> u64 {
    const MINUTE_MS: u64 = 60_000;
    let day = crate::support::time::day_key(from_ms);
    let start = from_ms - from_ms % MINUTE_MS;
    // Two days of minutes always contain the next midnight in any zone.
    (0..2 * 24 * 60)
        .map(|minute| start + minute * MINUTE_MS)
        .find(|&at| crate::support::time::day_key(at) != day)
        .expect("a local midnight within two days")
}

/// Loads the style as app startup does, for widget tests that measure a layout. It forgets keys
/// set earlier (`settings::forget_themed_values`), so set keys after this call.
pub(crate) fn load_app_style() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    crate::application::apply_color_scheme(crate::settings::color_scheme());
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&crate::appearance::base_css());
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    crate::appearance::apply();
    crate::appearance::apply_room_looks();
}

pub(crate) fn current_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

/// A runtime, a mock homeserver and a room it holds. The test keeps the runtime and the server
/// alive while it uses the room. Nothing drives the runtime, so a request from the room waits.
pub(crate) fn mock_room() -> (
    tokio::runtime::Runtime,
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    matrix_sdk::Room,
) {
    let runtime = current_runtime();
    let (server, room) = runtime.block_on(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!sh:localhost"))
            .await;
        (server, room)
    });
    (runtime, server, room)
}

pub(crate) async fn mock_joined_room(
    server: &matrix_sdk::test_utils::mocks::MatrixMockServer,
    id: &matrix_sdk::ruma::RoomId,
) -> matrix_sdk::Room {
    let client = server.client_builder().build().await;
    server.sync_joined_room(&client, id).await
}

/// [`mock_joined_room`] with the room's encryption state answered as unencrypted.
pub(crate) async fn mock_plain_room(
    server: &matrix_sdk::test_utils::mocks::MatrixMockServer,
    id: &matrix_sdk::ruma::RoomId,
) -> matrix_sdk::Room {
    server.mock_room_state_encryption().plain().mount().await;
    mock_joined_room(server, id).await
}

/// A room `!next:localhost` whose create event names `!old:localhost` as predecessor. `old_target`
/// is the old room's stored tombstone target, `None` if this device never saw the old room.
pub(crate) async fn mock_continued_room(
    server: &matrix_sdk::test_utils::mocks::MatrixMockServer,
    old_target: Option<&matrix_sdk::ruma::RoomId>,
) -> matrix_sdk::Room {
    use matrix_sdk::ruma::room_id;
    use matrix_sdk_test::{event_factory::EventFactory, JoinedRoomBuilder};

    let client = server.client_builder().build().await;
    let next = room_id!("!next:localhost");
    let admin = matrix_sdk::ruma::user_id!("@admin:localhost");
    let version = matrix_sdk::ruma::RoomVersionId::V10;
    if let Some(target) = old_target {
        let f = EventFactory::new().room(room_id!("!old:localhost"));
        // The SDK computes no rights in a room with no create event.
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id!("!old:localhost"))
                    .add_state_event(f.create(admin, version.clone()))
                    .add_state_event(f.room_tombstone("moved", target).sender(admin)),
            )
            .await;
    }
    let f = EventFactory::new().room(next);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(next).add_state_event(
                f.create(admin, version)
                    .predecessor(room_id!("!old:localhost")),
            ),
        )
        .await
}

/// A joined room `!sh:localhost` on the app runtime, where a request from the GTK thread through
/// `spawn_tokio` gets its answer. The runtime of [`mock_room`] stops being driven when it returns.
pub(crate) fn mock_room_on_worker() -> (
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    matrix_sdk::Room,
) {
    crate::support::runtime::block_on_worker(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!sh:localhost"))
            .await;
        (server, room)
    })
}

/// A mock room's timeline, with the app's event filter, after a sync that `add` fills.
/// Returns the server and client for a later sync.
pub(crate) async fn synced_timeline(
    encrypted: bool,
    add: impl FnOnce(matrix_sdk_test::JoinedRoomBuilder) -> matrix_sdk_test::JoinedRoomBuilder,
) -> (
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    matrix_sdk::Client,
    matrix_sdk_ui::Timeline,
) {
    use matrix_sdk_ui::timeline::RoomExt;
    let room_id = matrix_sdk::ruma::room_id!("!test:localhost");
    let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let encryption = server.mock_room_state_encryption();
    if encrypted {
        encryption.encrypted().mount().await;
    } else {
        encryption.plain().mount().await;
    }
    let timeline = server
        .sync_joined_room(&client, room_id)
        .await
        .timeline_builder()
        .event_filter(crate::matrix::timeline::timeline_event_filter)
        .build()
        .await
        .expect("a timeline");
    let _ = timeline.subscribe().await;
    server
        .sync_room(
            &client,
            add(matrix_sdk_test::JoinedRoomBuilder::new(room_id)),
        )
        .await;
    (server, client, timeline)
}

/// The items of `timeline` once it holds `events` events. The timeline handles a sync on
/// its own task, so this waits up to two seconds and then returns what it has.
pub(crate) async fn items_with_events(
    timeline: &matrix_sdk_ui::Timeline,
    events: usize,
) -> Vec<std::sync::Arc<matrix_sdk_ui::timeline::TimelineItem>> {
    for _ in 0..200 {
        let items = timeline.items().await;
        if items
            .iter()
            .filter(|item| item.as_event().is_some())
            .count()
            >= events
        {
            return items.into_iter().collect();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    timeline.items().await.into_iter().collect()
}

pub(crate) fn pump() {
    let ctx = glib::MainContext::default();
    while ctx.iteration(false) {}
}

pub(crate) fn pump_for(wait: std::time::Duration) {
    let deadline = std::time::Instant::now() + wait;
    while std::time::Instant::now() < deadline {
        pump();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Pumps the main context until `done` holds or two seconds pass, for work a worker returns.
pub(crate) fn pump_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        pump();
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    done()
}

/// Drops `object`, pumps the main context, and fails if anything still holds it, which catches a
/// reference cycle. A widget needs no parent and a window must be destroyed before the call.
#[track_caller]
pub(crate) fn assert_dropped<T: IsA<glib::Object>>(object: T) {
    let name = object.type_().name();
    let weak = object.downgrade();
    drop(object);
    assert!(
        pump_until(|| weak.upgrade().is_none()),
        "{name} still alive: reference cycle"
    );
}

/// Pumps until `read` is stable for 100 ms (two seconds at most) and returns the value. A layout
/// under load spans several frames, and one `pump` can measure a size that isn't final.
pub(crate) fn settled<T: PartialEq + Copy>(mut read: impl FnMut() -> T) -> T {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let hold = std::time::Duration::from_millis(100);
    let mut value = read();
    let mut since = std::time::Instant::now();
    while std::time::Instant::now() < deadline && since.elapsed() < hold {
        pump();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let next = read();
        if next != value {
            value = next;
            since = std::time::Instant::now();
        }
    }
    value
}

// True when a needed part isn't `found` and the switch `value` requires it.
fn missing_is_fatal(found: bool, value: Option<&OsStr>) -> bool {
    !found && gtk_is_required(value)
}

/// Returns `found`. A missing value fails if `BREVE_REQUIRE_GTK=1` requires the build's parts.
pub(crate) fn required_or_none<T>(found: Option<T>, what: &str) -> Option<T> {
    assert!(
        !missing_is_fatal(found.is_some(), std::env::var_os(REQUIRE_GTK).as_deref()),
        "{REQUIRE_GTK}=1, but there is no {what}"
    );
    found
}

/// Points this process's settings at the build's compiled schema, and a write through
/// `crate::settings` is kept. Call it before the first read and before GTK starts.
pub(crate) fn use_build_schema() -> bool {
    let tree = concat!(env!("CARGO_MANIFEST_DIR"), "/_build/data");
    let found = [crate::config::GSCHEMA_DIR, tree].into_iter().find(|dir| {
        !dir.is_empty() && std::path::Path::new(dir).join("gschemas.compiled").exists()
    });
    let Some(dir) = required_or_none(found, "compiled schema") else {
        eprintln!("SKIPPED: no compiled schema");
        return false;
    };
    std::env::set_var("GSETTINGS_SCHEMA_DIR", dir);
    true
}

// Turns a skip for a missing system part (a media encoder, a font) into a failure. This is a
// separate switch, as a desktop can lack an encoder that the CI image installs.
const REQUIRE_MEDIA: &str = "BREVE_REQUIRE_MEDIA";

/// `true` to skip a test that needs `what`, a media part or a font this system doesn't have. The
/// skip says so on stderr, but with `BREVE_REQUIRE_MEDIA=1` it fails instead.
pub(crate) fn skip_unless(have: bool, what: &str) -> bool {
    assert!(
        !missing_is_fatal(have, std::env::var_os(REQUIRE_MEDIA).as_deref()),
        "{REQUIRE_MEDIA}=1, but there is no {what}"
    );
    if !have {
        eprintln!("SKIPPED: no {what}");
    }
    !have
}

/// Points this process's cache and data roots at its own folder, so a test never writes or sweeps
/// the running user's files. Call it first: GLib reads the variables once.
pub(crate) fn isolate_user_dirs() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary folder");
    std::env::set_var("XDG_CACHE_HOME", dir.path());
    std::env::set_var("XDG_DATA_HOME", dir.path());
    std::env::set_var("GSETTINGS_BACKEND", "memory");
    // In a process that read them earlier, a sweep would take the real ones.
    assert!(crate::support::paths::cache_root().starts_with(dir.path()));
    assert!(crate::support::paths::data_root().starts_with(dir.path()));
    dir
}

// The trap in [`load_app_style`]: a key set before it reads its default. When the trap is fixed,
// this test fails, and the doc line should be removed with it.
#[test]
fn assert_dropped_passes_freed() {
    assert_dropped(glib::Object::new::<glib::Object>());
}

#[test]
#[should_panic(expected = "still alive")]
fn self_held_fails_drop_check() {
    let object = glib::Object::new::<glib::Object>();
    let strong = object.clone();
    object.connect_notify_local(None, move |_, _| drop(strong.clone()));
    assert_dropped(object);
}

#[test]
fn load_app_style_resets_key() {
    skip_without_gtk!();
    let key = crate::settings::HOME_SURFACE;
    key.set(!key.default);
    load_app_style();
    assert_eq!(key.get(), key.default);
}

#[test]
fn missing_part_fatal_if_required() {
    assert!(missing_is_fatal(false, Some(OsStr::new("1"))));
    assert!(!missing_is_fatal(false, None));
    assert!(!missing_is_fatal(true, Some(OsStr::new("1"))));
    assert!(!missing_is_fatal(false, Some(OsStr::new("0"))));
}

#[test]
fn test_cache_not_user_cache() {
    let dir = isolate_user_dirs();
    assert!(crate::support::paths::cache_root().starts_with(dir.path()));
}

/// Whether a read-only folder refuses a new file here. Root on FreeBSD, and root with
/// `CAP_DAC_OVERRIDE` on Linux (a CI container), ignore the mode bits and a test of a denied
/// write can't set up its failure.
#[cfg(unix)]
pub(crate) fn mode_bits_bind() -> bool {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500))
        .expect("make the folder read-only");
    let denied = std::fs::write(dir.path().join("probe"), b"").is_err();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))
        .expect("make the folder writable");
    assert!(
        !missing_is_fatal(denied, std::env::var_os(REQUIRE_MODE_BITS).as_deref()),
        "{REQUIRE_MODE_BITS}=1, but this user ignores the mode bits"
    );
    if !denied {
        eprintln!("SKIPPED: this user ignores the mode bits");
    }
    denied
}

// CI sets it, so a run as root with `CAP_DAC_OVERRIDE` fails where it would skip.
const REQUIRE_MODE_BITS: &str = "BREVE_REQUIRE_MODE_BITS";

#[test]
fn only_value_1_requires_gtk() {
    assert!(gtk_is_required(Some(OsStr::new("1"))));
    for value in [None, Some(""), Some("0"), Some("yes"), Some(" 1")] {
        assert!(!gtk_is_required(value.map(OsStr::new)), "{value:?}");
    }
}

/// Uses X11 for this test process where an X server is available. Call it before GTK starts. A
/// Wayland compositor closes a popover of a window with no focus, and a test window often has none.
/// Nextest gives each test its own process, so the choice stays in this test.
pub(crate) fn on_x11_for_popups() {
    if std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty())
        && std::env::var_os("GDK_BACKEND").is_none()
    {
        std::env::set_var("GDK_BACKEND", "x11");
    }
}

/// A lookup on a thread that ends after the test sends its result. The flag is true after the
/// lookup ends and the work waiting on it has run.
pub(crate) fn held_lookup() -> (
    tokio::sync::oneshot::Sender<Option<String>>,
    impl std::future::Future<Output = Option<String>> + 'static,
    std::rc::Rc<std::cell::Cell<bool>>,
) {
    let (send, answer) = tokio::sync::oneshot::channel();
    let ended = std::rc::Rc::new(std::cell::Cell::new(false));
    let flag = std::rc::Rc::clone(&ended);
    let lookup = async move {
        let thread = answer.await.ok().flatten();
        flag.set(true);
        thread
    };
    (send, lookup, ended)
}

#[cfg(test)]
fn file_at(dir: &Path, name: &str, secs: u64) -> PathBuf {
    let path = dir.join(name);
    std::fs::File::create(&path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
        .unwrap();
    path
}

#[test]
fn newer_template_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str, secs: u64| file_at(dir.path(), name, secs);
    at("old.blp", 100);
    at("notes.txt", 900);
    at("same.blp", 500);
    let bundle = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(500);
    assert_eq!(template_newer_than(bundle, dir.path()), None);
    let new = at("chat.blp", 600);
    assert_eq!(template_newer_than(bundle, dir.path()), Some(new));
    assert_eq!(
        template_newer_than(bundle, &dir.path().join("absent")),
        None
    );
}

#[test]
fn older_bundle_is_stale() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str, secs: u64| file_at(dir.path(), name, secs);
    let old = at("old.gresource", 100);
    let new = at("new.gresource", 700);
    let template = at("chat.blp", 500);
    assert_eq!(
        current_bundle(Some(&new), dir.path()),
        Bundle::Current(&new)
    );
    assert_eq!(
        current_bundle(Some(&old), dir.path()),
        Bundle::Stale {
            bundle: &old,
            template
        }
    );
    assert_eq!(current_bundle(None, dir.path()), Bundle::None);
}

#[test]
fn build_bundle_wins_when_older() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str, secs: u64| file_at(dir.path(), name, secs);
    let built = at("built.gresource", 100);
    let installed = at("installed.gresource", 900);
    let absent = dir.path().join("absent.gresource");
    assert_eq!(candidate(built.clone(), installed.clone()), Some(built));
    assert_eq!(
        candidate(absent.clone(), installed.clone()),
        Some(installed)
    );
    assert_eq!(candidate(absent.clone(), absent), None);
}

#[test]
fn bundle_usable_reports_stale_missing() {
    let bundle = PathBuf::from("/b/breve.gresource");
    let stale = Bundle::Stale {
        bundle: &bundle,
        template: PathBuf::from("/s/chat.blp"),
    };
    // gtk_init_or_skip turns an Err into a skip, or a panic under BREVE_REQUIRE_GTK=1.
    let reason = stale.usable().unwrap_err();
    assert!(reason.contains("/b/breve.gresource is older than /s/chat.blp"));
    assert!(Bundle::None
        .usable()
        .unwrap_err()
        .contains("no gresource bundle"));
    assert_eq!(Bundle::Current(&bundle).usable(), Ok(&bundle));
}

pub(crate) fn room_object(room_id: &str, name: &str) -> crate::models::RoomObject {
    glib::Object::builder()
        .property("room-id", room_id)
        .property("display-name", name)
        .build()
}
