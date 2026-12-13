//! Windows Subsystem for Linux detection and environment defaults. `WSLg` gives Wayland, X11
//! and audio, but often no session bus, portal, tray or notification service.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::Path;

// Files the WSL kernel shows while it can start a Windows program. A WSL with
// systemd registers the second name.
const INTEROP: [&str; 2] = [
    "/proc/sys/fs/binfmt_misc/WSLInterop",
    "/proc/sys/fs/binfmt_misc/WSLInterop-late",
];

// The kernel release, which names Microsoft under WSL.
const OSRELEASE: &str = "/proc/sys/kernel/osrelease";

const OVERRIDE: &str = "BREVE_WSL";

pub(crate) fn is_wsl() -> bool {
    use std::sync::OnceLock;
    static WSL: OnceLock<bool> = OnceLock::new();
    *WSL.get_or_init(|| {
        override_from(std::env::var_os(OVERRIDE).as_deref()).unwrap_or_else(|| {
            wsl_from(
                std::env::var_os("WSL_DISTRO_NAME").as_deref(),
                INTEROP.iter().any(|path| Path::new(path).exists()),
                &std::fs::read_to_string(OSRELEASE).unwrap_or_default(),
            )
        })
    })
}

// The value of `BREVE_WSL`: `Some` for yes or no, `None` to detect.
fn override_from(value: Option<&OsStr>) -> Option<bool> {
    match value?.to_str()?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

// WSL sets `WSL_DISTRO_NAME` in every shell. The interop file and the kernel
// release cover a process started with a clean environment.
fn wsl_from(distro: Option<&OsStr>, interop_exists: bool, kernel_release: &str) -> bool {
    distro.is_some_and(|name| !name.is_empty())
        || interop_exists
        || kernel_release.to_ascii_lowercase().contains("microsoft")
}

pub(crate) fn no_session_bus_from(address: Option<&OsStr>, runtime_bus_exists: bool) -> bool {
    address.is_none_or(OsStr::is_empty) && !runtime_bus_exists
}

// The bus of the user's systemd session, where the environment names none. `WSLg` points
// `XDG_RUNTIME_DIR` at its own folder. A program started from the Windows menu has no login
// that sets `DBUS_SESSION_BUS_ADDRESS` and misses a bus that systemd runs.
fn user_bus_address(no_bus: bool, uid: u32, exists: impl Fn(&Path) -> bool) -> Option<String> {
    let socket = format!("/run/user/{uid}/bus");
    (no_bus && exists(Path::new(&socket))).then(|| format!("unix:path={socket}"))
}

// The environment defaults for this host, as `(name, value)` pairs. A variable the
// user set is never in the list.
fn defaults_from(
    wsl: bool,
    no_session_bus: bool,
    is_set: impl Fn(&str) -> bool,
) -> Vec<(&'static str, &'static str)> {
    let mut defaults = Vec::new();
    // dconf can't write with no bus, so settings go to a file.
    if no_session_bus {
        defaults.push(("GSETTINGS_BACKEND", "keyfile"));
        // With no bus no screen reader listens, and the GTK test context crashes on an
        // announcement, libadwaita's included.
        defaults.push(("GTK_A11Y", "none"));
    }
    // Vulkan on WSLg goes through the d3d12 layer of Mesa, which draws badly.
    if wsl {
        defaults.push(("GSK_RENDERER", "gl"));
    }
    defaults.retain(|(name, _)| !is_set(name));
    defaults
}

/// Sets the defaults for this host. Call before GTK or GIO starts and before any thread
/// starts. `set_var` isn't safe while another thread reads the environment.
pub(crate) fn apply_environment_defaults() {
    let runtime_bus =
        std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|dir| Path::new(&dir).join("bus").exists());
    let no_bus = no_session_bus_from(
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").as_deref(),
        runtime_bus,
    );
    // SAFETY: getuid has no failure mode and touches no memory of ours.
    #[cfg(unix)]
    let uid = unsafe { libc::getuid() };
    #[cfg(not(unix))]
    let uid = 0;
    // The keyring finds the bus. The settings stay in their keyfile and accessibility stays off,
    // as before. dconf or the accessibility bus may be missing.
    if let Some(address) = user_bus_address(is_wsl() && no_bus, uid, Path::exists) {
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address);
    }
    for (name, value) in defaults_from(is_wsl(), no_bus, |name| std::env::var_os(name).is_some()) {
        std::env::set_var(name, value);
    }
}

