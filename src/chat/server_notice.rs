//! Card for `m.server_notice` rooms, which take no user messages: a line replaces the message box.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ChatView;
use crate::models::RoomObject;

impl ChatView {
    /// `is-server-notice` resolves after the room opens.
    pub(super) fn watch_server_notice(&self, room: &RoomObject) {
        self.stop_server_notice_watch();
        self.show_server_notice(room.is_server_notice());
        let handler = room.connect_is_server_notice_notify(weak!(self as view, move |room| {
            view.show_server_notice(room.is_server_notice());
        }));
        self.imp()
            .notices
            .server_notice_watch
            .replace(Some((room.clone().upcast(), handler)));
    }

    pub(crate) fn stop_server_notice_watch(&self) {
        if let Some((room, handler)) = self.imp().notices.server_notice_watch.take() {
            room.disconnect(handler);
        }
    }

    pub(super) fn show_server_notice(&self, notices: bool) {
        let imp = self.imp();
        let card = imp.server_notice_card.get();
        card.set_icon_name(Some("dialog-information-symbolic"));
        card.set_title(&crate::domain::server_notice::no_reply_line());
        card.set_revealed(notices);
        imp.composer_box
            .set_sensitive(!notices && !imp.notices.removed.get());
        imp.notices.server_notice.set(notices);
        self.sync_composer_bar();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_notice_card_replaces_composer() {
        skip_without_gtk!();
        let (view, _asked) = crate::chat::tests::view_with_command();
        let imp = view.imp();
        assert!(!imp.server_notice_card.is_revealed());
        view.show_server_notice(true);
        assert!(imp.server_notice_card.is_revealed());
        assert!(imp.server_notice_card.title().contains("can't reply"));
        assert!(!imp.composer_box.is_sensitive());
        assert!(!imp.composer_bar.property::<bool>("visible"));
        assert!(view.refuses_sends());
        view.show_server_notice(false);
        assert!(!imp.server_notice_card.is_revealed());
        assert!(imp.composer_box.is_sensitive());
        assert!(imp.composer_bar.property::<bool>("visible"));
        assert!(!view.refuses_sends());
    }

    #[test]
    fn card_follows_room_object_tag() {
        skip_without_gtk!();
        let (view, _asked) = crate::chat::tests::view_with_command();
        let room: RoomObject = glib::Object::new();
        view.watch_server_notice(&room);
        assert!(!view.imp().server_notice_card.is_revealed());
        room.set_is_server_notice(true);
        assert!(view.imp().server_notice_card.is_revealed());
        room.set_is_server_notice(false);
        assert!(!view.imp().server_notice_card.is_revealed());
        view.stop_server_notice_watch();
        room.set_is_server_notice(true);
        assert!(!view.imp().server_notice_card.is_revealed());
    }

    #[test]
    fn server_notice_leaves_removed_composer_off() {
        skip_without_gtk!();
        let (view, _asked) = crate::chat::tests::view_with_command();
        view.show_removal(Some("Bob removed you from this room"));
        view.show_server_notice(true);
        view.show_server_notice(false);
        assert!(!view.imp().composer_box.is_sensitive());
    }
}
