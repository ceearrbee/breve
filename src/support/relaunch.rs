//! Starts Breve again with the same profile, for a setting read only at start. The new process
//! starts after the main loop ends and waits until this one gives up its bus name or instance lock.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gtk::gio;
use gtk::prelude::*;

use crate::profile::launcher::Install;
use crate::profile::Profile;

/// Set in the environment of the new process to make it wait for the old one.
pub(crate) const ENV: &str = "BREVE_RELAUNCH";

static COMMITTED: AtomicBool = AtomicBool::new(false);

/// Call when the quit can no longer be cancelled. Breve restarts once the main loop ends.
pub(crate) fn commit() {
    COMMITTED.store(true, Ordering::SeqCst);
}

/// Command for the new process. A Flatpak sandbox ends with its first process, so the
/// restart goes through the portal with `flatpak-spawn`.
pub(crate) fn command(install: Install, profile: &Profile) -> Option<Vec<String>> {
    match install {
        Install::Flatpak => {
            let inner = Install::Native("/app/bin/breve".into()).command(profile)?;
            let mut command = vec!["flatpak-spawn".to_owned(), format!("--env={ENV}=1")];
            command.extend(inner);
            Some(command)
        }
        other => other.command(profile),
    }
}

/// Starts the new process if a restart was asked for. Call after the main loop ends.
#[expect(clippy::expect_used, reason = "build invariant")]
pub(crate) fn after_exit(profile: &Profile) {
    if !COMMITTED.load(Ordering::SeqCst) {
        return;
    }
    let install = Install::detect().map(|install| match install {
        Install::Native(path) => Install::Native(program_path(path)),
        other => other,
    });
    let Some(command) = install.and_then(|install| command(install, profile)) else {
        tracing::warn!("Breve can't restart itself: no program path");
        return;
    };
    let (program, args) = command.split_first().expect("a program");
    let spawned = std::process::Command::new(program)
        .args(args)
        .env(ENV, "1")
        .env_remove("BREVE_PROFILE")
        .stdin(std::process::Stdio::null())
        .spawn();
    if let Err(error) = spawned {
        tracing::warn!(%error, "Breve didn't restart");
    }
}

// Linux appends " (deleted)" to the running program's path after an upgrade in place.
// Strip that suffix.
fn program_path(path: std::path::PathBuf) -> std::path::PathBuf {
    match path
        .to_str()
        .and_then(|text| text.strip_suffix(" (deleted)"))
    {
        Some(kept) => kept.into(),
        None => path,
    }
}

/// In a restarted process, waits up to 10 s for the old process to release `bus_id` and the
/// instance lock, and returns false if it still holds them. Call before the log, the instance
/// claim and the runtime.
pub(crate) fn wait_for_previous(bus_id: &str, lock: &std::path::Path) -> bool {
    if std::env::var_os(ENV).is_none() {
        return true;
    }
    // Before any thread starts, like the other `set_var` calls in `main`.
    std::env::remove_var(ENV);
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok();
    // The old process gives up its bus name before its instance lock, so wait for both.
    let held = || {
        bus.as_ref()
            .is_some_and(|connection| name_has_owner(connection, bus_id))
            || matches!(crate::support::instance::lock(lock), Ok(None))
    };
    wait_while(held, 100, Duration::from_millis(100))
}

fn wait_while(mut held: impl FnMut() -> bool, tries: u32, pause: Duration) -> bool {
    for _ in 0..tries {
        if !held() {
            return true;
        }
        std::thread::sleep(pause);
    }
    !held()
}

#[expect(clippy::expect_used, reason = "build invariant")]
fn name_has_owner(connection: &gio::DBusConnection, name: &str) -> bool {
    connection
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(name,).to_variant()),
            Some(glib::VariantTy::new("(b)").expect("a valid type")),
            gio::DBusCallFlags::NONE,
            1_000,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|reply| reply.get::<(bool,)>())
        .is_some_and(|(owned,)| owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::ProfileName;

    fn work() -> Profile {
        let name = ProfileName::parse("work").unwrap().named().unwrap();
        Profile::named(name, false, None)
    }

    #[test]
    fn native_build_starts_own_program() {
        let command = command(Install::Native("/opt/breve".into()), &work()).unwrap();
        assert_eq!(command, ["/opt/breve", "--profile", "work"]);
    }

    #[test]
    fn flatpak_starts_waiting_sandbox() {
        let command = command(Install::Flatpak, &work()).unwrap();
        assert_eq!(
            command,
            [
                "flatpak-spawn",
                "--env=BREVE_RELAUNCH=1",
                "/app/bin/breve",
                "--profile",
                "work"
            ]
        );
    }

    #[test]
    fn upgrade_restarts_from_new_file() {
        assert_eq!(
            program_path("/opt/breve/breve (deleted)".into()),
            std::path::PathBuf::from("/opt/breve/breve")
        );
        assert_eq!(
            program_path("/opt/breve/breve".into()),
            std::path::PathBuf::from("/opt/breve/breve")
        );
    }

    #[test]
    fn wait_ends_on_exit() {
        let mut checks = 0;
        let freed = wait_while(
            || {
                checks += 1;
                checks < 3
            },
            10,
            Duration::ZERO,
        );
        assert!(freed);
        assert_eq!(checks, 3);
    }

    #[test]
    fn wait_gives_up_after_tries() {
        let mut checks = 0;
        let freed = wait_while(
            || {
                checks += 1;
                true
            },
            4,
            Duration::ZERO,
        );
        assert!(!freed);
        assert_eq!(checks, 5);
    }
}
