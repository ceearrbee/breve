//! Reply state of the composer, with the target's banner and its tint in the timeline.
//! Text and every other kind of send carry the reply.

use adw::subclass::prelude::*;
use gtk::prelude::*;
use matrix_sdk::ruma::OwnedEventId;

use super::ChatView;
use crate::domain::space_color::{sender_color_index, SENDER_COLOR_CLASSES};
use crate::matrix::{ReplyBody, TimelineCommand};
use crate::models::TimelineItemObject;

/// With a `reply` it sends a reply, and `mention` notifies the sender of the message it answers.
pub(super) fn message_command(
    body: ReplyBody,
    reply: Option<OwnedEventId>,
    mention: bool,
) -> TimelineCommand {
    match (reply, body) {
        (Some(id), body) => TimelineCommand::Reply(id, body, mention),
        (None, ReplyBody::Markdown(text)) => TimelineCommand::Send(text),
        (None, ReplyBody::Emote(text)) => TimelineCommand::Emote(text),
        (None, ReplyBody::Plain(text)) => TimelineCommand::SendPlain(text),
        (None, ReplyBody::Html { plain, html, emote }) => {
            TimelineCommand::SendHtml { plain, html, emote }
        }
    }
}

/// Words before the name in the banner. Without a loaded sender it names the message.
pub(super) fn reply_banner(sender_known: bool) -> String {
    if sender_known {
        gettextrs::gettext("Replying to")
    } else {
        gettextrs::gettext("Replying to message")
    }
}

/// First line with text of the replied-to body, without Markdown marks.
pub(super) fn reply_preview(body: &str) -> String {
    body.lines()
        .map(crate::matrix::markdown_to_plain)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
}

impl ChatView {
    /// The typed text stays and an edit in progress ends, after asking if the edit has changes.
    pub(crate) fn enter_reply(&self, id: OwnedEventId) {
        self.after_leaving_edit(move |view| view.start_reply(id.clone()));
    }

    fn start_reply(&self, id: OwnedEventId) {
        let imp = self.imp();
        self.end_edit();
        imp.reply_mention_toggle.set_active(true);
        let target = self.loaded_event(id.as_str()).map(|(_, item)| item);
        imp.composer.replying.replace(Some(id));
        self.show_reply_banner(target.as_ref());
        self.mark_reply_target(target);
        imp.editing_banner.set_reveal_child(true);
        imp.message_entry.grab_focus();
    }

    pub(crate) fn take_reply(&self) -> Option<OwnedEventId> {
        let id = self.imp().composer.replying.take()?;
        self.imp().editing_banner.set_reveal_child(false);
        self.mark_reply_target(None);
        Some(id)
    }

    /// Ends the reply with no send: Cancel, Escape or an edit.
    pub(super) fn drop_reply(&self) {
        self.imp().composer.replying.replace(None);
        self.mark_reply_target(None);
    }

    /// Re-finds the target after a reset creates new items or an older page brings it in.
    pub(super) fn follow_reply_target(&self) {
        let Some(id) = self.imp().composer.replying.borrow().clone() else {
            return;
        };
        let marked = self
            .imp()
            .composer
            .reply_target
            .borrow()
            .as_ref()
            .and_then(glib::WeakRef::upgrade)
            .is_some_and(|item| item.has_event_id(id.as_str()));
        if marked {
            return;
        }
        if let Some((_, item)) = self.loaded_event(id.as_str()) {
            self.show_reply_banner(Some(&item));
            self.mark_reply_target(Some(item));
        }
    }

    fn mark_reply_target(&self, item: Option<TimelineItemObject>) {
        let old = self
            .imp()
            .composer
            .reply_target
            .replace(item.as_ref().map(ObjectExt::downgrade));
        if let Some(old) = old.and_then(|old| old.upgrade()) {
            old.set_reply_target(false);
        }
        if let Some(item) = item {
            item.set_reply_target(true);
        }
    }

    /// Fills the banner from `item`. With no loaded item it names the message only.
    pub(super) fn show_reply_banner(&self, item: Option<&TimelineItemObject>) {
        let imp = self.imp();
        let sender = item
            .map(TimelineItemObject::sender)
            .filter(|name| !name.is_empty());
        imp.compose_banner_label
            .set_label(&reply_banner(sender.is_some()));
        let name = &imp.reply_banner_name;
        for class in SENDER_COLOR_CLASSES.iter().chain(&["own"]) {
            name.remove_css_class(class);
        }
        if let (Some(sender), Some(item)) = (&sender, item) {
            name.set_label(sender);
            name.add_css_class(if item.is_own() {
                "own"
            } else {
                SENDER_COLOR_CLASSES[sender_color_index(&identity_key(item))]
            });
        }
        // An action names its sender in its own line ("* Ana waves"), so no name stands
        // before it. A pin does the same.
        let action = item.is_some_and(TimelineItemObject::is_emote);
        name.set_visible(sender.is_some() && !action);
        let preview = item
            .map(|item| item.with_action(&reply_preview(&item.body())))
            .unwrap_or_default();
        imp.reply_banner_preview.set_label(&preview);
        imp.reply_banner_preview.set_visible(!preview.is_empty());
        let picture = item.and_then(TimelineItemObject::media_image);
        imp.reply_banner_thumb.set_paintable(picture.as_ref());
        imp.reply_banner_thumb.set_visible(picture.is_some());
        // The SDK adds no mention of yourself.
        imp.reply_mention_toggle
            .set_visible(!item.is_some_and(TimelineItemObject::is_own));
    }

    pub(super) fn show_edit_banner(&self) {
        let imp = self.imp();
        imp.compose_banner_label
            .set_label(&gettextrs::gettext("Editing message"));
        imp.reply_banner_name.set_visible(false);
        imp.reply_banner_preview.set_visible(false);
        imp.reply_banner_thumb.set_visible(false);
        imp.reply_mention_toggle.set_visible(false);
    }
}

// Color key of a sender: the linked identity if any, else the user ID.
fn identity_key(item: &TimelineItemObject) -> String {
    let key = item.identity_key();
    if key.is_empty() {
        item.sender_id()
    } else {
        key
    }
}
