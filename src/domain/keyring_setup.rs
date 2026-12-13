//! Steps that make a keyring available, from what the probe found. oo7 uses the Secret Service
//! on the session bus, or the `org.freedesktop.portal.Secret` portal in a Flatpak.

use gettextrs::gettext;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Package {
    #[default]
    Source,
    AppImage,
    Flatpak,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Distro {
    Apt,
    Dnf,
    Zypper,
    Pacman,
    /// FreeBSD.
    Pkg,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag for each fact of the host"
)]
pub(crate) struct Facts {
    pub wsl: bool,
    pub package: Package,
    /// systemd is PID 1.
    pub systemd: bool,
    pub bus: bool,
    /// Something owns `org.freedesktop.secrets`, or the bus can start it.
    pub secret_service: bool,
    /// The portal answers with an `org.freedesktop.portal.Secret` interface.
    pub portal_secret: bool,
    pub distro: Distro,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// WSL without systemd. systemd starts the user bus and the keyring.
    TurnOnSystemd,
    Install(Vec<&'static str>),
    /// The portal picks a Secret backend from `portals.conf` or from the desktop. WSL names no
    /// desktop, which makes the file name GNOME Keyring.
    ChoosePortal,
    /// GNOME Keyring asks for a new password at the first save.
    FirstPassword,
    Restart {
        wsl: bool,
    },
}

/// Whether Breve can keep a session on this host.
pub(crate) fn ready(facts: Facts) -> bool {
    facts.bus
        && match facts.package {
            // The Flatpak has no talk permission on `org.freedesktop.secrets`.
            Package::Flatpak => facts.portal_secret,
            Package::Source | Package::AppImage => facts.secret_service,
        }
}

/// The packages that `facts` is missing, in install order, without duplicates.
pub(crate) fn packages(facts: Facts) -> Vec<&'static str> {
    let mut out = Vec::new();
    if !facts.bus && facts.distro == Distro::Apt {
        out.push("dbus-user-session");
    }
    let flatpak = facts.package == Package::Flatpak;
    let portal_missing = flatpak && !facts.portal_secret;
    // GNOME Keyring also provides the portal's Secret backend. The sandbox hides the Secret
    // Service. A Flatpak uses only the portal.
    if portal_missing || (!flatpak && !facts.secret_service) {
        out.push("gnome-keyring");
    }
    if portal_missing {
        out.extend(["xdg-desktop-portal", "xdg-desktop-portal-gtk"]);
    }
    out
}

/// The steps for `facts`, in order. A host that is ready has none.
pub(crate) fn steps(facts: Facts) -> Vec<Step> {
    if ready(facts) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if facts.wsl && !facts.systemd {
        out.push(Step::TurnOnSystemd);
    }
    let packages = packages(facts);
    let flatpak = facts.package == Package::Flatpak;
    let new_keyring = packages.contains(&"gnome-keyring");
    if !packages.is_empty() {
        out.push(Step::Install(packages));
    }
    // On a desktop, the desktop picks the backend. A file from Breve would only get in the way.
    if flatpak && facts.wsl && !facts.portal_secret {
        out.push(Step::ChoosePortal);
    }
    if new_keyring && facts.wsl {
        out.push(Step::FirstPassword);
    }
    out.push(Step::Restart { wsl: facts.wsl });
    out
}

/// One command that installs `packages`, or `None` when Breve doesn't know the package manager.
pub(crate) fn install_command(distro: Distro, packages: &[&str]) -> Option<String> {
    let manager = match distro {
        Distro::Apt => "sudo apt install",
        Distro::Dnf => "sudo dnf install",
        Distro::Zypper => "sudo zypper install",
        Distro::Pacman => "sudo pacman -S",
        Distro::Pkg => "sudo pkg install",
        Distro::Unknown => return None,
    };
    (!packages.is_empty()).then(|| format!("{manager} {}", packages.join(" ")))
}

pub(crate) fn distro_from_os_release(text: &str) -> Distro {
    let value = |key: &str| {
        text.lines()
            .filter_map(|line| line.trim().split_once('='))
            .find(|(name, _)| name.trim() == key)
            .map(|(_, value)| value.trim().trim_matches(['"', '\'']).to_ascii_lowercase())
            .unwrap_or_default()
    };
    let (id, like) = (value("ID"), value("ID_LIKE"));
    std::iter::once(id.as_str())
        .chain(like.split_whitespace())
        .find_map(family)
        .unwrap_or(Distro::Unknown)
}

