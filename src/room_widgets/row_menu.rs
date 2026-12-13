//! Menu of a widget row, where Change and Remove need the state power.
//! Opened by right-click, long press, Menu and the row's menu button.

use gtk::gio;
use gtk::prelude::*;

pub(super) const GROUP: &str = "widget";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowMenu {
    /// The URL resolves and opening widgets is turned on.
    pub(super) open: bool,
    /// Open Here: the widget runs in a Breve window. Off where the build has no web view.
    pub(super) embed: bool,
    /// Change… and Remove…: the power level permits the state event.
    pub(super) manage: bool,
    /// Pin to Top and Unpin. `None` without the layout power, and `None` for a widget that isn't
    /// pinned while the top is full. Otherwise `Some` says whether the widget is pinned now.
    pub(super) pinned: Option<bool>,
}

impl RowMenu {
    pub(super) fn of(can_manage: bool, opens: bool) -> Self {
        Self {
            open: opens,
            embed: opens && cfg!(feature = "web-embed"),
            manage: can_manage,
            pinned: None,
        }
    }

    /// Unpin, or Pin to Top while the top `has_room`, for a user who `can_edit` the layout.
    pub(super) fn with_pin(self, can_edit: bool, pinned: bool, has_room: bool) -> Self {
        Self {
            pinned: (can_edit && (pinned || has_room)).then_some(pinned),
            ..self
        }
    }

    pub(super) fn enables(self, name: &str) -> bool {
        match name {
            "open" => self.open,
            "embed" | "forget" | "surface" => self.embed,
            "copy" => true,
            "change" | "remove" => self.manage,
            "pin" => self.pinned == Some(false),
            "unpin" => self.pinned == Some(true),
            _ => false,
        }
    }
}

/// Change and Remove are hidden while disabled. Remove is last, in a section of its own.
pub(super) fn model() -> gio::Menu {
    let menu = gio::Menu::new();
    let take = gio::Menu::new();
    take.append(Some(&gettextrs::gettext("_Open")), Some("widget.open"));
    take.append_item(&hidden_when_off(
        &gettextrs::gettext("Open _Here"),
        "widget.embed",
    ));
    take.append_item(&surfaces());
    take.append(Some(&gettextrs::gettext("Copy _Link")), Some("widget.copy"));
    take.append_item(&hidden_when_off(
        &gettextrs::gettext("_Forget Widget Answers"),
        "widget.forget",
    ));
    menu.append_section(None, &take);
    let place = gio::Menu::new();
    place.append_item(&hidden_when_off(
        &gettextrs::gettext("_Pin to Top"),
        "widget.pin",
    ));
    place.append_item(&hidden_when_off(
        &gettextrs::gettext("_Unpin"),
        "widget.unpin",
    ));
    menu.append_section(None, &place);
    let change = gio::Menu::new();
    change.append_item(&hidden_when_off(
        &gettextrs::gettext("_Change…"),
        "widget.change",
    ));
    change.append_item(&hidden_when_off(
        &gettextrs::gettext("_Remove…"),
        "widget.remove",
    ));
    menu.append_section(None, &change);
    menu
}

// Show In: each surface of `domain::widget_surface`, for this one open.
fn surfaces() -> gio::MenuItem {
    use crate::domain::widget_surface::Surface;
    let menu = gio::Menu::new();
    for surface in Surface::ALL {
        let label = match surface {
            Surface::Strip => gettextrs::gettext("_Top of Conversation"),
            Surface::Pane => gettextrs::gettext("_Beside Messages"),
            Surface::SideTab => gettextrs::gettext("_Side Panel"),
            Surface::Window => gettextrs::gettext("Separate _Window"),
        };
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some("widget.surface"), Some(&surface.key().to_variant()));
        menu.append_item(&item);
    }
    let item = gio::MenuItem::new_submenu(Some(&gettextrs::gettext("Show _In")), &menu);
    item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    item.set_attribute_value("action", Some(&"widget.surface".to_variant()));
    item
}

fn hidden_when_off(label: &str, action: &str) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(action));
    item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    item
}

pub(super) fn pop(row: &gtk::Widget, at: Option<(f64, f64)>) -> bool {
    crate::room_files::pop_menu(row, &model(), at)
}