/// A Windows program by its path on the default mount of drive C, else by name on
/// `PATH`. The path keeps a same-named program in a Linux directory out.
pub(crate) fn windows_program(path: &'static str, name: &'static str) -> &'static str {
    if Path::new(path).exists() {
        path
    } else {
        name
    }
}

// The folder a Windows program starts in. WSL maps the working directory to a
// Windows path, and a FUSE mount such as an `AppImage`'s doesn't map.
const WINDOWS_DIR: &str = "/mnt/c/Windows";

// Folder of the interop sockets, one `<pid>_interop` per session.
const RUN_WSL: &str = "/run/WSL";

/// A Windows program with no Linux setting in its environment, started from a
/// folder that Windows can read and with a live interop socket.
pub(crate) fn windows_command(program: &str) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command
        .env_remove("GSETTINGS_BACKEND")
        .env_remove("GSK_RENDERER")
        .current_dir(if Path::new(WINDOWS_DIR).is_dir() {
            WINDOWS_DIR
        } else {
            "/"
        })
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let entries: Vec<String> = std::fs::read_dir(RUN_WSL)
        .map(|dir| {
            dir.filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    let current = std::env::var_os("WSL_INTEROP");
    if let Some(socket) = interop_socket(current.as_deref(), Path::exists, &entries) {
        command.env("WSL_INTEROP", socket);
    }
    command
}

// The interop socket to give a Windows program, or `None` if `current` still
// exists. A process that a desktop launcher started has no `WSL_INTEROP`, and a
// Windows program then starts and reaches nothing.
fn interop_socket(
    current: Option<&OsStr>,
    exists: impl Fn(&Path) -> bool,
    entries: &[String],
) -> Option<std::path::PathBuf> {
    if current.is_some_and(|path| exists(Path::new(path))) {
        return None;
    }
    entries
        .iter()
        .filter_map(|name| {
            let pid: u32 = name.strip_suffix("_interop")?.parse().ok()?;
            Some((pid, name))
        })
        .max_by_key(|(pid, _)| *pid)
        .map(|(_, name)| Path::new(RUN_WSL).join(name))
}

// A Windows program that opens a URL, and the exit codes of a good open.
struct Opener {
    path: &'static str,
    name: &'static str,
    args: &'static [&'static str],
    good: &'static [i32],
}

// `rundll32.exe` hands the URL to the protocol handler. The `explorer.exe` fallback opens a
// folder on a URL it can't pass on, and exits 1 even on success. One argument each, no shell.
// Not `wslview`, which puts the URL in a PowerShell string where `$(...)` runs.
const OPENERS: [Opener; 2] = [
    Opener {
        path: "/mnt/c/Windows/System32/rundll32.exe",
        name: "rundll32.exe",
        args: &["url.dll,FileProtocolHandler"],
        good: &[0],
    },
    Opener {
        path: "/mnt/c/Windows/explorer.exe",
        name: "explorer.exe",
        args: &[],
        good: &[0, 1],
    },
];

// How long to wait for an opener to exit. One still running after that counts as
// started.
const OPEN_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Opens `uri` in the Windows application that handles it. `done` gets whether a
/// program took it, on the main thread.
pub(crate) fn open_on_windows(uri: &str, done: impl FnOnce(bool) + 'static) {
    let Some(address) = safe_url(uri) else {
        tracing::warn!("address kind not passed to Windows");
        done(false);
        return;
    };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let opened = OPENERS.iter().any(|opener| try_open(opener, &address));
        let _ = sender.send(opened);
    });
    glib::spawn_future_local(async move {
        done(receiver.await.unwrap_or(false));
    });
}

