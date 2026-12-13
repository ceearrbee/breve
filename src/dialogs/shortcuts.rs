//! Keyboard shortcuts overlay (Ctrl+?) for the `app.shortcuts` action. GTK 4.18 deprecates
//! `GtkShortcuts*`, so it is an [`adw::ShortcutsDialog`] built from the catalog below.

use adw::prelude::*;

use crate::support::i18n::N_;

struct Shortcut {
    title: &'static str,
    accels: &'static [&'static str],
    /// Shows the accelerators as a span ("Alt+1 … Alt+9") rather than alternatives.
    span: bool,
}

const fn key(title: &'static str, accels: &'static [&'static str]) -> Shortcut {
    Shortcut {
        title,
        accels,
        span: false,
    }
}

const fn span(title: &'static str, accels: &'static [&'static str]) -> Shortcut {
    Shortcut {
        title,
        accels,
        span: true,
    }
}

// Accelerators registered in [`crate::application`] must appear here, and vice versa. Each title
// is marked with [`N_`] and translated where the dialog shows it.
const CATALOG: [(&str, &[Shortcut]); 8] = [
    (
        N_("General"),
        &[
            key(N_("Quick switch conversation"), &["<Control>k"]),
            key(N_("Search the buddy list"), &["<Control>l"]),
            // Matches the "Open Next Unread" button: mentions first, then the newest.
            key(
                N_("Open next unread, mentions first"),
                &["<Control><Shift>j"],
            ),
            key(N_("Settings"), &["<Control>comma"]),
            key(
                N_("Keyboard shortcuts"),
                &["<Control>question", "<Control>F1"],
            ),
            key(N_("Help"), &["F1"]),
            key(N_("Slash commands"), &["<Control>slash"]),
            key(N_("Open the main menu"), &["F10"]),
            key(N_("Show the buddy list"), &["<Shift>F9"]),
            key(N_("Collapse the buddy list"), &["<Control><Shift>b"]),
            key(N_("Go to the next part of the window"), &["F6"]),
            key(N_("Go to the previous part of the window"), &["<Shift>F6"]),
            key(N_("Quit"), &["<Control>q"]),
        ],
    ),
    (
        N_("Conversations"),
        &[
            key(N_("New direct message"), &["<Control>n"]),
            key(N_("New room"), &["<Control><Shift>n"]),
            key(N_("New space"), &["<Control><Shift>s"]),
            key(N_("Join a room"), &["<Control>j"]),
            key(N_("All threads"), &["<Control>t"]),
            key(
                N_("Search the messages of all rooms"),
                &["<Control><Shift>f"],
            ),
            key(N_("Mentions of you"), &["<Alt>m"]),
            key(N_("Next conversation"), &["<Alt>Down"]),
            key(N_("Previous conversation"), &["<Alt>Up"]),
            key(
                N_("Next unread conversation in the list"),
                &["<Alt><Shift>Down"],
            ),
            key(
                N_("Previous unread conversation in the list"),
                &["<Alt><Shift>Up"],
            ),
            key(N_("Next space"), &["<Alt><Shift>Page_Down"]),
            key(N_("Previous space"), &["<Alt><Shift>Page_Up"]),
            key(N_("Selected conversation menu"), &["<Shift>F10"]),
            key(
                N_("Selected conversation or space settings"),
                &["<Alt>Return"],
            ),
            key(
                N_("Move the selected space up or down"),
                &["<Alt>Up", "<Alt>Down"],
            ),
            key(N_("Search this conversation"), &["<Control>f"]),
            key(N_("Next search result"), &["<Control>g"]),
            key(N_("Previous search result"), &["<Control><Shift>g"]),
            key(N_("Show or hide the side panel"), &["F9"]),
        ],
    ),
    (
        N_("Messages"),
        &[
            key(
                N_("Go from the composer to the newest message"),
                &["<Control>Up"],
            ),
            key(N_("Go to the next or previous message"), &["Down", "Up"]),
            key(N_("Message menu"), &["Menu", "<Shift>F10"]),
            key(N_("Reply"), &["<Control>r", "r"]),
            key(N_("Edit"), &["e"]),
            key(N_("React"), &["<Control>e", "plus"]),
            key(N_("Copy the text"), &["<Control>c"]),
            key(N_("Save the file"), &["<Control>s"]),
            key(N_("Delete"), &["Delete"]),
        ],
    ),
    (
        N_("Composer"),
        &[
            key(N_("Go to the message box"), &["<Control><Shift>m"]),
            key(N_("Complete command or mention"), &["Tab"]),
            key(N_("Edit your last message"), &["Up"]),
            key(N_("Stop a reply or an edit"), &["Escape"]),
            key(N_("Bold"), &["<Control>b"]),
            key(N_("Italic"), &["<Control>i"]),
            key(N_("Underline"), &["<Control>u"]),
            key(N_("Code"), &["<Control>e"]),
            key(N_("Strikethrough"), &["<Control><Shift>x"]),
            key(N_("Quote"), &["<Control><Shift>period"]),
        ],
    ),
    (
        N_("Tabs"),
        &[
            key(
                N_("Next tab or conversation"),
                &["<Control>Page_Down", "<Control>Tab"],
            ),
            key(
                N_("Previous tab or conversation"),
                &["<Control>Page_Up", "<Control><Shift>Tab"],
            ),
            span(N_("Switch to tab"), &["<Alt>1", "<Alt>9"]),
            // Home isn't a tab and the tab shortcuts don't apply to it.
            key(N_("Show Home (Home layout only)"), &["<Alt>Home"]),
            key(N_("Close the tab or window"), &["<Control>w"]),
            key(N_("Reopen the closed tab"), &["<Control><Shift>t"]),
        ],
    ),
    (
        N_("Panes"),
        &[
            key(
                N_("Move the tab to a new pane at the right"),
                &["<Control><Alt>r"],
            ),
            key(N_("Move the tab to a new pane below"), &["<Control><Alt>d"]),
            key(N_("Close the pane"), &["<Control><Alt>w"]),
            key(N_("Go to the next pane"), &["<Control><Alt>Page_Down"]),
            key(N_("Go to the previous pane"), &["<Control><Alt>Page_Up"]),
        ],
    ),
    (
        N_("Reading"),
        &[
            // Both use the same keys, and focus decides whether the conversation or the app zooms.
            key(
                N_("Zoom this conversation"),
                &["<Control>plus", "<Control>minus"],
            ),
            key(
                N_("Zoom Breve, outside a conversation"),
                &["<Control>plus", "<Control>minus"],
            ),
            key(N_("Reset zoom"), &["<Control>0"]),
        ],
    ),
    (
        N_("Picture viewer"),
        &[
            key(N_("Zoom in"), &["<Control>plus", "plus"]),
            key(N_("Zoom out"), &["<Control>minus", "minus"]),
            key(N_("Actual size"), &["<Control>0", "1"]),
            key(N_("Fit to the window"), &["0"]),
            key(N_("Copy the picture"), &["<Control>c"]),
            key(N_("Save the picture"), &["<Control>s"]),
            key(N_("Close the viewer"), &["Escape"]),
            key(N_("Older picture or video in the room"), &["Left"]),
            key(N_("Newer picture or video in the room"), &["Right"]),
            key(N_("Show or hide the details pane"), &["i"]),
        ],
    ),
];

// In the format of `AdwShortcutLabel`: alternatives separated by a space, a range as `<Alt>1...9`.
fn accelerator(shortcut: &Shortcut) -> String {
    match (shortcut.span, shortcut.accels) {
        (true, [first, .., last]) => {
            let last_key = last.rsplit('>').next().unwrap_or(last);
            format!("{first}...{last_key}")
        }
        _ => shortcut.accels.join(" "),
    }
}

fn action_of(shortcut: &Shortcut) -> Option<&'static str> {
    crate::application::accels::editable()
        .find(|(_, defaults)| *defaults == shortcut.accels)
        .map(|(action, _)| *action)
}

pub(crate) fn title_of(action: &str) -> Option<String> {
    CATALOG
        .iter()
        .flat_map(|(_, shortcuts)| shortcuts.iter())
        .find(|shortcut| action_of(shortcut) == Some(action))
        .map(|shortcut| gettextrs::gettext(shortcut.title))
}

// The keys the user chose for the row's action, or its defaults. `None` if the key is off.
fn shown_accelerator(shortcut: &Shortcut) -> Option<String> {
    let Some(action) = action_of(shortcut) else {
        return Some(accelerator(shortcut));
    };
    let keys = crate::application::accels::current_keys(action);
    (!keys.is_empty()).then(|| keys.join(" "))
}

fn build() -> adw::ShortcutsDialog {
    let dialog = adw::ShortcutsDialog::new();
    for (title, shortcuts) in &CATALOG {
        let section = adw::ShortcutsSection::new(Some(&gettextrs::gettext(*title)));
        for shortcut in *shortcuts {
            let Some(keys) = shown_accelerator(shortcut) else {
                continue;
            };
            section.add(adw::ShortcutsItem::new(
                &gettextrs::gettext(shortcut.title),
                &keys,
            ));
        }
        dialog.add(section);
    }
    crate::support::dialog::close_on_ctrl_w(&dialog);
    dialog
}

/// The overlay, for rendering a screenshot.
#[cfg(test)]
pub(crate) fn dialog() -> adw::ShortcutsDialog {
    build()
}

pub(crate) fn present(parent: &impl IsA<gtk::Widget>) {
    build().present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_closes_on_ctrl_w() {
        skip_without_gtk!();
        assert!(crate::support::dialog::closes_on_ctrl_w(&build()));
    }

    #[gtk::test]
    fn every_accelerator_parses_to_cap() {
        for (group, shortcuts) in &CATALOG {
            for shortcut in *shortcuts {
                for accel in shortcut.accels {
                    assert!(
                        gtk::accelerator_parse(*accel).is_some(),
                        "{group}/{}: unparsable accelerator {accel:?}",
                        shortcut.title
                    );
                }
                assert!(!shortcut.accels.is_empty(), "{group}: no keys");
            }
        }
    }

    #[gtk::test]
    fn accelerator_formats_alternatives_and_ranges() {
        assert_eq!(
            accelerator(&key("Zoom in", &["<Control>plus", "<Control>equal"])),
            "<Control>plus <Control>equal"
        );
        assert_eq!(
            accelerator(&span("Switch to tab", &["<Alt>1", "<Alt>9"])),
            "<Alt>1...9"
        );
        assert_eq!(accelerator(&key("Quit", &["<Control>q"])), "<Control>q");
    }

    // Groups whose keys work in the whole window. The other groups work where one
    // part has the focus (a message, the composer, the viewer) and may share keys.
    const WINDOW_WIDE: [&str; 4] = ["General", "Conversations", "Tabs", "Panes"];

    // Rows whose key works only while their own part has focus: Shift+F10 opens the menu of the
    // focused row, and Alt+Up moves a focused space tile.
    const FOCUS_ROWS: [&str; 2] = [
        "Move the selected space up or down",
        "Selected conversation menu",
    ];

    #[test]
    fn window_keys_do_one_thing() {
        let rows = || {
            CATALOG.iter().flat_map(|(group, shortcuts)| {
                shortcuts.iter().map(move |shortcut| {
                    let window =
                        WINDOW_WIDE.contains(group) && !FOCUS_ROWS.contains(&shortcut.title);
                    (window, shortcut)
                })
            })
        };
        let mut window_keys: Vec<(&str, &str)> = Vec::new();
        let mut clashes = Vec::new();
        for (_, shortcut) in rows().filter(|(window, _)| *window) {
            for accel in shortcut.accels {
                match window_keys.iter().find(|(key, _)| key == accel) {
                    Some((_, first)) => {
                        clashes.push(format!("{accel}: {first} / {}", shortcut.title));
                    }
                    None => window_keys.push((accel, shortcut.title)),
                }
            }
        }
        let local =
            rows().filter(|(window, shortcut)| !*window && !FOCUS_ROWS.contains(&shortcut.title));
        for (_, shortcut) in local {
            for accel in shortcut.accels {
                if let Some((_, first)) = window_keys.iter().find(|(key, _)| key == accel) {
                    clashes.push(format!("{accel}: {first} / {}", shortcut.title));
                }
            }
        }
        assert!(clashes.is_empty(), "{clashes:#?}");
    }

    #[test]
    fn each_editor_action_has_name() {
        for (action, _) in crate::application::accels::editable() {
            assert!(title_of(action).is_some(), "{action} has no name");
        }
    }

    #[test]
    fn overlay_lists_every_application_key() {
        let listed: Vec<&str> = CATALOG
            .iter()
            .flat_map(|(_, shortcuts)| shortcuts.iter())
            .flat_map(|shortcut| shortcut.accels.iter().copied())
            .collect();
        for (action, accels) in crate::application::accels::ACCELS {
            for accel in accels {
                assert!(listed.contains(accel), "{action}: {accel} unlisted");
            }
        }
        for (action, accels) in crate::application::accels::ROOM_KEYS {
            for accel in accels {
                assert!(listed.contains(accel), "{action}: {accel} unlisted");
            }
        }
    }

    #[test]
    fn overlay_lists_keys_of_menus() {
        let listed: Vec<&str> = CATALOG
            .iter()
            .flat_map(|(_, shortcuts)| shortcuts.iter())
            .flat_map(|shortcut| shortcut.accels.iter().copied())
            .collect();
        for accel in [
            "<Control>r",
            "<Control>e",
            "<Control>c",
            "<Control>s",
            "Delete",
            "<Alt>Up",
            "<Alt>Down",
            "<Alt>Return",
            "<Control>w",
            "<Control>plus",
            "<Control>minus",
            "<Control>0",
        ] {
            assert!(listed.contains(&accel), "{accel} has no row");
        }
    }

    // Ctrl+plus zooms the conversation when one has focus, and the app otherwise.
    #[test]
    fn overlay_names_both_zooms() {
        let titles: Vec<&str> = CATALOG
            .iter()
            .flat_map(|(_, shortcuts)| shortcuts.iter())
            .map(|shortcut| shortcut.title)
            .collect();
        assert!(titles.contains(&"Zoom this conversation"));
        assert!(titles.contains(&"Zoom Breve, outside a conversation"));
    }

    // The viewer binds these keys (`image_viewer::install_keys`, `viewer_browse`).
    #[test]
    fn overlay_lists_keys_of_viewer() {
        let (_, viewer) = CATALOG
            .iter()
            .find(|(group, _)| *group == "Picture viewer")
            .expect("a Picture viewer group");
        let listed: Vec<&str> = viewer
            .iter()
            .flat_map(|shortcut| shortcut.accels.iter().copied())
            .collect();
        for accel in [
            "Escape",
            "plus",
            "minus",
            "<Control>0",
            "0",
            "1",
            "<Control>c",
            "<Control>s",
            "Left",
            "Right",
            "i",
        ] {
            assert!(listed.contains(&accel), "{accel} has no row");
        }
    }

    // Alt+Home does nothing outside the Home layout (`win.show-home`).
    #[test]
    fn show_home_names_its_layout() {
        let title = CATALOG
            .iter()
            .flat_map(|(_, shortcuts)| shortcuts.iter())
            .find(|shortcut| shortcut.accels == ["<Alt>Home"])
            .map(|shortcut| shortcut.title)
            .expect("a row for Alt+Home");
        assert!(title.contains("Home layout"), "{title}");
    }

    #[gtk::test]
    fn overlay_lists_every_catalog_group() {
        let dialog = build();
        let rows: usize = CATALOG.iter().map(|(_, shortcuts)| shortcuts.len()).sum();
        assert_eq!(rows, 76);
        assert!(dialog.upcast_ref::<adw::Dialog>().child().is_some());
    }
}
