//! Hover action bar of a message, built on first reveal, and the [`Offers`] the menu and keys read.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatRow;
use crate::models::ItemKind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)] // independent facts, not a state
pub(in crate::chat) struct Offers {
    pub(in crate::chat) react: bool,
    pub(in crate::chat) reply: bool,
    pub(in crate::chat) thread: bool,
    pub(in crate::chat) retry: bool,
    pub(in crate::chat) edit: bool,
    pub(in crate::chat) delete: bool,
    /// Only a row with the menu gets the bar and the right-click menu.
    pub(in crate::chat) menu: bool,
}

impl Offers {
    pub(in crate::chat) fn of(kind: ItemKind, can_edit: bool, delete: bool) -> Self {
        let message = kind == ItemKind::Message;
        Self {
            react: message,
            reply: message,
            thread: message,
            retry: kind == ItemKind::UnableToDecrypt,
            edit: can_edit,
            delete,
            menu: message || kind == ItemKind::Poll,
        }
    }

    /// A row from the earlier room of an upgrade: only the menu, limited to read-only actions.
    pub(in crate::chat) fn earlier(kind: ItemKind) -> Self {
        Self {
            menu: Self::of(kind, false, false).menu,
            ..Self::default()
        }
    }

    pub(in crate::chat) fn any(self) -> bool {
        self.react
            || self.reply
            || self.thread
            || self.retry
            || self.edit
            || self.delete
            || self.menu
    }
}

#[derive(Debug)]
pub(in crate::chat) struct ActionBar {
    pub(in crate::chat) bar: gtk::Box,
    pub(in crate::chat) react: gtk::MenuButton,
    pub(in crate::chat) reply: gtk::Button,
    pub(in crate::chat) thread: gtk::Button,
    pub(in crate::chat) retry: gtk::Button,
    pub(in crate::chat) edit: gtk::Button,
    pub(in crate::chat) delete: gtk::Button,
    pub(in crate::chat) menu: gtk::MenuButton,
}

fn button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    label_widget(button.upcast_ref(), label);
    button
}

fn menu_button(icon: &str, label: &str) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder().icon_name(icon).build();
    label_widget(button.upcast_ref(), label);
    button
}

fn label_widget(widget: &gtk::Widget, label: &str) {
    widget.set_tooltip_text(Some(label));
    widget.update_property(&[gtk::accessible::Property::Label(label)]);
    widget.add_css_class("flat");
    crate::support::platform::tooltip_on_long_press(widget);
}

impl ActionBar {
    fn new() -> Self {
        let bar = gtk::Box::builder()
            .can_target(false)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .spacing(2)
            .css_classes(["card", "message-actions"])
            .build();
        let this = Self {
            react: menu_button("face-smile-symbolic", &gettextrs::gettext("Add reaction")),
            reply: button("mail-reply-sender-symbolic", &gettextrs::gettext("Reply")),
            thread: button(
                "breve-threads-symbolic",
                &gettextrs::gettext("Reply in thread"),
            ),
            retry: button(
                "view-refresh-symbolic",
                &gettextrs::gettext("Retry decrypting message"),
            ),
            edit: button("document-edit-symbolic", &gettextrs::gettext("Edit")),
            delete: button("user-trash-symbolic", &gettextrs::gettext("Delete")),
            menu: menu_button("view-more-symbolic", &gettextrs::gettext("Message menu")),
            bar,
        };
        for widget in [
            this.react.upcast_ref::<gtk::Widget>(),
            this.reply.upcast_ref(),
            this.thread.upcast_ref(),
            this.retry.upcast_ref(),
            this.edit.upcast_ref(),
            this.delete.upcast_ref(),
            this.menu.upcast_ref(),
        ] {
            this.bar.append(widget);
        }
        this
    }

    fn show(&self, offers: Offers) {
        self.react.set_visible(offers.react);
        self.reply.set_visible(offers.reply);
        self.thread.set_visible(offers.thread);
        self.retry.set_visible(offers.retry);
        self.edit.set_visible(offers.edit);
        self.delete.set_visible(offers.delete);
        self.menu.set_visible(offers.menu);
    }

