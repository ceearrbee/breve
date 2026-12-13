use gtk::subclass::prelude::*;

use crate::matrix::RoomFile;

impl super::TimelineItemObject {
    /// `None` for a message with no file. A local echo has no event ID.
    pub(crate) fn room_file(&self) -> Option<RoomFile> {
        let item = self.imp().item.borrow();
        let event = item.as_ref()?.as_event()?;
        let event_id = event.event_id().map(ToString::to_string);
        let sender_id = event.sender().as_str();
        let timestamp_ms = u64::from(event.timestamp().0);
        let content = event.content();
        let mut file = match content.as_sticker() {
            Some(sticker) => {
                crate::matrix::sticker_file(event_id, sender_id, timestamp_ms, sticker.content())
            }
            None => crate::matrix::message_file(
                event_id,
                sender_id,
                timestamp_ms,
                content.as_message()?.msgtype(),
            )?,
        };
        let shown = self.imp().sender.borrow().trim().to_owned();
        if !shown.is_empty() {
            file.sender = shown;
        }
        Some(file)
    }
}
