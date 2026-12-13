// matrix-sdk-ui timeline futures nest deeply, so raise the layout-query limit.
#![recursion_limit = "256"]
// Library code only: a deliberate hit carries an `#[expect]` with its reason. Test builds,
// build.rs and tests/ stay outside.
#![cfg_attr(
    not(test),
    warn(
        clippy::undocumented_unsafe_blocks,
        clippy::unwrap_used,
        clippy::expect_used
    )
)]

// Declared first so its macros reach every module below.
#[cfg(test)]
#[macro_use]
mod test_support;

/// `StoredChoice` for an enum: each variant with its stored string, in the order of the rows.
macro_rules! stored_choice {
    ($ty:ident { $($variant:ident => $key:literal),+ $(,)? }) => {
        impl $crate::settings::StoredChoice for $ty {
            const ALL: &'static [Self] = &[$(Self::$variant),+];

            fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $key),+
                }
            }
        }
    };
}

/// `impl From<Panicked>` for an error type: `from_panicked!(Error, |_| Self::Failed)`.
macro_rules! from_panicked {
    ($ty:ty, |$p:pat_param| $value:expr) => {
        impl From<$crate::support::runtime::Panicked> for $ty {
            fn from($p: $crate::support::runtime::Panicked) -> Self {
                $value
            }
        }
    };
}

/// `glib::clone!` with one weak capture: `weak!(obj, closure)` or `weak!(self as name, closure)`.
macro_rules! weak {
    ($obj:ident as $name:ident, $($closure:tt)+) => {
        glib::clone!(#[weak(rename_to = $name)] $obj, $($closure)+)
    };
    ($obj:ident, $($closure:tt)+) => {
        glib::clone!(#[weak] $obj, $($closure)+)
    };
}

mod account_settings;
mod appearance;
pub mod application;
mod chat;
mod chat_window;
#[rustfmt::skip] // generated; build paths can exceed the line width
pub mod config;
mod contacts;
mod dialogs;
mod domain;
mod gif;
mod home;
mod identity;
mod integrations;
mod logging;
mod manage_rooms;
mod manual;
pub mod matrix;
mod members;
pub mod models;
mod moderation;
mod navigation;
mod new_conversation;
mod onboarding;
mod player;
mod preferences;
mod profile;
mod requests;
mod room_directory;
mod room_files;
mod room_settings;
mod room_tab;
mod room_widgets;
mod roster;
mod saved;
mod search;
mod search_history;
mod security;
pub mod settings;
mod shell;
mod support;
#[cfg(any(test, feature = "web-embed"))]
mod widgets_embed;
mod window;

use gtk::gio;
use gtk::prelude::*;

use self::application::MatrixClientApplication;
use self::config::PKGDATADIR;
use self::config::{GETTEXT_PACKAGE, LOCALEDIR};

fn panic_message(location: &str, payload: &str) -> String {
    format!("BREVE PANIC at {location}: {payload}")
}

const PANIC_PAYLOAD_MAX: usize = 200;

// A panic payload without user text. A string index panic quotes up to 256 characters of a
// possible message, and `unwrap`, `expect` or an assertion adds a value's `Debug` text (a name, a
// body) after `: ` or a newline. Both parts are removed.
fn redact_panic_payload(payload: &str) -> String {
    let cut = [" of `", " when slicing `", "; it is inside ", ": ", "\n"]
        .iter()
        .filter_map(|marker| payload.find(marker))
        .min()
        .unwrap_or(payload.len());
    payload[..cut].chars().take(PANIC_PAYLOAD_MAX).collect()
}

fn panic_location(panic_info: &std::panic::PanicHookInfo<'_>) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    panic_info.location().map_or_else(
        || "unknown".to_owned(),
        |loc| {
            let file = shorten(loc.file(), home.as_deref());
            format!("{file}:{}:{}", loc.line(), loc.column())
        },
    )
}

// Strips the build machine's folders: a dependency path starts at its crate, one in `home` at `~`.
fn shorten(file: &str, home: Option<&std::path::Path>) -> String {
    let after = |mark: &str| file.find(mark).map(|at| &file[at + mark.len()..]);
    if let Some(rest) = after("/.cargo/registry/src/") {
        return rest
            .split_once('/')
            .map_or(rest, |(_, crate_path)| crate_path)
            .to_owned();
    }
    if let Some(rest) = after("/.cargo/git/checkouts/") {
        let mut parts = rest.splitn(3, '/');
        if let (Some(checkout), Some(_rev), Some(path)) = (parts.next(), parts.next(), parts.next())
        {
            let name = checkout.rsplit_once('-').map_or(checkout, |(name, _)| name);
            return format!("{name}/{path}");
        }
    }
    if let Some(rest) = after("/cargo/vendor/") {
        return rest.to_owned();
    }
    if let Some(rest) = home
        .and_then(|home| std::path::Path::new(file).strip_prefix(home).ok())
        .and_then(std::path::Path::to_str)
    {
        return format!("~/{rest}");
    }
    file.to_owned()
}

// Builds the [`panic_message`] text from a live panic. A payload other than `&str` or `String`
// shows its type.
fn panic_wording(panic_info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
        redact_panic_payload(s)
    } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
        redact_panic_payload(s)
    } else {
        "Box<dyn Any>".to_owned()
    };
    panic_message(&panic_location(panic_info), &payload)
}