    fn connect_signals(&self, row: &ChatRow) {
        // Built on first open: a room builds up to 200 rows at once.
        self.react
            .set_create_popup_func(weak!(row, move |_| row.ensure_reaction_popover()));
        self.react
            .connect_active_notify(weak!(row, move |_| row.update_actions()));
        self.menu
            .set_create_popup_func(weak!(row, move |_| row.ensure_row_menu()));
        // Keep the bar visible while the menu is open. Re-read the ban-bot switch on each
        // open: the popup function runs only on the first open.
        self.menu.connect_active_notify(weak!(row, move |button| {
            if button.is_active() {
                row.sync_bot_ban_action();
            }
            row.update_actions();
        }));
        self.edit
            .connect_clicked(weak!(row, move |_| row.fire_edit()));
        self.delete
            .connect_clicked(weak!(row, move |_| row.fire_redact()));
        self.reply
            .connect_clicked(weak!(row, move |_| row.fire_reply()));
        self.thread
            .connect_clicked(weak!(row, move |_| row.fire_open_thread()));
        self.retry
            .connect_clicked(weak!(row, move |_| row.fire_retry_decryption()));
    }
}

impl ChatRow {
    pub(in crate::chat) fn action_bar(&self) -> &ActionBar {
        let imp = self.imp();
        imp.action_bar.get_or_init(|| {
            let bar = ActionBar::new();
            bar.connect_signals(self);
            bar.show(imp.offers.get());
            imp.row_overlay.add_overlay(&bar.bar);
            bar
        })
    }

    /// `None` until the first reveal builds it.
    pub(in crate::chat) fn built_action_bar(&self) -> Option<&ActionBar> {
        self.imp().action_bar.get()
    }

    pub(in crate::chat) fn offers(&self) -> Offers {
        self.imp().offers.get()
    }

    pub(in crate::chat) fn set_offers(&self, offers: Offers) {
        self.imp().offers.set(offers);
        if let Some(bar) = self.built_action_bar() {
            bar.show(offers);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Row keys act only on a focused message, and the bar also shows while typing.
    #[test]
    fn bar_tooltips_omit_keys() {
        skip_without_gtk!();
        let bar = ActionBar::new();
        assert_eq!(bar.reply.tooltip_text().as_deref(), Some("Reply"));
        assert_eq!(bar.delete.tooltip_text().as_deref(), Some("Delete"));
    }

    #[test]
    fn bar_offers_match_item_kind() {
        let message = Offers::of(ItemKind::Message, true, true);
        assert!(message.react && message.reply && message.thread && message.menu);
        assert!(message.edit && message.delete && !message.retry);

        let utd = Offers::of(ItemKind::UnableToDecrypt, false, false);
        assert!(utd.retry && !utd.menu && !utd.reply && !utd.react);

        let poll = Offers::of(ItemKind::Poll, false, true);
        assert!(poll.menu && poll.delete && !poll.reply && !poll.react);

        assert!(utd.any(), "retry bar shown");
        assert!(!Offers::of(ItemKind::Other, false, false).any());
    }

    #[test]
    fn earlier_row_offers_menu_alone() {
        let message = Offers::earlier(ItemKind::Message);
        assert_eq!(
            message,
            Offers {
                menu: true,
                ..Offers::default()
            }
        );
        assert!(!Offers::earlier(ItemKind::UnableToDecrypt).any());
        assert!(!Offers::earlier(ItemKind::Technical).any());
    }

    #[test]
    fn action_bar_built_on_reveal() {
        skip_without_gtk!();
        let row = ChatRow::default();
        assert!(row.built_action_bar().is_none());
        row.set_offers(Offers::of(ItemKind::Message, false, true));
        assert!(
            row.built_action_bar().is_none(),
            "offers alone build nothing"
        );
        let bar = row.action_bar();
        assert!(bar.reply.get_visible() && bar.delete.get_visible());
        assert!(!bar.edit.get_visible() && !bar.retry.get_visible());
        row.set_offers(Offers::of(ItemKind::UnableToDecrypt, false, false));
        let bar = row.action_bar();
        assert!(bar.retry.get_visible() && !bar.reply.get_visible());
    }
}