pub(super) fn attach(row: &impl IsA<gtk::Widget>) {
    let row = row.as_ref();
    crate::support::platform::on_context_press(row, |row, x, y| {
        pop(row, Some((x, y)));
    });
    crate::support::keys::on_menu_key(row, |row| pop(row, None));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<(String, String)> {
        let menu = model();
        let mut found = Vec::new();
        for section in 0..menu.n_items() {
            let Some(items) = menu.item_link(section, gio::MENU_LINK_SECTION) else {
                continue;
            };
            for at in 0..items.n_items() {
                let text = |name: &str| {
                    items
                        .item_attribute_value(at, name, None)
                        .and_then(|value| value.get::<String>())
                        .unwrap_or_default()
                };
                found.push((
                    text(gio::MENU_ATTRIBUTE_ACTION),
                    text(gio::MENU_ATTRIBUTE_LABEL),
                ));
            }
        }
        found
    }

    #[test]
    fn powerless_member_opens_and_copies() {
        let menu = RowMenu::of(false, true);
        assert!(menu.enables("open"));
        assert!(menu.enables("copy"));
        assert_eq!(menu.enables("forget"), menu.enables("embed"));
        assert!(!menu.enables("change"));
        assert!(!menu.enables("remove"));
    }

    #[test]
    fn manager_can_change_and_remove() {
        let menu = RowMenu::of(true, true);
        assert!(menu.enables("change"));
        assert!(menu.enables("remove"));
    }

    // A refused URL, or opening turned off, keeps Open disabled, while Copy Link and Change still
    // work.
    #[test]
    fn unopenable_has_copy_and_change() {
        let menu = RowMenu::of(true, false);
        assert!(!menu.enables("open"));
        assert!(menu.enables("copy"));
        assert!(menu.enables("change"));
    }

    #[test]
    fn no_layout_power_hides_pins() {
        let menu = RowMenu::of(true, true).with_pin(false, true, true);
        assert!(!menu.enables("pin"));
        assert!(!menu.enables("unpin"));
        assert!(!RowMenu::of(true, true).enables("pin"), "the default");
    }

    #[test]
    fn pinned_offers_unpin_not_pin() {
        let pinned = RowMenu::of(false, true).with_pin(true, true, true);
        assert!(pinned.enables("unpin") && !pinned.enables("pin"));
        let free = RowMenu::of(false, true).with_pin(true, false, true);
        assert!(free.enables("pin") && !free.enables("unpin"));
        assert!(!free.enables("change"), "layout power insufficient");
    }

    #[test]
    fn full_top_offers_no_pin() {
        let free = RowMenu::of(true, true).with_pin(true, false, false);
        assert!(!free.enables("pin"));
        let pinned = RowMenu::of(true, true).with_pin(true, true, false);
        assert!(pinned.enables("unpin"));
    }

    #[test]
    fn unknown_action_is_off() {
        assert!(!RowMenu::of(true, true).enables("delete"));
        assert!(!RowMenu::of(true, true).enables(""));
    }

    #[test]
    fn menu_orders_items_unique_keys() {
        let found = items();
        let actions: Vec<&str> = found.iter().map(|(action, _)| action.as_str()).collect();
        assert_eq!(
            actions,
            [
                "widget.open",
                "widget.embed",
                "widget.surface",
                "widget.copy",
                "widget.forget",
                "widget.pin",
                "widget.unpin",
                "widget.change",
                "widget.remove"
            ]
        );
        let keys: Vec<char> = found
            .iter()
            .filter_map(|(_, label)| label.split('_').nth(1)?.chars().next())
            .map(|key| key.to_ascii_lowercase())
            .collect();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(keys.len(), found.len(), "item has mnemonic");
        assert_eq!(unique.len(), keys.len(), "no shared keys");
    }

    #[test]
    fn show_in_names_surfaces_once() {
        let menu = model();
        let take = menu
            .item_link(0, gio::MENU_LINK_SECTION)
            .expect("the first section");
        let surfaces = take
            .item_link(2, gio::MENU_LINK_SUBMENU)
            .expect("Show In holds a submenu");
        let targets: Vec<String> = (0..surfaces.n_items())
            .filter_map(|at| {
                surfaces
                    .item_attribute_value(at, gio::MENU_ATTRIBUTE_TARGET, None)
                    .and_then(|value| value.get::<String>())
            })
            .collect();
        assert_eq!(targets, ["strip", "pane", "side", "window"]);
        for target in &targets {
            assert!(crate::domain::widget_surface::Surface::from_key(target).is_some());
        }
    }

    #[test]
    fn surface_tracks_open_and_view() {
        let web = cfg!(feature = "web-embed");
        assert_eq!(RowMenu::of(false, true).enables("surface"), web);
        assert!(!RowMenu::of(true, false).enables("surface"));
        assert_eq!(RowMenu::of(false, true).enables("embed"), web);
        assert!(!RowMenu::of(true, false).enables("embed"));
        assert!(!RowMenu::of(true, false).enables("forget"));
    }

    #[test]
    fn change_remove_hide_when_disabled() {
        let menu = model();
        for index in [1, 2] {
            let section = menu
                .item_link(index, gio::MENU_LINK_SECTION)
                .expect("a section of hidden items");
            for at in 0..section.n_items() {
                let hidden = section
                    .item_attribute_value(at, "hidden-when", None)
                    .and_then(|value| value.get::<String>());
                assert_eq!(hidden.as_deref(), Some("action-disabled"));
            }
        }
    }
}