fn try_open(opener: &Opener, address: &str) -> bool {
    let program = windows_program(opener.path, opener.name);
    let spawned = windows_command(program)
        .args(opener.args)
        .arg(address)
        .stderr(std::process::Stdio::piped())
        .spawn();
    let child = match spawned {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!(program = opener.name, %error, "Windows program failed to start");
            return false;
        }
    };
    let (code, errors) = settle(child);
    if opened(opener.good, code, &errors) {
        tracing::info!(program = opener.name, "address passed to Windows");
        true
    } else {
        tracing::warn!(
            program = opener.name,
            code,
            error = log_line(&errors, address),
            "Windows did not open address"
        );
        false
    }
}

// The exit code and error output of `child`. One that still runs is reaped later,
// and its output isn't read.
fn settle(mut child: std::process::Child) -> (Option<i32>, String) {
    let code = wait_for(&mut child);
    let mut errors = String::new();
    if code.is_none() {
        reap(child);
    } else if let Some(mut stderr) = child.stderr.take() {
        let _ = std::io::Read::read_to_string(&mut stderr, &mut errors);
    }
    (code, errors)
}

// The exit code of `child`, or `None` while it still runs after [`OPEN_WAIT`].
fn wait_for(child: &mut std::process::Child) -> Option<i32> {
    let deadline = std::time::Instant::now() + OPEN_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.code().unwrap_or(-1)),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Ok(None) => return None,
            Err(_) => return Some(-1),
        }
    }
}

// Whether an opener took the URL. WSL interop writes its own failure to the error output,
// and the exit code then says nothing.
fn opened(good: &[i32], code: Option<i32>, errors: &str) -> bool {
    errors.trim().is_empty() && code.is_none_or(|code| good.contains(&code))
}

// The first line of `errors` for the log, without `address`, which can hold a
// login token.
fn log_line(errors: &str, address: &str) -> String {
    errors
        .lines()
        .next()
        .unwrap_or_default()
        .replace(address, "<address>")
        .chars()
        .take(160)
        .collect()
}

/// Whether `uri` goes to Windows before GTK. Otherwise a Linux browser in the distribution, or
/// a session bus with no portal, takes or holds it.
pub(crate) fn windows_first(uri: &str) -> bool {
    windows_first_from(is_wsl(), uri)
}

fn windows_first_from(wsl: bool, uri: &str) -> bool {
    wsl && safe_url(uri).is_some()
}

// Schemes the Windows shell may get. Any other scheme (`file:`, `search-ms:`, a UNC path, an
// application's handler) can leak a credential or start a program.
const SAFE_SCHEMES: [&str; 3] = crate::support::uri::PLAIN_SCHEMES;

// Characters that a shell or `explorer.exe` reads. Each is percent-encoded, which a server reads
// as the same URL. `&` and escapes stay: a URL needs them. `explorer.exe` gets the URL
// as one argument with no `cmd`. A `%` that starts no escape is encoded too.
const ENCODED: &[char] = &['$', '`', '\'', '(', ')', ';', ',', '"', '|', '^', '!'];

fn safe_url(uri: &str) -> Option<String> {
    let url = url::Url::parse(uri).ok()?;
    if !SAFE_SCHEMES.contains(&url.scheme()) {
        return None;
    }
    if url.scheme() != "mailto" && url.host_str().is_none_or(str::is_empty) {
        return None;
    }
    let text = url.as_str();
    let mut address = String::with_capacity(text.len());
    for (at, character) in text.char_indices() {
        if character == '%' && !starts_escape(&text[at + 1..]) {
            address.push_str("%25");
        } else if ENCODED.contains(&character) {
            let _ = write!(address, "%{:02X}", u32::from(character));
        } else {
            address.push(character);
        }
    }
    Some(address)
}

fn starts_escape(rest: &str) -> bool {
    rest.as_bytes()
        .get(..2)
        .is_some_and(|pair| pair.iter().all(u8::is_ascii_hexdigit))
}

