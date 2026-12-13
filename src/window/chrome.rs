//! The bars of the main window: a split header while a conversation is docked beside the full buddy
//! list, and the window bar in every other layout.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::domain::layout::Collapse;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chrome {
    pub(crate) session_bar: bool,
    /// The identity header is the top of the sidebar and holds the main menu and the window
    /// buttons at the start.
    pub(crate) header_is_bar: bool,
    pub(crate) pane_buttons: bool,
}

// The bars for a layout. The split header needs the full buddy list (so the identity header is on
// screen) and a docked conversation.
fn chrome_for(docked: bool, collapse: Collapse) -> Chrome {
    let split = docked && collapse == Collapse::List;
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
        let chrome = chrome_for(self.pane().is_some(), roster.collapse());
        let menu = imp.main_menu_button.get();
        if chrome.header_is_bar {
            if menu.is_ancestor(&*imp.session_header) {
                imp.session_header.remove(&menu);
            }
            roster.set_header_bar(Some(&menu));
        } else {
            roster.set_header_bar(None);
            if menu.parent().is_none() {
                // The menu goes back to the end and the chip after it. The chip then stays to the
                // left of the menu.
                let chip = imp.connection_chip.borrow().clone();
                if let Some(chip) = &chip {
                    imp.session_header.remove(chip);
                }
                imp.session_header.pack_end(&menu);
                if let Some(chip) = &chip {
                    imp.session_header.pack_end(chip);
                }
            }
        }
        imp.session_header.set_visible(chrome.session_bar);
        let corner = self.top_right_pane();
        for parts in self.all_panes() {
            let buttons = chrome.pane_buttons && Some(parts.id) == corner;
            if let Some(header) = &parts.header {
                header.set_window_buttons(false, buttons);
            }
            parts.overview.set_show_end_title_buttons(buttons);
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
        let split = chrome_for(true, Collapse::List);
        assert!(!split.session_bar);
        assert!(split.header_is_bar);
        assert!(split.pane_buttons);
    }

    #[test]
    fn other_layouts_keep_window_bar() {
        for (docked, collapse) in [
            (false, Collapse::List),
            (true, Collapse::IconStrip),
            (true, Collapse::Away),
        ] {
            let chrome = chrome_for(docked, collapse);
            assert!(chrome.session_bar, "{docked} {collapse:?}");
            assert!(!chrome.header_is_bar);
            assert!(!chrome.pane_buttons);
        }
    }
}
