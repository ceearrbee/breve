//! Limits of the platform or package Breve runs from (WSL, Flatpak, `AppImage`), shown in a
//! startup notice. Each limit has a stable ID. A new or reworded limit gets a new ID.

use gettextrs::gettext;

use super::keyring_setup::Package;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one flag for each fact of the host"
)]
pub(crate) struct Host {
    pub wsl: bool,
    pub package: Package,
    /// Both `bwrap` and `xdg-dbus-proxy` are on the machine's `PATH`.
    pub web_sandbox: bool,
    pub dictionary: bool,
    /// The probe found a keyring Breve can use, or hasn't answered yet.
    pub keyring_ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Wsl,
    Package,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Limit {
    pub id: &'static str,
    pub text: String,
}

/// WSL wins over a package. It has more limits.
pub(crate) fn place(host: Host) -> Option<Place> {
    if host.wsl {
        Some(Place::Wsl)
    } else if host.package != Package::Source {
        Some(Place::Package)
    } else {
        None
    }
}

/// Returns limits in notice order. A build from source on a Linux desktop has none.
pub(crate) fn limits(host: Host) -> Vec<Limit> {
    let mut out = Vec::new();
    let mut add = |id, text: String| out.push(Limit { id, text });
    if host.wsl {
        add(
            "wsl-untested",
            gettext(
                "WSL support is experimental and hasn't been tested on a real Windows machine yet.",
            ),
        );
        if !host.keyring_ready {
            add(
                "wsl-keyring-missing",
                gettext("No keyring was found to store your session. Select Keyring Steps for setup instructions."),
            );
        }
        add(
            "wsl-links",
            gettext("Only web and email links open in Windows."),
        );
        add(
            "wsl-notifications",
            gettext("Notifications use Windows notifications without action buttons. Message previews are hidden until enabled in Settings."),
        );
        add(
            "wsl-background",
            gettext("Background running isn't supported here. Closing the window exits the app."),
        );
    }
    if host.package == Package::Flatpak {
        add(
            "flatpak-do-not-disturb",
            gettext(
                "Do Not Disturb status isn't readable in Flatpak, so notification sounds still play when it's on.",
            ),
        );
    }
    if host.package == Package::AppImage && !host.web_sandbox {
        add(
            "appimage-web-sandbox",
            gettext("This computer is missing bubblewrap or xdg-dbus-proxy. YouTube and Vimeo videos open in your browser."),
        );
    }
    if host.package == Package::AppImage && !host.dictionary {
        add(
            "appimage-dictionary",
            gettext("No Hunspell dictionary was found. Spell check is unavailable."),
        );
    }
    out
}

/// A limit that went away, such as a keyring that is now found, does not bring the notice
/// back.
pub(crate) fn has_unseen(limits: &[Limit], seen: &str) -> bool {
    let seen: Vec<&str> = seen.split(',').collect();
    limits.iter().any(|limit| !seen.contains(&limit.id))
}

pub(crate) fn record_after(limits: &[Limit], seen: &str) -> String {
    let mut ids: Vec<&str> = seen.split(',').filter(|id| !id.is_empty()).collect();
    for limit in limits {
        if !ids.contains(&limit.id) {
            ids.push(limit.id);
        }
    }
    ids.join(",")
}

pub(crate) fn offers_keyring_setup(limits: &[Limit]) -> bool {
    limits.iter().any(|limit| limit.id == "wsl-keyring-missing")
}

pub(crate) fn heading(place: Place) -> String {
    match place {
        Place::Wsl => gettext("What Breve Can't Do on WSL"),
        Place::Package => gettext("What Breve Can't Do Here"),
    }
}

pub(crate) fn help_target(place: Place) -> &'static str {
    match place {
        Place::Wsl => "troubleshooting#wsl",
        Place::Package => "troubleshooting#packages",
    }
}

