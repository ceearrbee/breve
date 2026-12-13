//! Start row of an upgraded room. It shows the View Older Messages button, or the upgrade divider
//! once the earlier room is shown above, and gates actions from the earlier room's rows.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatRow;
use crate::chat::RowAction;

/// Only read-only actions pass. The view sends the other actions to the new room.
pub(super) fn passes_from_earlier(action: &RowAction) -> bool {
    matches!(
        action,
        RowAction::Quote(..)
            | RowAction::ShowInfo(_)
            | RowAction::MediaLoaded
            | RowAction::ToggleRoomEvents(_)
            | RowAction::OpenEarlierRoom(_)
    )
}

impl ChatRow {
    /// Shows the button on the start row of an upgraded room and hides it elsewhere. Rows are
    /// recycled, so every call sets both states.
    pub(super) fn sync_earlier_link(&self, is_start: bool) {
        use crate::domain::earlier_room::{start_mark, StartMark};
        let imp = self.imp();
        let has_predecessor = is_start
            && imp
                .room
                .borrow()
                .as_ref()
                .is_some_and(|room| room.predecessor_room().is_some());
        let joined_above = imp
            .bound_item
            .borrow()
            .as_ref()
            .is_some_and(crate::models::TimelineItemObject::upgrade_divider);
        if start_mark(is_start, joined_above, has_predecessor) != StartMark::OlderButton {
            if let Some(link) = imp.earlier_link.borrow().as_ref() {
                link.set_visible(false);
            }
            return;
        }
        let built = imp.earlier_link.borrow().clone();
        let link = built.unwrap_or_else(|| self.build_earlier_link());
        link.set_visible(true);
    }

    fn build_earlier_link(&self) -> gtk::Button {
        let imp = self.imp();
        let link = gtk::Button::builder()
            .label(gettextrs::gettext("View Older Messages"))
            .halign(gtk::Align::Start)
            .css_classes(["link", "caption"])
            .build();
        link.set_tooltip_text(Some(&gettextrs::gettext(
            "The messages from before the upgrade are in the earlier room",
        )));
        link.connect_clicked(weak!(self as row, move |_| {
            let room = row.imp().room.borrow().clone();
            if let Some(room) = room {
                row.fire(RowAction::OpenEarlierRoom(room));
            }
        }));
        if let Some(column) = imp.divider_label.parent().and_downcast::<gtk::Box>() {
            column.insert_child_after(&link, Some(&*imp.divider_label));
        }
        imp.earlier_link.replace(Some(link.clone()));
        link
    }
}

#[cfg(test)]
mod tests {
    use crate::chat::RowAction;
    use matrix_sdk_ui::timeline::TimelineEventItemId;

    #[test]
    fn earlier_row_only_read_actions() {
        let id =
            || TimelineEventItemId::EventId(matrix_sdk::ruma::owned_event_id!("$old:example.org"));
        for passes in [
            RowAction::Quote("Ann".into(), "text".into()),
            RowAction::ShowInfo("{}".into()),
            RowAction::MediaLoaded,
            RowAction::ToggleRoomEvents("key".into()),
        ] {
            assert!(super::passes_from_earlier(&passes), "{passes:?}");
        }
        for refused in [
            RowAction::ToggleReaction(id(), "👍".into()),
            RowAction::Edit(id(), "new".into()),
            RowAction::Redact(id(), true),
            RowAction::Reply("$old:example.org".into()),
            RowAction::OpenThread("$old:example.org".into()),
            RowAction::RetryDecryption("session".into()),
            RowAction::Vote("$poll:example.org".into(), vec!["a".into()], true),
            RowAction::EndPoll("$poll:example.org".into(), true),
            RowAction::Pin("$old:example.org".into()),
            RowAction::MarkUnreadFrom("$old:example.org".into()),
            RowAction::Report("$old:example.org".into()),
            RowAction::Forward("$old:example.org".into(), false),
            RowAction::JumpToEvent("$old:example.org".into()),
            RowAction::EditHistory("$old:example.org".into()),
        ] {
            assert!(!super::passes_from_earlier(&refused), "{refused:?}");
        }
    }
}
