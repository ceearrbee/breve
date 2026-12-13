//! Actions for the split panes, with their keys and the tab menu items.
//! Ctrl+W acts in the focused pane.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::{MatrixClientWindow, PaneParts, Side};
use crate::support::keys::closes_tab;

// Window actions for the panes. `imp::class_init` installs them.
const SPLIT_RIGHT: &str = "win.split-right";
const SPLIT_BELOW: &str = "win.split-below";
const CLOSE_PANE: &str = "win.close-pane";
const NEXT_PANE: &str = "win.next-pane";
const PREVIOUS_PANE: &str = "win.previous-pane";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PaneActions {
    /// A split moves a tab to a new pane and the pane needs at least two tabs.
    pub(super) split: bool,
    pub(super) close: bool,
    pub(super) cycle: bool,
}

pub(super) fn pane_actions(panes: usize, tabs: u32) -> PaneActions {
    PaneActions {
        split: tabs > 1,
        close: panes > 1,
        cycle: panes > 1,
    }
}

impl MatrixClientWindow {
    pub(crate) fn split_active(&self, side: Side) {
        let Some(parts) = self.active_pane() else {
            return;
        };
        if !self.pane_actions_now().split {
            return;
        }
        if let Some(page) = parts.view.selected_page() {
            self.split_with_page(parts.id, &page, side);
        }
    }

    fn pane_actions_now(&self) -> PaneActions {
        let tabs = self
            .active_pane()
            .map_or(0, |parts| u32::try_from(parts.view.n_pages()).unwrap_or(0));
        pane_actions(self.pane_count(), tabs)
    }

    pub(crate) fn refresh_pane_actions(&self) {
        let state = self.pane_actions_now();
        self.action_set_enabled(SPLIT_RIGHT, state.split);
        self.action_set_enabled(SPLIT_BELOW, state.split);
        self.action_set_enabled(CLOSE_PANE, state.close);
        self.action_set_enabled(NEXT_PANE, state.cycle);
        self.action_set_enabled(PREVIOUS_PANE, state.cycle);
    }

    /// Ctrl+W closes the selected tab in the focused pane, unless a dialog over the window keeps
    /// the key.
    pub(super) fn install_close_keys(&self) {
        if self.imp().close_keys.borrow().is_some() {
            return;
        }
        let close_keys = gtk::EventControllerKey::new();
        close_keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        close_keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                if !closes_tab(key, state, window.visible_dialog().is_some()) {
                    return glib::Propagation::Proceed;
                }
                window.close_active_tab();
                glib::Propagation::Stop
            }
        ));
        self.add_controller(close_keys.clone());
        self.imp().close_keys.replace(Some(close_keys));
    }

    /// Home isn't a tab, and the tab under it isn't visible.
    pub(crate) fn close_active_tab(&self) {
        if let Some(parts) = self.active_pane().filter(|parts| !parts.covers_tabs()) {
            if let Some(page) = parts.view.selected_page() {
                parts.view.close_page(&page);
            }
        }
    }

    pub(super) fn install_pane_menu(&self, parts: &Rc<PaneParts>) {
        let menu = crate::chat_window::install_tab_menu(&parts.view, &parts.overview);
        add_pane_items(&menu.menu);
        self.add_pane_menu_actions(parts, &menu);
    }

    fn add_pane_menu_actions(&self, parts: &Rc<PaneParts>, menu: &crate::chat_window::TabMenu) {
        let id = parts.id;
        for name in [
            "split-right",
            "split-below",
            "move-left",
            "move-right",
            "move-up",
            "move-down",
            "close-pane",
        ] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[strong(rename_to = target)]
                menu.target,
                move |_, _| {
                    let page = target.borrow().upgrade();
                    let page = page.or_else(|| {
                        window
                            .pane_parts(id)
                            .and_then(|parts| parts.view.selected_page())
                    });
                    let Some(page) = page else {
                        return;
                    };
                    match name {
                        "close-pane" => window.close_pane(id),
                        "split-right" => window.split_with_page(id, &page, Side::Right),
                        "split-below" => window.split_with_page(id, &page, Side::Down),
                        _ => {
                            window.move_page_to(id, &page, side_of(name));
                        }
                    }
                }
            ));
            menu.actions.add_action(&action);
        }
        let actions = menu.actions.clone();
        parts
            .view
            .connect_setup_menu(weak!(self as window, move |view, page| {
                if page.is_some() {
                    window.update_pane_menu(id, view, &actions);
                }
            }));
    }

    fn update_pane_menu(
        &self,
        id: super::PaneId,
        view: &adw::TabView,
        actions: &gio::SimpleActionGroup,
    ) {
        let layout = self.panes().map(|panes| panes.layout.borrow().clone());
        let state = pane_actions(
            self.pane_count(),
            u32::try_from(view.n_pages()).unwrap_or(0),
        );
        let states = menu_action_states(state, |side| {
            layout
                .as_ref()
                .and_then(|layout| layout.neighbor(id, side))
                .is_some()
        });
        for (name, enabled) in states {
            if let Some(action) = crate::support::actions::simple_action(actions, name) {
                action.set_enabled(enabled);
            }
        }
    }
}

