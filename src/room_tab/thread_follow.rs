//! Follow button in the side panel header, for the thread the panel shows. It appears only on a
//! homeserver with thread subscriptions (MSC4306) and reverts if the homeserver refuses.

use super::*;
use crate::matrix::FollowError;

fn follow_words(following: bool) -> String {
    if following {
        gettextrs::gettext("Unfollow thread")
    } else {
        gettextrs::gettext("Follow thread")
    }
}

fn failure_words(follow: bool, error: FollowError) -> String {
    match (error, follow) {
        (FollowError::Unsupported, _) => {
            gettextrs::gettext("Your homeserver doesn't support following threads")
        }
        (FollowError::Failed, true) => {
            gettextrs::gettext("Breve couldn't follow the thread. Try again later.")
        }
        (FollowError::Failed, false) => {
            gettextrs::gettext("Breve couldn't unfollow the thread. Try again later.")
        }
    }
}

impl RoomTab {
    /// Hides the button until the homeserver answers, and for good without thread subscriptions.
    pub(super) fn refresh_thread_follow(&self, thread_root: OwnedEventId) {
        // The write's answer sets the button for this thread. Until then it hides, as it can show
        // the state of the thread that was open meanwhile.
        if self.imp().follow_writing.borrow().as_ref() == Some(&thread_root) {
            self.imp().thread_follow.set_visible(false);
            return;
        }
        let stamp = self.imp().follow_load.bump();
        self.imp().thread_follow.set_visible(false);
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let asked = thread_root.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::is_following(&room, &asked).await },
            move |tab, result| {
                if !tab.follow_response_applies(stamp, &thread_root) {
                    return;
                }
                if let Ok(following) = result {
                    tab.show_thread_follow(following);
                }
            },
        );
    }

    fn follow_response_applies(&self, stamp: u64, thread_root: &OwnedEventId) -> bool {
        self.imp().follow_load.is_current(stamp)
            && self.imp().panel_thread_root.borrow().as_ref() == Some(thread_root)
    }

    pub(super) fn show_thread_follow(&self, following: bool) {
        let imp = self.imp();
        let button = imp.thread_follow.get();
        imp.follow_syncing.set(true);
        button.set_active(following);
        imp.follow_syncing.set(false);
        crate::support::widgets::name_control(&button, &follow_words(following));
        button.set_sensitive(true);
        button.set_visible(true);
    }

    pub(super) fn toggle_thread_follow(&self) {
        let imp = self.imp();
        if imp.follow_syncing.get() {
            return;
        }
        let thread_root = imp.panel_thread_root.borrow().clone();
        let room = imp.room.borrow().as_ref().and_then(RoomObject::room);
        let (Some(thread_root), Some(room)) = (thread_root, room) else {
            return;
        };
        let follow = imp.thread_follow.is_active();
        imp.follow_load.bump();
        imp.follow_writing.replace(Some(thread_root.clone()));
        // One request at a time. The label shows the state being set.
        imp.thread_follow.set_sensitive(false);
        crate::support::widgets::name_control(&*imp.thread_follow, &follow_words(follow));
        let asked = thread_root.clone();
        crate::support::widgets::on_tokio_try(
            self,
            async move { crate::matrix::set_following(&room, asked, follow).await },
            move |tab, result| {
                tab.imp().follow_writing.replace(None);
                // One write runs at a time, and a refresh of another thread doesn't drop it.
                if tab.imp().panel_thread_root.borrow().as_ref() != Some(&thread_root) {
                    return;
                }
                tab.imp().follow_load.bump();
                match result {
                    Ok(()) => tab.show_thread_follow(follow),
                    Err(error) => {
                        crate::support::widgets::toast_near(tab, &failure_words(follow, error));
                        if error == FollowError::Unsupported {
                            tab.imp().thread_follow.set_visible(false);
                        } else {
                            tab.show_thread_follow(!follow);
                        }
                    }
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_follow_reply_wins() {
        skip_without_gtk!();
        let tab = RoomTab::default();
        let root = || matrix_sdk::ruma::owned_event_id!("$root:example.org");
        tab.imp().panel_thread_root.replace(Some(root()));
        tab.refresh_thread_follow(root());
        let older = tab.imp().follow_load.current();
        assert!(tab.follow_response_applies(older, &root()));
        tab.refresh_thread_follow(root());
        assert!(!tab.follow_response_applies(older, &root()));
        let newer = tab.imp().follow_load.current();
        tab.imp().panel_thread_root.replace(None);
        assert!(
            !tab.follow_response_applies(newer, &root()),
            "the thread closed"
        );
    }

    #[test]
    fn reply_applies_after_refresh_mid_write() {
        skip_without_gtk!();
        let tab = RoomTab::default();
        let root = || matrix_sdk::ruma::owned_event_id!("$root:example.org");
        tab.imp().panel_thread_root.replace(Some(root()));
        let writing = tab.imp().follow_load.bump();
        tab.imp().follow_writing.replace(Some(root()));
        tab.refresh_thread_follow(root());
        assert!(tab.follow_response_applies(writing, &root()));
    }

    #[test]
    fn refresh_in_write_hides_button() {
        skip_without_gtk!();
        let tab = RoomTab::default();
        let root = || matrix_sdk::ruma::owned_event_id!("$root:example.org");
        tab.imp().panel_thread_root.replace(Some(root()));
        tab.imp().follow_writing.replace(Some(root()));
        tab.show_thread_follow(true);
        tab.refresh_thread_follow(root());
        assert!(!tab.imp().thread_follow.get_visible());
    }

    #[test]
    fn words_state_what_press_does() {
        assert_eq!(follow_words(false), "Follow thread");
        assert_eq!(follow_words(true), "Unfollow thread");
    }

    #[test]
    fn follow_failure_words_name_action() {
        assert!(failure_words(true, FollowError::Failed).contains("couldn't follow"));
        assert!(failure_words(false, FollowError::Failed).contains("couldn't unfollow"));
        assert!(failure_words(true, FollowError::Unsupported).contains("doesn't support following"));
        assert_eq!(
            failure_words(true, FollowError::Unsupported),
            failure_words(false, FollowError::Unsupported),
            "one fact for both"
        );
    }

    #[test]
    fn button_follows_state_and_panel() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        let button = tab.imp().thread_follow.get();
        assert!(!button.get_visible());

        tab.show_thread_follow(true);
        assert!(button.get_visible() && button.is_active());
        assert_eq!(button.tooltip_text().as_deref(), Some("Unfollow thread"));

        tab.show_thread_follow(false);
        assert!(!button.is_active());
        assert_eq!(button.tooltip_text().as_deref(), Some("Follow thread"));

        tab.leave_panel_thread();
        assert!(!button.get_visible());
    }

    #[test]
    fn press_without_thread_does_nothing() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        tab.imp().thread_follow.set_active(true);
        assert!(tab.imp().thread_follow.is_sensitive());
    }
}