pub(crate) fn body(limits: &[Limit]) -> String {
    let lines: Vec<String> = limits
        .iter()
        .map(|limit| format!("• {}", limit.text))
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(host: Host) -> Vec<&'static str> {
        limits(host).into_iter().map(|limit| limit.id).collect()
    }

    const FULL: Host = Host {
        wsl: false,
        package: Package::Source,
        web_sandbox: true,
        dictionary: true,
        keyring_ready: true,
    };

    #[test]
    fn source_linux_build_no_notice() {
        assert!(limits(FULL).is_empty());
        assert_eq!(place(FULL), None);
        assert!(!has_unseen(&limits(FULL), ""));
    }

    #[test]
    fn wsl_names_keyring_links_notifications() {
        let host = Host {
            wsl: true,
            package: Package::AppImage,
            keyring_ready: false,
            ..FULL
        };
        let found = ids(host);
        for id in [
            "wsl-untested",
            "wsl-keyring-missing",
            "wsl-links",
            "wsl-notifications",
            "wsl-background",
        ] {
            assert!(found.contains(&id), "{id}");
        }
        assert_eq!(place(host), Some(Place::Wsl));
        assert!(offers_keyring_setup(&limits(host)));
    }

    #[test]
    fn found_keyring_no_keyring_line() {
        let host = Host {
            wsl: true,
            package: Package::AppImage,
            ..FULL
        };
        assert!(!ids(host).contains(&"wsl-keyring-missing"));
        assert!(!offers_keyring_setup(&limits(host)));
    }

    // Flatpak no longer points to the `AppImage`. It works with the Secret portal.
    #[test]
    fn flatpak_in_wsl_names_keyring() {
        let found = ids(Host {
            wsl: true,
            package: Package::Flatpak,
            keyring_ready: false,
            ..FULL
        });
        assert!(found.contains(&"wsl-keyring-missing"));
        assert!(!found.contains(&"wsl-flatpak"));
        assert!(found.contains(&"flatpak-do-not-disturb"));
    }

    #[test]
    fn flatpak_names_do_not_disturb() {
        let host = Host {
            package: Package::Flatpak,
            ..FULL
        };
        assert_eq!(ids(host), ["flatpak-do-not-disturb"]);
        assert_eq!(place(host), Some(Place::Package));
    }

    #[test]
    fn complete_appimage_no_notice() {
        assert!(limits(Host {
            package: Package::AppImage,
            ..FULL
        })
        .is_empty());
    }

    #[test]
    fn appimage_names_each_missing_part() {
        let host = Host {
            package: Package::AppImage,
            web_sandbox: false,
            dictionary: false,
            ..FULL
        };
        assert_eq!(ids(host), ["appimage-web-sandbox", "appimage-dictionary"]);
        let only_sandbox = Host {
            package: Package::AppImage,
            web_sandbox: false,
            ..FULL
        };
        assert_eq!(ids(only_sandbox), ["appimage-web-sandbox"]);
    }

    #[test]
    fn notice_repeats_only_on_change() {
        let first = limits(Host {
            package: Package::Flatpak,
            ..FULL
        });
        assert!(has_unseen(&first, ""));
        let seen = record_after(&first, "");
        assert!(!has_unseen(&first, &seen));
        let more = limits(Host {
            package: Package::Flatpak,
            wsl: true,
            ..FULL
        });
        assert!(has_unseen(&more, &seen));
    }

    // A limit that goes away stays in the record. A keyring that goes missing again shows
    // nothing new. The sign-in still offers the steps in that case.
    #[test]
    fn vanished_limit_shows_nothing() {
        let missing = limits(Host {
            wsl: true,
            keyring_ready: false,
            ..FULL
        });
        let seen = record_after(&missing, "");
        let found = limits(Host { wsl: true, ..FULL });
        assert!(!has_unseen(&found, &seen));
        assert_eq!(record_after(&found, &seen), seen, "record keeps seen IDs");
        assert!(!has_unseen(&missing, &record_after(&found, &seen)));
    }

    #[test]
    fn renamed_keyring_line_shows_again() {
        let missing = limits(Host {
            wsl: true,
            keyring_ready: false,
            ..FULL
        });
        let old = "wsl-untested,wsl-keyring,wsl-links,wsl-notifications,wsl-background";
        assert!(has_unseen(&missing, old));
        assert!(!has_unseen(&limits(Host { wsl: true, ..FULL }), old));
    }

    #[test]
    fn old_record_reads_as_ids() {
        let found = limits(Host {
            package: Package::Flatpak,
            ..FULL
        });
        assert!(!has_unseen(&found, "flatpak-do-not-disturb"));
        assert!(has_unseen(&found, ""));
        assert!(has_unseen(&found, "flatpak-do-not-disturb-old"));
    }

    #[test]
    fn body_has_line_per_limit() {
        let found = limits(Host { wsl: true, ..FULL });
        let text = body(&found);
        assert_eq!(text.lines().count(), found.len());
        assert!(text.lines().all(|line| line.starts_with("• ")));
    }

    #[test]
    fn every_id_is_unique() {
        for package in [Package::Flatpak, Package::AppImage] {
            let all = ids(Host {
                wsl: true,
                package,
                web_sandbox: false,
                dictionary: false,
                keyring_ready: false,
            });
            let mut sorted = all.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), all.len(), "{package:?}");
        }
    }
}