/// Runs the Breve application.
///
/// # Panics
///
/// If `breve.gresource` fails to load, or if gettext rejects the text domain or directory.
#[expect(clippy::expect_used, reason = "build invariant")]
pub fn run() -> glib::ExitCode {
    support::metrics::reach(support::metrics::Mark::AppStart);
    // The settings live on this thread, which runs GTK.
    settings::mark_home_thread();
    // A panic goes through `tracing`, so it reaches the rotating log file that the diagnostics
    // button copies, and it leaves a mark for the next start. The inherited hook prints the whole
    // payload, so it runs only for the console output that `BREVE_LOG_UNSAFE` enables.
    let inherited_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        tracing::error!("{}", panic_wording(panic_info));
        logging::crash::mark(&panic_location(panic_info));
        // A panic on the GTK thread ends the process at the C boundary, so send the queued line
        // now.
        if std::thread::current().name() == Some("main") {
            logging::flush();
        }
        if logging::unsafe_logging_enabled() {
            inherited_hook(panic_info);
        }
    }));

    // SAFETY: one call at start, before GTK and the runtime start. No thread
    // that reads the C locale runs yet.
    let locale_set = unsafe { gettextrs::setlocale(gettextrs::LocaleCategory::LcAll, "") };
    // SAFETY: a query with a null name changes nothing, and the string is copied at once.
    #[cfg(unix)]
    let messages = locale_set.and_then(|_| unsafe {
        let name = libc::setlocale(libc::LC_MESSAGES, std::ptr::null());
        (!name.is_null()).then(|| {
            std::ffi::CStr::from_ptr(name)
                .to_string_lossy()
                .into_owned()
        })
    });
    // Windows has no LC_MESSAGES.
    #[cfg(not(unix))]
    let messages: Option<String> = locale_set.and(None);
    support::wording::note_locale(messages);

    // SAFETY: glibc takes its own lock, and the call sets one tuning value.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }

    {
        #[cfg(feature = "string-pick")]
        let localedir = crate::support::string_pick::locale_dir()
            .unwrap_or_else(|| std::path::PathBuf::from(LOCALEDIR));
        #[cfg(not(feature = "string-pick"))]
        let localedir = LOCALEDIR;
        gettextrs::bindtextdomain(GETTEXT_PACKAGE, localedir).expect("bindtextdomain failed");
        gettextrs::textdomain(GETTEXT_PACKAGE).expect("textdomain failed");
    }

    ensure_timezone();

    // The profile comes before every directory and bus name. A bad name stops here.
    let start = match profile::start(
        &std::env::args_os().collect::<Vec<_>>(),
        std::env::var_os("BREVE_PROFILE").as_deref(),
    ) {
        Ok(start) => start,
        Err(error) => {
            eprintln!("breve: {error}");
            return glib::ExitCode::from(profile::EXIT_NO_PROFILE);
        }
    };

    profile::apply_program_name(profile::current());

    support::wsl::apply_environment_defaults();
    support::image_size::apply_appimage_loader_dir();

    if !config::GSCHEMA_DIR.is_empty() && std::env::var_os("GSETTINGS_SCHEMA_DIR").is_none() {
        std::env::set_var("GSETTINGS_SCHEMA_DIR", config::GSCHEMA_DIR);
    }

    // Before the log, which checks the instance lock the old process may still hold.
    let previous_gone = support::relaunch::wait_for_previous(
        &profile::current().bus_id(),
        &profile::store::lock_path(&profile::store::Roots::live(), profile::current().name()),
    );

    logging::init();
    let _flush_log = logging::FlushAtExit::new();
    if !previous_gone {
        tracing::warn!("previous Breve still running after 10 seconds");
    }
    // Before the first translated string, so every window uses one catalog.
    support::wording::apply();

    glib::set_application_name(&profile::current().display_name());

    let gresource_path = locate_gresource();

    let resources =
        gio::Resource::load(&gresource_path).expect("failed to load the gresource bundle");
    gio::resources_register(&resources);

    // `HANDLES_OPEN` sends a `matrix:` or `matrix.to` URL to `ApplicationImpl::open`. A plain
    // launch would drop it.
    let app = MatrixClientApplication::new(
        &profile::current().bus_id(),
        gio::ApplicationFlags::HANDLES_OPEN,
    );
    if let Err(refusal) = support::instance::claim(&app) {
        support::instance::say_refused(&refusal);
        return match refusal {
            // Not 0, so the Profiles dialog can tell a held profile from a start.
            support::instance::Refusal::Held => glib::ExitCode::from(profile::EXIT_BUSY),
            support::instance::Refusal::Failed(_) => glib::ExitCode::FAILURE,
        };
    }
    {
        profile::launcher::refresh(profile::current());
        profile::launcher::note_installed(profile::current());
        if start.picker {
            app.activate_action(application::NEW_PROFILE_ACTION, None);
        }
    }
    // Keep this after each `set_var`. The runtime threads start here at the latest.
    let _runtime_context = support::runtime::enter_main();
    let code = app.run();
    support::relaunch::after_exit(profile::current());
    code
}