fn family(name: &str) -> Option<Distro> {
    match name {
        "debian" | "ubuntu" => Some(Distro::Apt),
        "fedora" | "rhel" | "centos" => Some(Distro::Dnf),
        "opensuse" | "suse" | "sles" | "opensuse-tumbleweed" | "opensuse-leap" => {
            Some(Distro::Zypper)
        }
        "arch" => Some(Distro::Pacman),
        "freebsd" => Some(Distro::Pkg),
        _ => None,
    }
}

/// The lines that turn on systemd in `/etc/wsl.conf`.
pub(crate) const WSL_CONF_LINES: &str = "[boot]\nsystemd=true";

/// Writes a `portals.conf` that names GNOME Keyring for the Secret portal and lets the portal take
/// the first backend it finds for the rest. A file that already exists is left alone.
pub(crate) const PORTAL_CONF_COMMAND: &str = "f=~/.config/xdg-desktop-portal/portals.conf; mkdir -p \"${f%/*}\" && test ! -e \"$f\" && printf '[preferred]\\ndefault=*\\norg.freedesktop.impl.portal.Secret=gnome-keyring\\n' > \"$f\"";

/// The text shown for `step`, as a title, a body and optional text to copy.
pub(crate) fn text(step: &Step, distro: Distro) -> (String, String, Option<String>) {
    match step {
        Step::TurnOnSystemd => (
            gettext("Turn On systemd"),
            gettext("Edit /etc/wsl.conf as root, for example with “sudo nano /etc/wsl.conf”. Add these lines. If the file already has a [boot] section, add only the second line to that section. systemd needs WSL 2."),
            Some(WSL_CONF_LINES.to_owned()),
        ),
        Step::Install(packages) => (
            gettext("Install the Keyring"),
            gettext("Install these packages: {packages}.")
                .replace("{packages}", &packages.join(", ")),
            install_command(distro, packages),
        ),
        Step::ChoosePortal => (
            gettext("Choose the Keyring for the Portal"),
            gettext("WSL doesn't set a desktop environment, so the portal can't find GNOME Keyring automatically. This command creates the portal config file if it doesn't exist. If it already exists, add “org.freedesktop.impl.portal.Secret=gnome-keyring” under [preferred]."),
            Some(PORTAL_CONF_COMMAND.to_owned()),
        ),
        Step::FirstPassword => (
            gettext("Make a Keyring Password"),
            gettext("The first time your session is saved, the keyring will prompt for a password. Enter a new one or your existing keyring password. Because WSL doesn't unlock the keyring on login, you will need to enter it each time WSL starts."),
            None,
        ),
        Step::Restart { wsl: true } => (
            gettext("Start WSL Again"),
            gettext("Run this command in Windows, then reopen Breve."),
            Some("wsl --shutdown".to_owned()),
        ),
        Step::Restart { wsl: false } => (
            gettext("Sign In to the Computer Again"),
            gettext("Sign out of your computer, sign back in, and reopen Breve."),
            None,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY_WSL: Facts = Facts {
        wsl: true,
        package: Package::AppImage,
        systemd: true,
        bus: true,
        secret_service: true,
        portal_secret: false,
        distro: Distro::Apt,
    };

    #[test]
    fn ready_host_has_no_steps() {
        assert!(ready(READY_WSL));
        assert!(steps(READY_WSL).is_empty());
        let flatpak = Facts {
            package: Package::Flatpak,
            portal_secret: true,
            ..READY_WSL
        };
        assert!(steps(flatpak).is_empty());
    }

    #[test]
    fn bare_wsl_lists_ordered_steps() {
        let bare = Facts {
            systemd: false,
            bus: false,
            secret_service: false,
            ..READY_WSL
        };
        assert_eq!(
            steps(bare),
            [
                Step::TurnOnSystemd,
                Step::Install(vec!["dbus-user-session", "gnome-keyring"]),
                Step::FirstPassword,
                Step::Restart { wsl: true },
            ]
        );
    }

    #[test]
    fn missing_keyring_is_one_install() {
        let found = steps(Facts {
            secret_service: false,
            ..READY_WSL
        });
        assert_eq!(found[0], Step::Install(vec!["gnome-keyring"]));
        assert!(found.contains(&Step::FirstPassword));
    }

    #[test]
    fn flatpak_needs_portal_appimage_not() {
        // The sandbox hides the Secret Service. The probe never finds it in a Flatpak.
        let flatpak = Facts {
            package: Package::Flatpak,
            secret_service: false,
            ..READY_WSL
        };
        assert!(!ready(flatpak));
        assert_eq!(
            steps(flatpak)[0],
            Step::Install(vec![
                "gnome-keyring",
                "xdg-desktop-portal",
                "xdg-desktop-portal-gtk"
            ])
        );
        assert_eq!(steps(flatpak)[1], Step::ChoosePortal);
        assert!(steps(flatpak).contains(&Step::FirstPassword));
        let desktop = Facts {
            wsl: false,
            ..flatpak
        };
        assert!(
            !steps(desktop).contains(&Step::ChoosePortal),
            "desktop picks backend"
        );
        assert!(ready(READY_WSL), "AppImage needs no portal");
    }

    #[test]
    fn plain_host_no_wsl_step() {
        let linux = Facts {
            wsl: false,
            systemd: false,
            secret_service: false,
            ..READY_WSL
        };
        let found = steps(linux);
        assert!(!found.contains(&Step::TurnOnSystemd));
        assert!(!found.contains(&Step::FirstPassword));
        assert_eq!(found.last(), Some(&Step::Restart { wsl: false }));
    }

    #[test]
    fn dnf_installs_only_gnome_keyring() {
        let fedora = Facts {
            bus: false,
            secret_service: false,
            distro: Distro::Dnf,
            ..READY_WSL
        };
        assert_eq!(packages(fedora), ["gnome-keyring"]);
    }

    #[test]
    fn each_family_has_install_command() {
        let pkgs = ["gnome-keyring"];
        assert_eq!(
            install_command(Distro::Apt, &pkgs).as_deref(),
            Some("sudo apt install gnome-keyring")
        );
        assert_eq!(
            install_command(Distro::Pacman, &pkgs).as_deref(),
            Some("sudo pacman -S gnome-keyring")
        );
        assert_eq!(
            install_command(Distro::Pkg, &pkgs).as_deref(),
            Some("sudo pkg install gnome-keyring")
        );
        assert_eq!(install_command(Distro::Unknown, &pkgs), None);
        assert_eq!(install_command(Distro::Dnf, &[]), None);
    }

    #[test]
    fn unknown_distro_lists_package_without_command() {
        let facts = Facts {
            secret_service: false,
            distro: Distro::Unknown,
            ..READY_WSL
        };
        let step = &steps(facts)[0];
        let (_, body, command) = text(step, Distro::Unknown);
        assert!(body.contains("gnome-keyring"));
        assert_eq!(command, None);
    }

    #[test]
    fn os_release_maps_to_family() {
        assert_eq!(distro_from_os_release("ID=ubuntu\n"), Distro::Apt);
        assert_eq!(
            distro_from_os_release("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n"),
            Distro::Apt
        );
        assert_eq!(distro_from_os_release("ID=\"fedora\""), Distro::Dnf);
        assert_eq!(
            distro_from_os_release("ID=opensuse-tumbleweed\nID_LIKE=\"opensuse suse\""),
            Distro::Zypper
        );
        assert_eq!(distro_from_os_release("ID=arch"), Distro::Pacman);
        assert_eq!(
            distro_from_os_release("NAME=FreeBSD\nID=freebsd\n"),
            Distro::Pkg
        );
        assert_eq!(distro_from_os_release("ID=nixos"), Distro::Unknown);
    }

    #[test]
    fn broken_os_release_is_unknown() {
        for text in ["", "garbage", "=\n==\nID", "ID_LIKE=", "\u{0}ID=ubuntu"] {
            assert_eq!(distro_from_os_release(text), Distro::Unknown, "{text:?}");
        }
    }

    #[test]
    fn each_step_has_title_body() {
        for step in [
            Step::TurnOnSystemd,
            Step::Install(vec!["gnome-keyring"]),
            Step::ChoosePortal,
            Step::FirstPassword,
            Step::Restart { wsl: true },
            Step::Restart { wsl: false },
        ] {
            let (title, body, _) = text(&step, Distro::Apt);
            assert!(!title.is_empty() && !body.is_empty(), "{step:?}");
        }
        let (_, _, lines) = text(&Step::TurnOnSystemd, Distro::Apt);
        assert_eq!(lines.as_deref(), Some(WSL_CONF_LINES));
        let (_, _, command) = text(&Step::ChoosePortal, Distro::Apt);
        let command = command.expect("a command");
        assert!(command.contains("org.freedesktop.impl.portal.Secret=gnome-keyring"));
        assert!(command.contains("[preferred]"));
        assert!(command.contains("default=*"), "no own backend");
        assert!(command.contains("test ! -e"), "an existing file stays");
    }
}
