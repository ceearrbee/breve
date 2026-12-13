//! Shown when a newer build of this package is published, as an item at the top of the main menu's
//! second section and a mark on the menu button. The check is in `application/updates.rs`.

use gtk::gio;
use gtk::prelude::*;

const UPDATE_ACTION: &str = "app.download-update";
const MARK: &str = "update-waiting";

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
        section.remove(position);
    }
    if let Some(label) = label {
        section.insert_item(0, &gio::MenuItem::new(Some(label), Some(UPDATE_ACTION)));
    }
}

impl super::MatrixClientWindow {
    /// Shows a release a check already found, and follows each later check.
    pub(super) fn setup_update_menu(&self) {
        if let Some(release) = crate::application::latest_release() {
            self.show_update_in_menu(Some(&release.version));
        }
        crate::application::update_listener_for(
            self,
            weak!(self as window, move |version| window
                .show_update_in_menu(Some(&version))),
        );
    }

    /// `None` removes the item and the mark.
    pub(crate) fn show_update_in_menu(&self, version: Option<&str>) {
        let button = self.main_menu_button();
        if let Some(menu) = button.menu_model() {
            let label = version.map(crate::shell::updates::menu_label);
            place_update_item(&menu, label.as_deref());
        }
        if version.is_some() {
            button.add_css_class(MARK);
            let url = crate::shell::updates::download_url();
            button.update_property(&[gtk::accessible::Property::Description(&url)]);
        } else {
            button.remove_css_class(MARK);
            button.reset_property(gtk::AccessibleProperty::Description);
        }
    }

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
    fn newer_version_adds_item_mark() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        let button = window.main_menu_button();
        assert_eq!(window.update_item_label(), None);
        assert!(!button.has_css_class(MARK));

        window.show_update_in_menu(Some("9.9.9"));
        window.show_update_in_menu(Some("9.9.9"));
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

        window.show_update_in_menu(None);
        assert_eq!(window.update_item_label(), None);
        assert!(!button.has_css_class(MARK));
        window.destroy();
    }
}