fn locate_gresource() -> std::path::PathBuf {
    let absolute = std::path::PathBuf::from(format!("{PKGDATADIR}/breve.gresource"));
    installed_path(&absolute).unwrap_or(absolute)
}

/// The installed copy of `absolute`. An `AppImage` takes the copy under `$APPDIR` first, so a
/// system install of another version doesn't supply its files.
pub(crate) fn installed_path(absolute: &std::path::Path) -> Option<std::path::PathBuf> {
    let appdir = std::env::var_os("APPDIR");
    pick_installed(
        absolute,
        appdir.as_deref().map(std::path::Path::new),
        std::path::Path::exists,
    )
}

fn pick_installed(
    absolute: &std::path::Path,
    appdir: Option<&std::path::Path>,
    exists: impl Fn(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    let own = appdir.map(|dir| graft_under(dir, absolute));
    own.into_iter()
        .chain(std::iter::once(absolute.to_path_buf()))
        .find(|path| exists(path))
}

// `absolute` under `prefix`, keeping only named parts so a root, drive or `..` can't escape it.
fn graft_under(prefix: &std::path::Path, absolute: &std::path::Path) -> std::path::PathBuf {
    let mut out = prefix.to_path_buf();
    out.extend(absolute.components().filter_map(|part| match part {
        std::path::Component::Normal(name) => Some(name),
        _ => None,
    }));
    out
}

// Sets `TZ` before GLib caches the local zone, only where GLib can't name it. Without `TZ` each
// `glib::DateTime::now_local` is in UTC, but a set `TZ` pins the zone for the whole process.
fn ensure_timezone() {
    if std::env::var_os("TZ").is_some_and(|tz| !tz.is_empty()) {
        return;
    }
    if let Some(zone) = local_zone() {
        std::env::set_var("TZ", zone);
    }
}

// The zone to pin, or `None` if GLib can name it: a `/etc/localtime` symlink does. A plain file
// (toolbox) names nothing, but the host's link (`/run/host`, also Flatpak) or Debian's file does.
fn local_zone() -> Option<String> {
    zone_to_pin(
        std::fs::read_link("/etc/localtime").ok().as_deref(),
        std::fs::read_link("/run/host/etc/localtime")
            .ok()
            .as_deref(),
        std::fs::read_to_string("/etc/timezone").ok().as_deref(),
    )
}

fn zone_to_pin(
    local_link: Option<&std::path::Path>,
    host_link: Option<&std::path::Path>,
    timezone_file: Option<&str>,
) -> Option<String> {
    let zone_of = |link: &std::path::Path| {
        link.to_str()
            .and_then(|target| target.split("zoneinfo/").nth(1))
            .map(str::to_owned)
    };
    if local_link.and_then(zone_of).is_some() {
        return None;
    }
    let host = host_link.and_then(zone_of);
    zone_name(host.as_deref())
        .or_else(|| zone_name(timezone_file))
        .map(str::to_owned)
}

// The zone name in `value`, or `None` if the text isn't a zone name. `TZ` reaches GLib, the C
// library and each child process, so only letters, digits and the four punctuation marks of
// `Etc/GMT+10` pass. A leading `/` would name a file.
fn zone_name(value: Option<&str>) -> Option<&str> {
    let name = value?.trim();
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+');
    let fits = !name.is_empty() && name.len() <= 64 && !name.starts_with('/');
    (fits && name.chars().all(allowed)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::zone_to_pin;

    #[test]
    fn panic_location_hides_home_folder() {
        let home = std::path::Path::new("/home/ana");
        for (file, shown) in [
            (
                "/home/ana/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tokio-1.47.0/src/runtime/park.rs",
                "tokio-1.47.0/src/runtime/park.rs",
            ),
            (
                "/home/ana/.cargo/git/checkouts/matrix-rust-sdk-1f2e3d4c5b6a7980/a1b2c3d/crates/matrix-sdk/src/lib.rs",
                "matrix-rust-sdk/crates/matrix-sdk/src/lib.rs",
            ),
            (
                "/run/build/breve/cargo/vendor/glib-0.21.0/src/main_context.rs",
                "glib-0.21.0/src/main_context.rs",
            ),
            ("/home/ana/Build/breve/src/lib.rs", "~/Build/breve/src/lib.rs"),
            ("src/lib.rs", "src/lib.rs"),
        ] {
            assert_eq!(super::shorten(file, Some(home)), shown, "{file}");
        }
        assert_eq!(
            super::shorten("/home/anabel/x.rs", Some(home)),
            "/home/anabel/x.rs"
        );
        assert_eq!(super::shorten("/home/ana/x.rs", None), "/home/ana/x.rs");
    }

    #[test]
    fn zone_pinned_when_glib_fails() {
        let link = Path::new("/usr/share/zoneinfo/America/Edmonton");
        assert_eq!(zone_to_pin(Some(link), Some(link), Some("UTC")), None);
        assert_eq!(
            zone_to_pin(None, Some(link), None).as_deref(),
            Some("America/Edmonton")
        );
        assert_eq!(
            zone_to_pin(None, None, Some("Europe/Paris\n")).as_deref(),
            Some("Europe/Paris")
        );
        assert_eq!(zone_to_pin(Some(Path::new("/elsewhere")), None, None), None);
        assert_eq!(zone_to_pin(None, None, Some("  ")), None);
    }

    use super::{
        graft_under, panic_message, panic_wording, pick_installed, redact_panic_payload, zone_name,
    };
    use std::path::Path;

    #[test]
    fn only_zone_name_reaches_environment() {
        assert_eq!(
            zone_name(Some("America/Edmonton")),
            Some("America/Edmonton")
        );
        assert_eq!(zone_name(Some("Etc/GMT+10")), Some("Etc/GMT+10"));
        assert_eq!(zone_name(Some("  UTC \n")), Some("UTC"));

        for refused in [
            None,
            Some(""),
            Some("   "),
            Some("UTC:evil"),
            Some("UTC\0evil"),
            Some("../../etc/shadow"),
            Some("$(id)"),
            Some("Zone With Space"),
            Some("/etc/shadow"),
        ] {
            assert_eq!(zone_name(refused), None, "{refused:?} passed");
        }
        assert_eq!(zone_name(Some(&"A".repeat(65))), None);
    }

    #[test]
    fn file_zone_passes_name_check() {
        let bad_link = Path::new("/usr/share/zoneinfo/../../../etc/shadow");
        assert_eq!(zone_to_pin(None, Some(bad_link), None), None);
        assert_eq!(zone_to_pin(None, None, Some("UTC\0evil")), None);
        assert_eq!(zone_to_pin(None, None, Some("$(id)")), None);
        assert_eq!(
            zone_to_pin(None, Some(bad_link), Some("Europe/Paris")).as_deref(),
            Some("Europe/Paris"),
            "falls back to file"
        );
        let link = Path::new("/usr/share/zoneinfo/Etc/GMT+10");
        assert_eq!(
            zone_to_pin(None, Some(link), None).as_deref(),
            Some("Etc/GMT+10")
        );
    }

    #[test]
    fn appimage_prefers_own_files() {
        let absolute = Path::new("/usr/share/breve/breve.gresource");
        let appdir = Path::new("/tmp/.mount_x");
        let own = appdir.join("usr/share/breve/breve.gresource");
        let both = |_: &Path| true;
        assert_eq!(pick_installed(absolute, Some(appdir), both), Some(own));
        assert_eq!(
            pick_installed(absolute, None, both).as_deref(),
            Some(absolute)
        );
        let system_only = |path: &Path| path == absolute;
        assert_eq!(
            pick_installed(absolute, Some(appdir), system_only).as_deref(),
            Some(absolute)
        );
    }

    #[test]
    fn no_install_is_none() {
        let absolute = Path::new("/usr/share/breve/fonts");
        let none = |_: &Path| false;
        assert_eq!(pick_installed(absolute, Some(Path::new("/a")), none), None);
        assert_eq!(pick_installed(absolute, None, none), None);
    }

    #[test]
    fn graft_joins_path_under_prefix() {
        let out = graft_under(Path::new("/app"), Path::new("/usr/share/breve/x.gresource"));
        assert_eq!(out, Path::new("/app/usr/share/breve/x.gresource"));
    }

    #[test]
    fn graft_drops_parent_steps() {
        let out = graft_under(Path::new("/app"), Path::new("/usr/../share/x"));
        assert_eq!(out, Path::new("/app/usr/share/x"));
    }

    #[cfg(windows)]
    #[test]
    fn graft_drops_drive_and_root() {
        let out = graft_under(Path::new(r"D:\Breve"), Path::new(r"C:\breve\share\x"));
        assert_eq!(out, Path::new(r"D:\Breve\breve\share\x"));
    }

    #[test]
    fn graft_tolerates_relative_input() {
        let out = graft_under(Path::new("/app"), Path::new("usr/share/x"));
        assert_eq!(out, Path::new("/app/usr/share/x"));
    }

    #[test]
    fn panic_line_names_location_message() {
        let line = panic_message("src/chat/mod.rs:42:9", "the timeline went away");
        assert!(line.contains("src/chat/mod.rs:42:9"), "no place: {line}");
        assert!(
            line.contains("the timeline went away"),
            "no message: {line}"
        );
        // A grep for the marker must find it whatever the payload says.
        assert!(line.starts_with("BREVE PANIC"), "no marker: {line}");
    }

    #[test]
    fn hook_reads_real_panic() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let inherited = std::panic::take_hook();
        std::panic::set_hook(Box::new({
            let seen = std::sync::Arc::clone(&seen);
            move |info| {
                seen.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(panic_wording(info));
            }
        }));

        let _ = std::panic::catch_unwind(|| panic!("a literal payload"));
        let _ = std::panic::catch_unwind(|| panic!("a {} payload", "formatted"));
        let body = String::from("é the secret body of a message");
        let _ = std::panic::catch_unwind(|| body[0..1].len());
        std::panic::set_hook(inherited);

        let lines = seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("a literal payload"), "{}", lines[0]);
        assert!(lines[1].contains("a formatted payload"), "{}", lines[1]);
        assert!(lines[2].contains("not a char boundary"), "{}", lines[2]);
        assert!(!lines[2].contains("secret"), "{}", lines[2]);
        assert!(!lines[2].contains('é'), "{}", lines[2]);
        assert!(lines[0].contains("src/lib.rs"), "{}", lines[0]);
    }

    #[test]
    fn panic_payload_drops_user_text() {
        let quoted = "byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2) of `é a private message`";
        assert_eq!(
            redact_panic_payload(quoted),
            "byte index 1 is not a char boundary"
        );
        let range = "byte index 40 is out of bounds of `a private message`";
        assert_eq!(
            redact_panic_payload(range),
            "byte index 40 is out of bounds"
        );
        assert_eq!(redact_panic_payload("plain words"), "plain words");
        // A range that ends before it starts quotes the string after "slicing".
        let reversed = "begin <= end (4 <= 2) when slicing `a private message`";
        assert_eq!(redact_panic_payload(reversed), "begin <= end (4 <= 2)");
        // The Debug text of an error can contain a name or a body, so only the kind stays.
        let unwrap = "called `Result::unwrap()` on an `Err` value: Http(\"@alice: hello\")";
        assert_eq!(
            redact_panic_payload(unwrap),
            "called `Result::unwrap()` on an `Err` value"
        );
        let assertion = "assertion `left == right` failed\n  left: \"secret\"";
        assert_eq!(
            redact_panic_payload(assertion),
            "assertion `left == right` failed"
        );
        assert_eq!(redact_panic_payload(&"x".repeat(500)).len(), 200);
    }
}
