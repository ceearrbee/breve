//! Probes this host for a keyring. [`crate::domain::keyring_setup`] turns the facts into steps.

use std::path::Path;

use gtk::{gio, glib, prelude::*};

use crate::domain::keyring_setup::{distro_from_os_release, Facts, Package};

const SECRETS: &str = "org.freedesktop.secrets";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SECRET: &str = "org.freedesktop.portal.Secret";

// Time limit in milliseconds for one bus call. The portal may start during the call and gets
// more time.
const CALL_MS: i32 = 2000;
const PORTAL_MS: i32 = 5000;

pub(super) async fn probe() -> Facts {
    let mut facts = fallback();
    if !has_bus_address() {
        return facts;
    }
    let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else {
        return facts;
    };
    facts.bus = true;
    // The sandbox hides the Secret Service and a Flatpak asks only the portal. It also hides the
    // host's systemd. On WSL the session bus comes from systemd.
    if facts.package == Package::Flatpak {
        facts.systemd = true;
        facts.portal_secret = portal_has_secret(&bus).await;
    } else {
        facts.secret_service = name_available(&bus, SECRETS).await;
    }
    facts
}

/// The facts that need no bus. Assumes no bus and no keyring.
pub(super) fn fallback() -> Facts {
    let package = running_package();
    let sandboxed = package == Package::Flatpak;
    Facts {
        wsl: crate::support::wsl::is_wsl(),
        package,
        // The sandbox hides the host's systemd. `probe` decides it from the bus.
        systemd: !sandboxed && Path::new("/run/systemd/system").is_dir(),
        distro: distro_from_os_release(&host_os_release(sandboxed)),
        ..Facts::default()
    }
}

// The host's os-release. A Flatpak sees the runtime's at `/etc` and the host's under `/run/host`.
fn host_os_release(sandboxed: bool) -> String {
    let paths: &[&str] = if sandboxed {
        &["/run/host/os-release", "/run/host/etc/os-release"]
    } else {
        &["/etc/os-release", "/usr/lib/os-release"]
    };
    paths
        .iter()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .unwrap_or_default()
}

pub(crate) fn running_package() -> Package {
    package_from(
        Path::new("/.flatpak-info").exists(),
        crate::shell::updates::runs_as_appimage(),
    )
}

// Checks Flatpak first: its runtime can also set an `APPIMAGE` variable.
fn package_from(flatpak: bool, appimage: bool) -> Package {
    if flatpak {
        Package::Flatpak
    } else if appimage {
        Package::AppImage
    } else {
        Package::Source
    }
}

fn has_bus_address() -> bool {
    let runtime_bus =
        std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|dir| Path::new(&dir).join("bus").exists());
    !crate::support::wsl::no_session_bus_from(
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").as_deref(),
        runtime_bus,
    )
}

async fn call(
    bus: &gio::DBusConnection,
    (dest, path, iface, method): (&str, &str, &str, &str),
    args: Option<glib::Variant>,
    reply: &'static str,
    timeout: i32,
) -> Option<glib::Variant> {
    bus.call_future(
        Some(dest),
        path,
        iface,
        method,
        args.as_ref(),
        glib::VariantTy::new(reply).ok(),
        gio::DBusCallFlags::NONE,
        timeout,
    )
    .await
    .ok()
}

// Whether something owns `name` or the bus can start it.
async fn name_available(bus: &gio::DBusConnection, name: &str) -> bool {
    let dbus = (
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    );
    let owned = call(
        bus,
        (dbus.0, dbus.1, dbus.2, "NameHasOwner"),
        Some((name,).to_variant()),
        "(b)",
        CALL_MS,
    )
    .await
    .and_then(|reply| reply.child_value(0).get::<bool>());
    if owned == Some(true) {
        return true;
    }
    call(
        bus,
        (dbus.0, dbus.1, dbus.2, "ListActivatableNames"),
        None,
        "(as)",
        CALL_MS,
    )
    .await
    .and_then(|reply| reply.child_value(0).get::<Vec<String>>())
    .is_some_and(|names| names.iter().any(|known| known == name))
}

// The portal exports the Secret interface only where a backend implements it.
async fn portal_has_secret(bus: &gio::DBusConnection) -> bool {
    call(
        bus,
        (
            PORTAL,
            PORTAL_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
        ),
        Some((PORTAL_SECRET, "version").to_variant()),
        "(v)",
        PORTAL_MS,
    )
    .await
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpak_wins_over_appimage_variable() {
        assert_eq!(package_from(true, true), Package::Flatpak);
        assert_eq!(package_from(false, true), Package::AppImage);
        assert_eq!(package_from(false, false), Package::Source);
    }
}
