//! Account, Devices and Encryption pages, from [`crate::account_settings::AccountPages`].
//! They stay hidden before sign-in, and while shown, the sidebar labels the two sections.

use adw::prelude::*;
use adw::subclass::prelude::*;

impl super::imp::Preferences {
    pub(super) fn build_account_pages(&self) {
        self.devices_bin
            .set_child(Some(&self.account_page.devices_page()));
        self.encryption_bin
            .set_child(Some(&self.account_page.encryption_page()));
        let page = self.account_page.downgrade();
        self.obj().connect_is_active_notify(move |window| {
            if let Some(page) = page.upgrade() {
                page.window_active(window.is_active());
            }
        });
        let page = self.account_page.downgrade();
        let account_children = [
            self.account_page.get().upcast::<gtk::Widget>(),
            self.devices_bin.get().upcast(),
            self.encryption_bin.get().upcast(),
        ];
        self.stack.connect_visible_child_notify(move |stack| {
            let shown = stack.visible_child();
            if shown.is_some_and(|child| account_children.contains(&child)) {
                if let Some(page) = page.upgrade() {
                    page.load();
                }
            }
        });
        let obj = self.obj().downgrade();
        self.sidebar_list.set_header_func(move |row, _| {
            let shown = obj
                .upgrade()
                .is_some_and(|prefs| prefs.imp().account_stack_page.is_visible());
            row.set_header(
                part_title(row.index(), shown)
                    .map(|title| header(&title))
                    .as_ref(),
            );
        });
    }

    pub(super) fn show_account_pages(&self, client: matrix_sdk::Client) {
        self.account_page.set_client(client);
        for page in [
            &self.account_stack_page,
            &self.devices_stack_page,
            &self.encryption_stack_page,
        ] {
            page.set_visible(true);
        }
        crate::dialogs::sidebar_window::refresh_sidebar(&self.sidebar_list, &self.stack, 0);
        // A page that is already visible doesn't change the visible child.
        let shown = self.stack.visible_child_name();
        if shown.is_some_and(|name| ["account", "devices", "encryption"].contains(&name.as_str())) {
            self.account_page.load();
        }
    }
}

pub(crate) fn close_signed_in() {
    if let Some(prefs) = crate::support::one_window::find::<super::Preferences>("settings") {
        if prefs.has_client() {
            prefs.close();
        }
    }
}

const ACCOUNT_PAGES: i32 = 3;

fn part_title(index: i32, account_shown: bool) -> Option<String> {
    match index {
        _ if !account_shown => None,
        0 => Some(gettextrs::gettext("Your Account")),
        ACCOUNT_PAGES => Some(gettextrs::gettext("Breve")),
        _ => None,
    }
}

fn header(title: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .margin_top(12)
        .margin_bottom(3)
        .margin_start(12)
        .css_classes(["caption-heading", "dimmed"])
        .build();
    label.set_accessible_role(gtk::AccessibleRole::Heading);
    label
}

#[cfg(test)]
mod tests {
    use super::part_title;

    #[test]
    fn part_titles_follow_account_pages() {
        assert!(part_title(0, true).is_some());
        assert!(part_title(1, true).is_none());
        assert!(part_title(3, true).is_some());
        assert!(part_title(4, true).is_none());
        assert!((0..10).all(|index| part_title(index, false).is_none()));
    }
}