fn menu_action_states(
    state: PaneActions,
    neighbor: impl Fn(Side) -> bool,
) -> [(&'static str, bool); 7] {
    [
        ("split-right", state.split),
        ("split-below", state.split),
        ("move-left", neighbor(Side::Left)),
        ("move-right", neighbor(Side::Right)),
        ("move-up", neighbor(Side::Up)),
        ("move-down", neighbor(Side::Down)),
        ("close-pane", state.close),
    ]
}

// The splits form one section, then the pane section follows with the moves and Close Pane last.
// A move and Close Pane are hidden while their action is disabled.
fn add_pane_items(menu: &gio::Menu) {
    let item = |label: String, action: &str, always: bool| {
        let item = gio::MenuItem::new(Some(&label), Some(action));
        if !always {
            item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        }
        item
    };
    let splits = gio::Menu::new();
    splits.append_item(&item(
        gettextrs::gettext("Split _Right"),
        "tab.split-right",
        true,
    ));
    splits.append_item(&item(
        gettextrs::gettext("Split _Below"),
        "tab.split-below",
        true,
    ));
    let pane = gio::Menu::new();
    for (label, action) in [
        (gettextrs::gettext("Move to L_eft Pane"), "tab.move-left"),
        (gettextrs::gettext("Move to Ri_ght Pane"), "tab.move-right"),
        (gettextrs::gettext("Move to Pane _Above"), "tab.move-up"),
        (gettextrs::gettext("Move to Pane Belo_w"), "tab.move-down"),
        (gettextrs::gettext("Close _Pane"), "tab.close-pane"),
    ] {
        pane.append_item(&item(label, action, false));
    }
    menu.insert_section(1, None, &splits);
    menu.insert_section(2, None, &pane);
}

fn side_of(name: &str) -> Side {
    match name {
        "move-left" => Side::Left,
        "move-up" => Side::Up,
        "move-down" => Side::Down,
        _ => Side::Right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_needs_second_tab() {
        assert!(pane_actions(1, 2).split);
        assert!(!pane_actions(1, 1).split, "one tab can't leave");
        assert!(!pane_actions(1, 0).split);
    }

    #[test]
    fn close_cycle_need_second_pane() {
        assert_eq!(
            pane_actions(1, 3),
            PaneActions {
                split: true,
                close: false,
                cycle: false
            }
        );
        let two = pane_actions(2, 1);
        assert!(two.close && two.cycle && !two.split);
    }

    #[test]
    fn pane_items_follow_menu_rules() {
        use crate::support::menu_case::rules;
        let menu = crate::chat_window::tab_menu_model();
        add_pane_items(&menu);
        let read = rules::sections(&menu);
        assert!(
            rules::faults(&read).is_empty(),
            "{:?}",
            rules::faults(&read)
        );
        assert_eq!(
            rules::plain_labels(&read),
            [
                vec!["Open Another View", "Move to New Window"],
                vec!["Split Right", "Split Below"],
                vec![
                    "Move to Left Pane",
                    "Move to Right Pane",
                    "Move to Pane Above",
                    "Move to Pane Below",
                    "Close Pane"
                ],
                vec!["Close Tab", "Close Other Tabs"],
            ]
        );
        for item in read.iter().flatten() {
            assert!(rules::mnemonic(&item.label).is_some(), "{}", item.label);
        }
        let actions: Vec<_> = read[1..3]
            .iter()
            .flatten()
            .filter_map(|item| item.action.as_deref())
            .collect();
        assert_eq!(
            actions,
            [
                "tab.split-right",
                "tab.split-below",
                "tab.move-left",
                "tab.move-right",
                "tab.move-up",
                "tab.move-down",
                "tab.close-pane"
            ]
        );
    }

    fn shown(menu: &gio::Menu, at: i32, states: &[(&str, bool)]) -> Vec<String> {
        let section = menu
            .item_link(at, gio::MENU_LINK_SECTION)
            .expect("a section");
        let read = |item: i32, key: &str| {
            section
                .item_attribute_value(item, key, None)
                .and_then(|value| value.get::<String>())
        };
        (0..section.n_items())
            .filter(|&item| {
                let name = read(item, gio::MENU_ATTRIBUTE_ACTION).unwrap_or_default();
                let name = name.trim_start_matches("tab.");
                let on = states.iter().any(|&(action, on)| action == name && on);
                on || read(item, "hidden-when").as_deref() != Some("action-disabled")
            })
            .map(|item| read(item, gio::MENU_ATTRIBUTE_LABEL).unwrap_or_default())
            .collect()
    }

    #[test]
    fn pane_section_needs_two_panes() {
        let menu = crate::chat_window::tab_menu_model();
        add_pane_items(&menu);
        let one = pane_actions(1, 3);
        let alone = menu_action_states(one, |_| false);
        assert!(shown(&menu, 2, &alone).is_empty(), "one pane: no section");
        let two = pane_actions(2, 3);
        let leftmost = menu_action_states(two, |side| side == Side::Right);
        assert_eq!(
            shown(&menu, 2, &leftmost),
            ["Move to Ri_ght Pane", "Close _Pane"]
        );
        let ring = menu_action_states(two, |_| true);
        assert_eq!(shown(&menu, 2, &ring).len(), 5);
        for side in [Side::Left, Side::Right, Side::Up, Side::Down] {
            let states = menu_action_states(two, |only| only == side);
            assert!(shown(&menu, 2, &states).len() >= 2, "{side:?}");
        }
    }

    #[test]
    fn each_move_item_names_side() {
        assert_eq!(side_of("move-left"), Side::Left);
        assert_eq!(side_of("move-right"), Side::Right);
        assert_eq!(side_of("move-up"), Side::Up);
        assert_eq!(side_of("move-down"), Side::Down);
    }
}
