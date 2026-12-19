//! The update item atop each main menu's Settings section (check in `application/updates.rs`), and
//! the dot on the button while it holds something unseen: the menu on a first run, or an update.

use gtk::gio;
use gtk::prelude::*;

const UPDATE_ACTION: &str = "app.download-update";
const MARK: &str = "menu-news";

// The section that holds Settings. The update item is inserted at its top.
fn settings_section(menu: &gio::MenuModel) -> Option<gio::Menu> {
    (0..menu.n_items()).find_map(|index| {
        let section = menu
            .item_link(index, gio::MENU_LINK_SECTION)
            .and_downcast::<gio::Menu>()?;
        let has_settings = (0..section.n_items()).any(|position| {
            section
                .item_attribute_value(position, gio::MENU_ATTRIBUTE_ACTION, None)
                .and_then(|value| value.get::<String>())
                .as_deref()
                == Some("app.preferences")
        });
        has_settings.then_some(section)
    })
}

fn update_position(section: &gio::Menu) -> Option<i32> {
    (0..section.n_items()).find(|position| {
        section
            .item_attribute_value(*position, gio::MENU_ATTRIBUTE_ACTION, None)
            .and_then(|value| value.get::<String>())
            .as_deref()
            == Some(UPDATE_ACTION)
    })
}

// Sets `label` on the update item, or removes the item for `None`.
fn place_update_item(menu: &gio::MenuModel, label: Option<&str>) {
    let Some(section) = settings_section(menu) else {
        return;
    };
    if let Some(position) = update_position(&section) {
        let current = section
            .item_attribute_value(position, gio::MENU_ATTRIBUTE_LABEL, None)
            .and_then(|value| value.get::<String>());
        // The same label stays put, so an open menu doesn't redraw.
        if current.as_deref() == label {
            return;
        }
        section.remove(position);
    }
    if let Some(label) = label {
        section.insert_item(0, &gio::MenuItem::new(Some(label), Some(UPDATE_ACTION)));
    }
}

// What the menu holds that may be unseen, as stored in `MAIN_MENU_SEEN`.
fn news(version: Option<&str>) -> String {
    version.map_or_else(|| "menu".to_owned(), |version| format!("update {version}"))
}

// The menu itself counts as seen once anything was seen.
fn mark_due(seen: &str, version: Option<&str>) -> bool {
    match version {
        Some(_) => seen != news(version),
        None => seen.is_empty(),
    }
}

// Opening the menu once its update is gone keeps the record of that update.
fn seen_after_open(seen: &str, version: Option<&str>) -> String {
    match version {
        Some(_) => news(version),
        None => seen_after_tour(seen),
    }
}

// The tour step names the menu, not the update in it, so the update stays unseen.
fn seen_after_tour(seen: &str) -> String {
    if seen.is_empty() {
        news(None)
    } else {
        seen.to_owned()
    }
}

fn shown_version() -> Option<String> {
    crate::application::latest_release().map(|release| release.version)
}

// Gives a main menu button of any window the update item and the dot, and keeps them current.
pub(crate) fn follow_updates(button: &gtk::MenuButton) {
    show_update_on(button, shown_version().as_deref());
    // On close too: an update that arrives while the menu is open shows in it.
    button.connect_active_notify(|button| {
        main_menu_seen();
        show_update_on(button, shown_version().as_deref());
    });
    let weak = button.downgrade();
    crate::application::listen(button, crate::application::Signal::Update, move || {
        if let Some(button) = weak.upgrade() {
            show_update_on(&button, shown_version().as_deref());
        }
    });
}

// `None` removes the item and the mark.
pub(crate) fn show_update_on(button: &gtk::MenuButton, version: Option<&str>) {
    if let Some(menu) = button.menu_model() {
        let label = version.map(crate::shell::updates::menu_label);
        place_update_item(&menu, label.as_deref());
    }
    if version.is_some() {
        let url = crate::shell::updates::download_url();
        button.update_property(&[gtk::accessible::Property::Description(&url)]);
    } else {
        button.reset_property(gtk::AccessibleProperty::Description);
    }
    if mark_due(&crate::settings::MAIN_MENU_SEEN.get(), version) {
        button.add_css_class(MARK);
    } else {
        button.remove_css_class(MARK);
    }
}

