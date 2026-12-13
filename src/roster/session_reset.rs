//! Resets what the previous account's session left in the buddy list.

use super::*;

impl RosterView {
    /// Records whether the sync failed to start. An empty list then shows the reason and Try
    /// Again, instead of the first-run page.
    pub(super) fn set_sync_failed(&self, failed: bool) {
        let imp = self.imp();
        if imp.sync_failed.replace(failed) == failed {
            return;
        }
        // A retry ends a failure, and the list shows loading until the rooms arrive.
        if !failed {
            imp.list_loaded.set(false);
        }
        let refresh = imp.refresh_empty.borrow().clone();
        if let Some(refresh) = refresh {
            refresh();
        }
    }

    /// Drops the client. A late `profile-changed` can still run on it. The list ignores the
    /// pointer until the next account is in, or a row would open a room on a dead client.
    pub(crate) fn reset_for_new_session(&self) {
        let imp = self.imp();
        self.stop_diffs();
        self.stop_recovery_watch();
        imp.client.take();
        self.set_sensitive(false);
        // The first session of a new account asks for the recovery key again, and
        // shows the loading page until its room list arrives.
        imp.auto_recovery_prompted.set(false);
        imp.list_loaded.set(false);
        imp.sync_failed.set(false);
        imp.current_recovery
            .set(crate::matrix::RecoveryAffordance::default());
        imp.recovery_note.set_revealed(false);
        imp.counts.forget_knocks();
        imp.space.forget_reads();
        self.show_requests_waiting(0);
        self.mark_mentions(false);
        self.reset_identity();
        self.drop_space_filter();
    }
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;
    use adw::subclass::prelude::*;

    use super::RosterView;

    fn view_on_a_space_page() -> RosterView {
        let view = RosterView::default();
        let space: crate::models::RoomObject = glib::Object::new();
        space.set_room_id("!space:example.org");
        view.imp().space.children.borrow_mut().insert(
            space.room_id(),
            std::collections::HashSet::from(["!unjoined:example.org".to_owned()]),
        );
        // With no joined child, the space opens its page.
        view.select_space(&space);
        assert_eq!(
            view.imp().space.opened_home.borrow().as_deref(),
            Some("!space:example.org")
        );
        crate::shell::space_window::close_all();
        view
    }

    #[test]
    fn dropped_space_filter_clears_page() {
        skip_without_gtk!();
        let view = view_on_a_space_page();
        view.drop_space_filter();
        assert!(view.imp().space.opened_home.borrow().is_none());
        assert!(view.imp().space.selected.borrow().is_none());
    }

    #[test]
    fn new_session_starts_on_list() {
        skip_without_gtk!();
        let view = view_on_a_space_page();
        view.reset_for_new_session();
        assert_eq!(
            view.imp().content_stack.visible_child_name().as_deref(),
            Some("rooms")
        );
        assert!(view.imp().space.selected.borrow().is_none());
    }

    #[test]
    fn new_session_has_empty_header() {
        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        imp.identity_name.set_label("Alice");
        imp.identity_avatar.set_text(Some("Alice"));
        imp.icon_strip_identity_avatar.set_text(Some("Alice"));
        imp.personal_message.set_text("out to lunch");
        imp.status_emoji_button.set_label("🍕");

        view.reset_for_new_session();
        assert_eq!(imp.identity_name.label(), "");
        for avatar in [&imp.identity_avatar, &imp.icon_strip_identity_avatar] {
            assert!(avatar.text().unwrap_or_default().is_empty());
            assert!(avatar.custom_image().is_none());
        }
        assert_eq!(imp.personal_message.text(), "");
        assert_eq!(
            imp.status_emoji_button.label().as_deref(),
            Some(super::super::identity::NO_STATUS_EMOJI)
        );
    }

    #[test]
    fn new_session_resets_first_run() {
        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        imp.auto_recovery_prompted.set(true);
        imp.list_loaded.set(true);
        imp.counts.knocks_counted.set(Some(3));
        imp.counts.knocks_changed.set(true);
        imp.counts.invite_baseline.set(Some(2));
        view.show_requests_waiting(2);
        view.mark_mentions(true);
        imp.client
            .replace(Some(crate::test_support::offline_client()));

        view.reset_for_new_session();
        assert!(!imp.auto_recovery_prompted.get());
        assert!(!imp.list_loaded.get());
        assert_eq!(imp.counts.knocks_counted.get(), None);
        assert!(!imp.counts.knocks_changed.get());
        assert_eq!(imp.counts.requests_waiting.get(), 0);
        assert!(!imp.requests_count.is_visible());
        assert!(!imp.mentions_button.has_css_class("has-mentions"));
        assert!(imp.client.borrow().is_none());
        assert!(!view.is_sensitive(), "list ignores pointer");
    }

    #[test]
    fn failed_sync_not_first_run() {
        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        view.show_sync_failed();
        assert!(imp.sync_failed_page.get_visible());
        assert!(!imp.first_run_page.get_visible());

        view.show_connection(crate::matrix::connection::Connection::Online);
        assert!(!imp.sync_failed_page.get_visible());
        assert!(!imp.first_run_page.get_visible(), "retry, not first run");
    }

    #[test]
    fn emptied_list_clears_invite_baseline() {
        skip_without_gtk!();
        let view = RosterView::default();
        view.imp().counts.invite_baseline.set(Some(0));
        view.clear();
        assert_eq!(view.imp().counts.invite_baseline.get(), None);
    }
}
