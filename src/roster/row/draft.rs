//! The Draft mark of a buddy row: the room, or one of its threads, has text that wasn't sent.

use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::RoomRow;

pub(super) fn announced(words: &str, has_draft: bool) -> String {
    if has_draft {
        crate::domain::announce::sentences([
            words.to_owned(),
            gettextrs::gettext("Has an unsent draft"),
        ])
    } else {
        words.to_owned()
    }
}

impl RoomRow {
    pub(super) fn show_draft_mark(&self) {
        let room = self.imp().bound_room.borrow().clone();
        let has = room
            .as_ref()
            .is_some_and(|room| crate::chat::has_draft(&room.room_id()));
        self.imp().draft_mark.set_visible(has);
        if let Some(room) = room {
            self.refresh_announcement(&room);
        }
    }

    fn update_draft_mark(&self) {
        let has = self
            .imp()
            .bound_room
            .borrow()
            .as_ref()
            .is_some_and(|room| crate::chat::has_draft(&room.room_id()));
        if has != self.imp().draft_mark.get_visible() {
            self.show_draft_mark();
        }
    }

    pub(super) fn follow_drafts(&self) {
        use crate::application::{listen, Signal};
        for signal in [Signal::Drafts, Signal::DraftChanged] {
            let row = self.downgrade();
            listen(self, signal, move || {
                // Typing emits this at most every 300 ms. Only a row whose mark changes rebuilds.
                if let Some(row) = row.upgrade() {
                    row.update_draft_mark();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::announced;

    #[test]
    fn draft_adds_note_to_announcement() {
        assert_eq!(announced("Dana, 2 unread", false), "Dana, 2 unread");
        assert!(announced("Dana", true).contains("Has an unsent draft"));
        assert!(announced("Dana", true).starts_with("Dana"));
    }
}
