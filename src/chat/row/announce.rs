//! Accessible label of a message row, worded by `domain::announce`. It goes on the list item when
//! the timeline has one (it takes focus) and on the row otherwise.

use super::*;
use crate::domain::announce::{message_announcement, MessageFacts};

impl ChatRow {
    pub(in crate::chat) fn set_list_item(&self, item: &gtk::ListItem) {
        self.imp().list_item.set(Some(item));
    }

    pub(super) fn refresh_announcement(&self, item: &TimelineItemObject) {
        let words = self.announcement(item);
        if *self.imp().announced.borrow() == words {
            return;
        }
        self.imp().announced.replace(words.clone());
        match self.imp().list_item.upgrade() {
            Some(list_item) => list_item.set_accessible_label(&words),
            None => self.update_property(&[gtk::accessible::Property::Label(&words)]),
        }
    }

    fn announcement(&self, item: &TimelineItemObject) -> String {
        let own = self.imp().own_user_id.borrow().clone();
        let (sender, time) = (item.sender(), item.timestamp());
        let body = item.with_action(&crate::models::strip_plain_quotes(&item.body()).0);
        let reply = reply_words(&item.reply_quote());
        let affordance =
            send_status_affordance(item.send_status(), item.send_stalled(), item.aux_send());
        let failure = send_failure_line(&affordance, item.send_failure()).unwrap_or_default();
        let reactions = item.reactions();
        let receipts = item.read_receipts().iter().filter(|id| **id != own).count();
        let trust = item.trust().words();
        message_announcement(&MessageFacts {
            sender: &sender,
            own: item.is_own(),
            notice: item.is_notice(),
            time: &time,
            reply: &reply,
            body: &body,
            edited: item.edited(),
            mention: item.highlighted(),
            failure: &failure,
            reactions: reactions
                .iter()
                .map(|(key, senders)| (key.as_str(), senders.len(), senders.contains(&own)))
                .collect(),
            receipts,
            trust: trust.as_deref(),
        })
    }
}

// Returns the plain text of `quote`, which is Pango markup shaped "↩ sender: preview".
fn reply_words(quote: &str) -> String {
    if quote.is_empty() {
        return String::new();
    }
    let text = gtk::pango::parse_markup(quote, '\0')
        .map(|(_, text, _)| text.to_string())
        .unwrap_or_default();
    text.trim_start_matches('↩').trim().to_owned()
}
