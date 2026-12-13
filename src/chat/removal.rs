//! Removal card, shown when another user removed or banned this user, with who and why.
//! It replaces the composer, as the room accepts no messages.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ChatView;
use crate::models::RoomObject;

impl ChatView {
    pub(super) fn watch_removal(&self, room: matrix_sdk::Room) {
        self.show_removal(None);
        let handle = crate::support::runtime::drive(
            self,
            async move { crate::matrix::own_removal::watch_removal(room) },
            |view, removal| {
                view.show_removal(removal.map(|removal| removal.sentence()).as_deref());
            },
        );
        super::imp::rewatch(&self.imp().notices.removal_watch, handle);
    }

    /// `None` hides the card and re-enables the composer.
    pub(super) fn show_removal(&self, sentence: Option<&str>) {
        let imp = self.imp();
        let card = imp.removal_card.get();
        card.set_icon_name(Some("process-stop-symbolic"));
        card.set_title(sentence.unwrap_or_default());
        card.set_button_label(Some(&gettextrs::gettext("Close Conversation")));
        card.set_revealed(sentence.is_some());
        imp.composer_box
            .set_sensitive(sentence.is_none() && !imp.notices.server_notice.get());
        imp.notices.removed.set(sentence.is_some());
        self.sync_composer_bar();
    }

    /// When true, a drop, a paste and an accepted confirm dialog send nothing and explain why.
    pub(super) fn refuses_sends(&self) -> bool {
        let imp = self.imp();
        let card = if imp.notices.removed.get() {
            &imp.removal_card
        } else if imp.notices.server_notice.get() {
            &imp.server_notice_card
        } else {
            return false;
        };
        crate::support::widgets::toast_near(self, &card.title());
        true
    }

    pub(super) fn close_after_removal(&self) {
        let room_id = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::room_id)
            .unwrap_or_default();
        if !room_id.is_empty() {
            crate::chat_window::close_room_tabs_everywhere(&room_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_card_replaces_message_box() {
        skip_without_gtk!();
        let (view, _asked) = crate::chat::tests::view_with_command();
        let imp = view.imp();
        assert!(!imp.removal_card.is_revealed());
        view.show_removal(Some("Bob removed you from this room. Reason: spam"));
        assert!(imp.removal_card.is_revealed());
        assert_eq!(
            imp.removal_card.title(),
            "Bob removed you from this room. Reason: spam"
        );
        assert!(!imp.composer_box.is_sensitive());
        assert!(
            !imp.composer_bar.property::<bool>("visible"),
            "composer hidden"
        );
        view.show_removal(None);
        assert!(!imp.removal_card.is_revealed());
        assert!(imp.composer_box.is_sensitive());
        assert!(imp.composer_bar.property::<bool>("visible"));
    }

    #[test]
    fn removal_overrides_composer_visible() {
        skip_without_gtk!();
        let (view, _asked) = crate::chat::tests::view_with_command();
        view.show_removal(Some("Bob removed you from this room"));
        view.set_composer_visible(false);
        view.set_composer_visible(true);
        assert!(!view.imp().composer_bar.property::<bool>("visible"));
        view.show_removal(None);
        assert!(view.imp().composer_bar.property::<bool>("visible"));
    }

    #[test]
    fn removed_reader_sends_no_file() {
        skip_without_gtk!();
        let (view, mut asked) = crate::chat::tests::view_with_command();
        let file = crate::chat::attachments::Staged {
            source: crate::chat::attachments::Source::File("/tmp/a.png".into()),
            mime: "image/png".to_owned(),
            name: "a.png".to_owned(),
            size: 10,
        };
        let message = crate::chat::attachments::ConfirmTarget::Message;
        view.show_removal(Some("Bob removed you from this room"));
        view.send_within_limit(std::slice::from_ref(&file), &message, None, None);
        assert!(asked.try_recv().is_err(), "nothing sent");
        view.show_removal(None);
        view.send_within_limit(std::slice::from_ref(&file), &message, None, None);
        assert!(asked.try_recv().is_ok());
    }

    #[test]
    fn removal_card_on_load_failure() {
        skip_without_gtk!();
        let (view, _asked) = crate::chat::tests::view_with_command();
        let imp = view.imp();
        view.show_removal(Some("Bob removed you from this room"));
        imp.stack.set_visible_child_name("load-failed");
        assert!(!imp.removal_card.is_ancestor(&*imp.stack));
        assert!(imp.removal_card.is_revealed());
    }
}