// A main menu was opened, or the update downloaded: what the menu holds counts as seen.
pub(crate) fn main_menu_seen() {
    let seen = crate::settings::MAIN_MENU_SEEN.get();
    crate::settings::MAIN_MENU_SEEN.set(&seen_after_open(&seen, shown_version().as_deref()));
    crate::application::emit(crate::application::Signal::Update);
}

// The tour showed the main menu.
pub(crate) fn main_menu_toured() {
    let seen = crate::settings::MAIN_MENU_SEEN.get();
    crate::settings::MAIN_MENU_SEEN.set(&seen_after_tour(&seen));
    crate::application::emit(crate::application::Signal::Update);
}

impl super::MatrixClientWindow {
    #[cfg(test)]
    fn update_item_label(&self) -> Option<String> {
        let menu = self.main_menu_button().menu_model()?;
        let section = settings_section(&menu)?;
        let position = update_position(&section)?;
        section
            .item_attribute_value(position, gio::MENU_ATTRIBUTE_LABEL, None)?
            .get::<String>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::MatrixClientWindow;

    #[test]
    fn first_run_marks_menu() {
        assert!(mark_due("", None));
        assert!(!mark_due("menu", None));
        assert!(!mark_due("update 9.9.8", None));
    }

    #[test]
    fn new_version_marks_again() {
        assert!(mark_due("", Some("9.9.9")));
        assert!(mark_due("menu", Some("9.9.9")));
        assert!(mark_due("update 9.9.8", Some("9.9.9")));
        assert!(!mark_due("update 9.9.9", Some("9.9.9")));
    }

    #[test]
    fn later_open_keeps_update_seen() {
        assert_eq!(seen_after_open("update 9.9.9", None), "update 9.9.9");
        assert_eq!(seen_after_open("menu", None), "menu");
        assert_eq!(seen_after_open("", None), "menu");
        assert_eq!(seen_after_open("menu", Some("9.9.9")), "update 9.9.9");
    }

    #[test]
    fn tour_leaves_update_unseen() {
        assert_eq!(seen_after_tour(""), "menu");
        assert_eq!(seen_after_tour("update 9.9.8"), "update 9.9.8");
        assert!(mark_due(&seen_after_tour(""), Some("9.9.9")));
        assert!(mark_due(&seen_after_tour("menu"), Some("9.9.9")));
    }

    #[test]
    fn opening_menu_clears_mark() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        crate::settings::MAIN_MENU_SEEN.set("");
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        assert!(window.main_menu_button().has_css_class(MARK));
        window.main_menu_button().set_active(true);
        assert_eq!(crate::settings::MAIN_MENU_SEEN.get(), "menu");
        assert!(!window.main_menu_button().has_css_class(MARK));
        window.destroy();
    }

    #[test]
    fn newer_version_adds_item_mark() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        crate::settings::MAIN_MENU_SEEN.set("menu");
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        let button = window.main_menu_button();
        assert_eq!(window.update_item_label(), None);
        assert!(!button.has_css_class(MARK));

        show_update_on(&window.main_menu_button(), Some("9.9.9"));
        show_update_on(&window.main_menu_button(), Some("9.9.9"));
        let label = window.update_item_label().expect("the item");
        assert!(label.contains("9.9.9"), "{label}");
        assert!(button.has_css_class(MARK));
        let menu = button.menu_model().expect("a menu");
        let section = settings_section(&menu).expect("the Settings section");
        assert_eq!(update_position(&section), Some(0), "first in its section");
        let items = (0..section.n_items())
            .filter(|position| {
                section
                    .item_attribute_value(*position, gio::MENU_ATTRIBUTE_ACTION, None)
                    .and_then(|value| value.get::<String>())
                    .as_deref()
                    == Some(UPDATE_ACTION)
            })
            .count();
        assert_eq!(items, 1, "one item only");

        show_update_on(&window.main_menu_button(), None);
        assert_eq!(window.update_item_label(), None);
        assert!(!button.has_css_class(MARK));
        window.destroy();
    }
}
