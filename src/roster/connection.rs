//! Chip for the connection state, which is offline, lost or a sync that did not start.
//! `application/sync.rs` feeds it from [`crate::matrix::connection`].

use super::*;
use crate::matrix::connection::{
    banner_copy, start_failed_copy, start_failed_word, status_word, Connection,
};
use crate::shell::connection::Status;

impl RosterView {
    /// `Online` hides the chip. The chip waits out a short failure and records no state for a
    /// control (see [`crate::shell::connection::record`]).
    pub(crate) fn show_connection(&self, connection: Connection) {
        let copy = banner_copy(connection).zip(status_word(connection)).map(
            |((sentence, button), word)| Status {
                word,
                sentence,
                button,
            },
        );
        if copy.is_none() {
            self.set_sync_failed(false);
        }
        crate::shell::connection::show(copy);
    }

    /// After this, an empty list means the account has no conversations.
    pub(crate) fn set_list_loaded(&self) {
        let imp = self.imp();
        imp.list_loaded.set(true);
        let refresh = imp.refresh_empty.borrow().clone();
        if let Some(refresh) = refresh {
            refresh();
        }
    }

    pub(crate) fn show_sync_failed(&self) {
        crate::shell::connection::record(Connection::Lost);
        let (sentence, button) = start_failed_copy();
        crate::shell::connection::show(Some(Status {
            word: start_failed_word(),
            sentence,
            button,
        }));
        self.set_sync_failed(true);
        // No load is on its way. Show no spinner.
        self.set_list_loaded();
    }
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;

    use super::RosterView;
    use crate::matrix::connection::Connection;

    #[test]
    fn retry_clears_failure_and_reloads() {
        use adw::subclass::prelude::ObjectSubclassIsExt;
        skip_without_gtk!();
        let view = RosterView::default();
        view.show_sync_failed();
        assert!(view.imp().sync_failed.get());
        view.show_connection(Connection::Online);
        assert!(!view.imp().sync_failed.get());
        assert!(!view.imp().list_loaded.get());
    }

    #[test]
    fn chip_shows_failure_then_hides() {
        skip_without_gtk!();
        let view = RosterView::default();
        let chip = crate::shell::connection::chip();
        assert!(!chip.is_visible());

        view.show_connection(Connection::Offline);
        let offline = crate::shell::connection::chip_word(&chip).expect("a word");
        let sentence = chip.tooltip_text().unwrap_or_default();
        assert!(sentence.len() > offline.len());

        view.show_connection(Connection::Lost);
        assert_ne!(crate::shell::connection::chip_word(&chip), Some(offline));

        view.show_connection(Connection::Online);
        assert!(!chip.is_visible());
    }

    #[test]
    fn online_chip_leaves_record_alone() {
        skip_without_gtk!();
        let view = RosterView::default();
        assert_eq!(crate::shell::connection::current(), None);
        view.show_connection(Connection::Online);
        assert_eq!(crate::shell::connection::current(), None);
        crate::shell::connection::record(Connection::Offline);
        view.show_connection(Connection::Online);
        assert_eq!(
            crate::shell::connection::current(),
            Some(Connection::Offline)
        );
        view.show_sync_failed();
        assert_eq!(crate::shell::connection::current(), Some(Connection::Lost));
    }

    #[test]
    fn failed_sync_offers_reconnect_button() {
        skip_without_gtk!();
        let view = RosterView::default();
        let chip = crate::shell::connection::chip();
        view.show_sync_failed();
        assert!(crate::shell::connection::chip_word(&chip).is_some());
        let button = chip
            .last_child()
            .and_downcast::<gtk::Button>()
            .expect("a button");
        assert!(!button.label().unwrap_or_default().is_empty());
        assert_eq!(button.action_name().as_deref(), Some("app.reconnect"));
    }
}
