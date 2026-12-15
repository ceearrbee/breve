//! The bars of the main window: a split header while a conversation is docked beside the full buddy
//! list, and the window bar in every other layout.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::domain::layout::Collapse;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chrome {
    pub(crate) session_bar: bool,
    /// The identity header is the top of the sidebar and holds the main menu and the window
    /// buttons of its side.
    pub(crate) header_is_bar: bool,
    pub(crate) pane_buttons: bool,
}

// The bars for a layout. The split header needs the full buddy list (so the identity header is on
// screen) and a docked conversation. `strip_in_corner` is true where the icon strip would push the
// window buttons out of the corner.
fn chrome_for(docked: bool, collapse: Collapse, strip_in_corner: bool) -> Chrome {
    let split = docked && collapse == Collapse::List && !strip_in_corner;
    Chrome {
        session_bar: !split,
        header_is_bar: split,
        pane_buttons: split,
    }
}

impl super::MatrixClientWindow {
    pub(super) fn refresh_chrome(&self) {
        let imp = self.imp();
        let roster = imp.roster_view.get();
        let menu = imp.main_menu_button.get();
        let roster_at_end = crate::settings::ROSTER_ON_RIGHT.get();
        let strip_in_corner = roster_at_end
            && crate::settings::ICON_STRIP_ON_RIGHT.get()
            && !roster.imp().header_end_controls.is_empty();
        let chrome = chrome_for(self.pane().is_some(), roster.collapse(), strip_in_corner);
        if chrome.header_is_bar {
            if menu.is_ancestor(&*imp.session_header) {
                imp.session_header.remove(&menu);
            }
            roster.set_header_bar(Some(&menu), roster_at_end);
        } else {
            roster.set_header_bar(None, roster_at_end);
            if menu.parent().is_none() {
                self.pack_session_header(roster_at_end);
            }
        }
        imp.session_header.set_visible(chrome.session_bar);
        let corner = self.corner_pane(roster_at_end);
        for parts in self.all_panes() {
            let buttons = chrome.pane_buttons && Some(parts.id) == corner;
            if let Some(header) = &parts.header {
                header.set_window_buttons(buttons && roster_at_end, buttons && !roster_at_end);
            }
            parts
                .overview
                .set_show_start_title_buttons(buttons && roster_at_end);
            parts
                .overview
                .set_show_end_title_buttons(buttons && !roster_at_end);
        }
    }

    // The header packs from the edge inward: the button for a hidden list, the menu, the chip. The
    // menu stays out while the buddy list's header has it.
    pub(super) fn pack_session_header(&self, roster_at_end: bool) {
        let imp = self.imp();
        let header = imp.session_header.get();
        let button = imp.show_roster_button.get().upcast::<gtk::Widget>();
        let menu = imp.main_menu_button.get().upcast::<gtk::Widget>();
        let chip = imp.connection_chip.borrow().clone();
        let free = |widget: &gtk::Widget| widget.parent().is_none() || widget.is_ancestor(&header);
        let packed: Vec<gtk::Widget> = [Some(button), Some(menu), chip.map(Cast::upcast)]
            .into_iter()
            .flatten()
            .filter(free)
            .collect();
        for widget in &packed {
            if widget.parent().is_some() {
                header.remove(widget);
            }
        }
        for widget in &packed {
            if widget.is::<gtk::Button>() && !roster_at_end {
                header.pack_start(widget);
            } else {
                header.pack_end(widget);
            }
        }
    }

    /// F10 opens the main menu of the visible page. GTK uses one primary menu per window and the
    /// other pages give theirs up.
    pub(super) fn sync_primary_menu(&self) {
        let imp = self.imp();
        let menus = [
            ("loading", imp.loading_menu_button.get()),
            ("restore-failed", imp.restore_menu_button.get()),
            ("login", imp.login_menu_button.get()),
            ("session", imp.main_menu_button.get()),
        ];
        let follow = move |stack: &gtk::Stack| {
            let page = stack.visible_child_name();
            for (name, menu) in &menus {
                menu.set_primary(page.as_deref() == Some(*name));
            }
        };
        follow(&imp.stack);
        imp.stack.connect_visible_child_name_notify(follow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docked_full_list_splits_header() {
        let split = chrome_for(true, Collapse::List, false);
        assert!(!split.session_bar);
        assert!(split.header_is_bar);
        assert!(split.pane_buttons);
    }

    #[test]
    fn other_layouts_keep_window_bar() {
        for (docked, collapse, strip_in_corner) in [
            (false, Collapse::List, false),
            (true, Collapse::IconStrip, false),
            (true, Collapse::Away, false),
            (true, Collapse::List, true),
        ] {
            let chrome = chrome_for(docked, collapse, strip_in_corner);
            assert!(chrome.session_bar, "{docked} {collapse:?}");
            assert!(!chrome.header_is_bar);
            assert!(!chrome.pane_buttons);
        }
    }
}
