//! The Requests item of the main menu. It shows the count of requests waiting for an answer.

use gtk::gio;
use gtk::prelude::*;

const REQUESTS_ACTION: &str = "app.requests";

// Sets `label` on the Requests item of `menu`. A menu item can't change its label in place, so
// the item is replaced at the same position. An item that already has the label stays. Returns
// whether the item was found.
fn relabel_requests(menu: &gio::MenuModel, label: &str) -> bool {
    for index in 0..menu.n_items() {
        let Some(section) = menu
            .item_link(index, gio::MENU_LINK_SECTION)
            .and_downcast::<gio::Menu>()
        else {
            continue;
        };
        for position in 0..section.n_items() {
            let action = section
                .item_attribute_value(position, gio::MENU_ATTRIBUTE_ACTION, None)
                .and_then(|value| value.get::<String>());
            if action.as_deref() == Some(REQUESTS_ACTION) {
                let current = section
                    .item_attribute_value(position, gio::MENU_ATTRIBUTE_LABEL, None)
                    .and_then(|value| value.get::<String>());
                if current.as_deref() == Some(label) {
                    return true;
                }
                section.remove(position);
                let item = gio::MenuItem::new(Some(label), Some(REQUESTS_ACTION));
                section.insert_item(position, &item);
                return true;
            }
        }
    }
    false
}

impl super::MatrixClientWindow {
    pub(crate) fn show_requests_in_menu(&self, waiting: u32) {
        let Some(menu) = self.main_menu_button().menu_model() else {
            return;
        };
        relabel_requests(&menu, &crate::domain::requests_waiting::menu_label(waiting));
    }

    #[cfg(test)]
    pub(crate) fn requests_menu_label(&self) -> Option<String> {
        let menu = self.main_menu_button().menu_model()?;
        (0..menu.n_items()).find_map(|index| {
            let section = menu.item_link(index, gio::MENU_LINK_SECTION)?;
            (0..section.n_items()).find_map(|position| {
                let action = section.item_attribute_value(position, "action", None)?;
                if action.get::<String>().as_deref() != Some(REQUESTS_ACTION) {
                    return None;
                }
                section
                    .item_attribute_value(position, "label", None)?
                    .get::<String>()
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::MatrixClientWindow;

    #[test]
    fn requests_item_labels_pending_count() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        assert_eq!(window.requests_menu_label().as_deref(), Some("_Requests"));

        window.show_requests_in_menu(3);
        assert_eq!(
            window.requests_menu_label().as_deref(),
            Some("_Requests (3)")
        );
        window.show_requests_in_menu(120);
        assert_eq!(
            window.requests_menu_label().as_deref(),
            Some("_Requests (99+)")
        );
        window.show_requests_in_menu(0);
        assert_eq!(window.requests_menu_label().as_deref(), Some("_Requests"));

        let menu = window.main_menu_button().menu_model().expect("a menu");
        let section = menu
            .item_link(0, gio::MENU_LINK_SECTION)
            .expect("the first section");
        assert_eq!(section.n_items(), 5, "item replaced, not added");
        let action = section
            .item_attribute_value(2, gio::MENU_ATTRIBUTE_ACTION, None)
            .and_then(|value| value.get::<String>());
        assert_eq!(action.as_deref(), Some(REQUESTS_ACTION), "the same place");
        window.destroy();
    }

    #[test]
    fn same_label_leaves_menu_alone() {
        let menu = gio::Menu::new();
        let section = gio::Menu::new();
        section.append(Some("Settings"), Some("app.preferences"));
        section.append(Some("_Requests"), Some(REQUESTS_ACTION));
        menu.append_section(None, &section);
        let changes = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = changes.clone();
        section.connect_items_changed(move |_, _, _, _| counter.set(counter.get() + 1));

        assert!(relabel_requests(menu.upcast_ref(), "_Requests"));
        assert_eq!(changes.get(), 0, "the same label");

        assert!(relabel_requests(menu.upcast_ref(), "_Requests (2)"));
        let after_change = changes.get();
        assert!(after_change > 0, "label replaces item");

        assert!(relabel_requests(menu.upcast_ref(), "_Requests (2)"));
        assert_eq!(changes.get(), after_change, "the same label again");
        assert_eq!(section.n_items(), 2);
    }

    #[test]
    fn menu_without_requests_item_unchanged() {
        let menu = gio::Menu::new();
        let section = gio::Menu::new();
        section.append(Some("Settings"), Some("app.preferences"));
        menu.append_section(None, &section);
        assert!(!relabel_requests(menu.upcast_ref(), "_Requests (1)"));
        assert_eq!(section.n_items(), 1);
    }
}