/// Waits for `child` off the main thread so it leaves no zombie.
pub(crate) fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || child.wait());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_url_accepts_web_mail() {
        assert_eq!(
            safe_url("https://example.org/a?b=1&c=%20").as_deref(),
            Some("https://example.org/a?b=1&c=%20")
        );
        assert!(safe_url("http://example.org").is_some());
        assert!(safe_url("mailto:someone@example.org").is_some());
    }

    #[test]
    fn lone_percent_is_encoded() {
        assert_eq!(
            safe_url("https://example.org/a?q=%PATH%&b=%20").as_deref(),
            Some("https://example.org/a?q=%25PATH%25&b=%20")
        );
        assert_eq!(
            safe_url("https://example.org/%").as_deref(),
            Some("https://example.org/%25")
        );
    }

    #[test]
    fn shell_scheme_refused() {
        for uri in [
            "file://host/share/x.lnk",
            "file:///C:/Windows/system32/calc.exe",
            "search-ms:query=x&crumb=location:\\\\host\\share",
            "ms-officecmd:{}",
            "ms-settings:",
            "javascript:alert(1)",
            "matrix:r/room:example.org",
        ] {
            assert_eq!(safe_url(uri), None, "{uri}");
        }
    }

    #[test]
    fn safe_url_refuses_unc_hostless() {
        assert_eq!(safe_url("\\\\host\\share\\a.exe"), None);
        assert_eq!(safe_url("//host/share/a.exe"), None);
        assert_eq!(safe_url("https://"), None);
        assert_eq!(safe_url(""), None);
    }

    #[test]
    fn shell_characters_are_encoded() {
        let address = safe_url("https://x.org/$(Start-Process calc)'`;,\"|^!").expect("web");
        assert!(!address.contains(ENCODED), "{address}");
        assert!(address.starts_with("https://x.org/%24%28Start-Process"));
    }

    #[test]
    fn web_mail_opens_windows_first() {
        assert!(windows_first_from(true, "https://matrix.org/_matrix/sso"));
        assert!(windows_first_from(true, "http://127.0.0.1:8080/"));
        assert!(windows_first_from(true, "mailto:someone@example.org"));
    }

    #[test]
    fn other_scheme_skips_windows() {
        assert!(!windows_first_from(true, "matrix:r/room:example.org"));
        assert!(!windows_first_from(true, "file:///home/a/b.png"));
        assert!(!windows_first_from(false, "https://matrix.org/"));
    }

    #[test]
    fn live_interop_socket_stays() {
        let entries = ["12_interop".to_owned()];
        assert_eq!(
            interop_socket(Some(OsStr::new("/run/WSL/7_interop")), |_| true, &entries),
            None
        );
    }

    #[test]
    fn interop_socket_falls_to_newest() {
        let entries = [
            "8_interop".to_owned(),
            "120_interop".to_owned(),
            "15_interop".to_owned(),
            "notes".to_owned(),
            "x_interop".to_owned(),
        ];
        let expected = Some(Path::new(RUN_WSL).join("120_interop"));
        assert_eq!(interop_socket(None, |_| false, &entries), expected);
        assert_eq!(
            interop_socket(Some(OsStr::new("/run/WSL/1_interop")), |_| false, &entries),
            expected,
            "stale socket replaced"
        );
        assert_eq!(interop_socket(None, |_| false, &[]), None);
    }

    #[test]
    fn opener_with_error_failed() {
        assert!(!opened(
            &[0, 1],
            Some(1),
            "<3>WSL (12) ERROR: UtilConnect failed\n"
        ));
        assert!(!opened(&[0], Some(0), "Exec format error"));
    }

    #[test]
    fn opener_ok_on_exit_running() {
        assert!(opened(&[0, 1], Some(1), ""), "explorer.exe exits with 1");
        assert!(opened(&[0, 1], Some(0), " \n"));
        assert!(opened(&[0], None, ""), "still running");
        assert!(!opened(&[0], Some(1), ""), "rundll32.exe failed");
    }

    #[test]
    fn log_line_holds_no_address() {
        let line = log_line(
            "first error with https://x.org/a?t=secret\nsecond line",
            "https://x.org/a?t=secret",
        );
        assert_eq!(line, "first error with <address>");
        assert!(log_line(&"x".repeat(500), "y").chars().count() <= 160);
    }

    #[test]
    fn rundll32_first_explorer_follows() {
        assert_eq!(OPENERS[0].name, "rundll32.exe");
        assert_eq!(OPENERS[0].args, ["url.dll,FileProtocolHandler"]);
        assert_eq!(OPENERS[0].good, [0]);
        assert_eq!(OPENERS[1].name, "explorer.exe");
    }

    #[test]
    fn named_distribution_is_wsl() {
        assert!(wsl_from(Some(OsStr::new("Ubuntu")), false, ""));
    }

    #[test]
    fn interop_file_alone_suffices() {
        assert!(wsl_from(None, true, ""));
    }

    #[test]
    fn variable_sets_wsl_by_hand() {
        for yes in ["1", "true", "YES", " on "] {
            assert_eq!(override_from(Some(OsStr::new(yes))), Some(true), "{yes}");
        }
        for no in ["0", "false", "No", "off"] {
            assert_eq!(override_from(Some(OsStr::new(no))), Some(false), "{no}");
        }
    }

    #[test]
    fn absent_or_other_value_detects() {
        assert_eq!(override_from(None), None);
        assert_eq!(override_from(Some(OsStr::new(""))), None);
        assert_eq!(override_from(Some(OsStr::new("auto"))), None);
    }

    #[test]
    fn microsoft_kernel_release_matches() {
        assert!(wsl_from(None, false, "6.6.87.2-microsoft-standard-WSL2\n"));
        assert!(wsl_from(None, false, "4.4.0-19041-Microsoft"));
    }

    #[test]
    fn plain_linux_is_not_wsl() {
        assert!(!wsl_from(
            Some(OsStr::new("")),
            false,
            "7.2.11-200.fc44.x86_64"
        ));
        assert!(!wsl_from(None, false, ""));
    }

    #[test]
    fn address_or_socket_is_bus() {
        assert!(!no_session_bus_from(
            Some(OsStr::new("unix:path=/b")),
            false
        ));
        assert!(!no_session_bus_from(None, true));
        assert!(!no_session_bus_from(Some(OsStr::new("")), true));
    }

    #[test]
    fn no_bus_without_address() {
        assert!(no_session_bus_from(None, false));
        assert!(no_session_bus_from(Some(OsStr::new("")), false));
    }

    #[test]
    fn systemd_bus_found_without_environment() {
        let only = |path: &Path| path == Path::new("/run/user/1000/bus");
        assert_eq!(
            user_bus_address(true, 1000, only).as_deref(),
            Some("unix:path=/run/user/1000/bus")
        );
        assert_eq!(user_bus_address(false, 1000, only), None, "a bus is named");
        assert_eq!(user_bus_address(true, 1001, only), None, "no socket");
    }

    #[test]
    fn ordinary_desktop_gets_no_defaults() {
        assert!(defaults_from(false, false, |_| false).is_empty());
    }

    #[test]
    fn keyfile_backend_disables_a11y() {
        assert_eq!(
            defaults_from(false, true, |_| false),
            vec![("GSETTINGS_BACKEND", "keyfile"), ("GTK_A11Y", "none")]
        );
    }

    #[test]
    fn wsl_draws_with_gl() {
        assert_eq!(
            defaults_from(true, false, |_| false),
            vec![("GSK_RENDERER", "gl")]
        );
    }

    #[test]
    fn value_user_set_stays() {
        let set = |name: &str| name == "GSK_RENDERER";
        assert_eq!(
            defaults_from(true, true, set),
            vec![("GSETTINGS_BACKEND", "keyfile"), ("GTK_A11Y", "none")]
        );
        assert!(defaults_from(true, true, |_| true).is_empty());
    }
}
