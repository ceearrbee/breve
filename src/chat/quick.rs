//! Composer shortcuts. `s/old/new` replaces the first `old` in your last message. `+:shortcode:` or
//! `+emoji` reacts to the last message. A repeat keeps the reaction. [`quick_action`] parses them.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatView;
use crate::models::{ItemKind, TimelineItemObject};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Quick {
    Replace { old: String, new: String },
    React(String),
}

/// `None` for an ordinary message.
pub(super) fn quick_action(text: &str) -> Option<Quick> {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix("s/") {
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (old, new) = rest.split_once('/')?;
        if old.is_empty() || new.contains('/') || text.contains('\n') {
            return None;
        }
        return Some(Quick::Replace {
            old: old.to_owned(),
            new: new.to_owned(),
        });
    }
    let rest = text.strip_prefix('+')?;
    if let Some(code) = rest
        .strip_prefix(':')
        .and_then(|code| code.strip_suffix(':'))
    {
        return emojis::get_by_shortcode(code).map(|emoji| Quick::React(emoji.as_str().to_owned()));
    }
    emojis::get(rest).map(|emoji| Quick::React(emoji.as_str().to_owned()))
}

// The message `s/old/new` changes: your newest, which must be editable. Older ones never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditTarget {
    At(usize),
    // The newest own message can't be edited, such as an image or a poll.
    NotEditable,
    None,
}

// Rows are passed newest first as `(own, editable)`.
fn edit_target(rows: impl IntoIterator<Item = (bool, bool)>) -> EditTarget {
    rows.into_iter()
        .enumerate()
        .find(|(_, (own, _))| *own)
        .map_or(EditTarget::None, |(at, (_, editable))| {
            if editable {
                EditTarget::At(at)
            } else {
                EditTarget::NotEditable
            }
        })
}

impl ChatView {
    /// `false` if it did nothing, and the toast says why.
    pub(super) fn run_quick(&self, quick: Quick, text: &str) -> bool {
        match quick {
            Quick::Replace { old, new } => self.quick_replace(&old, &new, text),
            Quick::React(emoji) => {
                let Some(item) = self.newest_messages().next() else {
                    self.toast(&gettextrs::gettext("No message to react to"));
                    return false;
                };
                let Some(id) = item.identifier() else {
                    return false;
                };
                // A short form only adds, so a second `+emoji` keeps the reaction.
                if self.reacted_with(&item, &emoji) {
                    self.toast(&gettextrs::gettext(
                        "You already reacted to the last message with this",
                    ));
                    return true;
                }
                self.handle_row_action(super::RowAction::ToggleReaction(id, emoji));
                true
            }
        }
    }

    // When the replace can't apply, the toast offers to send `text` as a message.
    fn quick_replace(&self, old: &str, new: &str, text: &str) -> bool {
        let items: Vec<TimelineItemObject> = self.newest_messages().collect();
        let why = match edit_target(items.iter().map(|item| (item.is_own(), item.can_edit()))) {
            EditTarget::At(at) => {
                let item = &items[at];
                let current = item.edit_text();
                match item.identifier() {
                    Some(id) if current.contains(old) => {
                        self.send_command(crate::matrix::TimelineCommand::Edit(
                            id,
                            current.replacen(old, new, 1),
                        ));
                        return true;
                    }
                    _ => gettextrs::gettext("Your last message doesn't contain that text"),
                }
            }
            EditTarget::NotEditable => gettextrs::gettext("You can't change your last message"),
            EditTarget::None => gettextrs::gettext("No message to edit"),
        };
        self.offer_as_message(&why, text);
        false
    }

    fn offer_as_message(&self, why: &str, text: &str) {
        let toast = crate::support::widgets::plain_toast(why);
        toast.set_button_label(Some(&gettextrs::gettext("Send as Message")));
        let text = text.to_owned();
        toast.connect_button_clicked(weak!(self as view, move |_| view.send_literal(&text)));
        self.imp().toasts.add_toast(toast);
    }

    // Sends `text` as an ordinary message. The composer empties if it still contains that text.
    fn send_literal(&self, text: &str) {
        if !self.timeline_open() {
            self.toast_not_open();
            return;
        }
        self.send_command(super::reply::message_command(
            crate::matrix::ReplyBody::Markdown(text.to_owned()),
            None,
            false,
        ));
        if self.composer_text().trim() == text.trim() {
            self.set_composer_text("");
        }
        super::composer::after_send();
        self.scroll_to_bottom();
    }

    fn reacted_with(&self, item: &TimelineItemObject, emoji: &str) -> bool {
        let Some(own) = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .and_then(crate::models::RoomObject::room)
            .map(|room| room.own_user_id().to_string())
        else {
            return false;
        };
        item.reactions()
            .iter()
            .any(|(key, senders)| key == emoji && senders.contains(&own))
    }

    fn newest_messages(&self) -> impl Iterator<Item = TimelineItemObject> {
        let filtered = self.imp().filtered.get().cloned();
        let count = filtered
            .as_ref()
            .map_or(0, gtk::prelude::ListModelExt::n_items);
        (0..count).rev().filter_map(move |i| {
            let item = filtered
                .as_ref()?
                .item(i)
                .and_downcast::<TimelineItemObject>()?;
            (item.kind() == ItemKind::Message).then_some(item)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{edit_target, quick_action, EditTarget, Quick};

    #[test]
    fn edit_target_is_newest_message() {
        // Newest first: another user's message, then your own.
        assert_eq!(
            edit_target([(false, false), (true, true)]),
            EditTarget::At(1)
        );
        // Your newest is an image, so the older text of yours doesn't change.
        assert_eq!(
            edit_target([(true, false), (true, true)]),
            EditTarget::NotEditable
        );
        assert_eq!(edit_target([(false, false)]), EditTarget::None);
        assert_eq!(edit_target([]), EditTarget::None);
    }

    #[test]
    fn substitution_names_old_new_words() {
        assert_eq!(
            quick_action("s/teh/the"), // spellchecker:disable-line
            Some(Quick::Replace {
                old: "teh".to_owned(), // spellchecker:disable-line
                new: "the".to_owned()
            })
        );
        assert_eq!(
            quick_action("s/a b/c/"),
            Some(Quick::Replace {
                old: "a b".to_owned(),
                new: "c".to_owned()
            })
        );
        assert_eq!(quick_action("s//x"), None, "nothing to find");
        assert_eq!(quick_action("s/a/b/c"), None, "extra slash");
        assert_eq!(quick_action("so/what"), None);
    }

    #[test]
    fn plus_emoji_reacts_else_message() {
        assert_eq!(
            quick_action("+:thumbsup:"),
            Some(Quick::React("👍".to_owned()))
        );
        assert_eq!(quick_action("+👍"), Some(Quick::React("👍".to_owned())));
        assert_eq!(quick_action("+1"), None, "a +1 is a message");
        assert_eq!(quick_action("+:nosuchcode:"), None);
        assert_eq!(quick_action("+ great"), None);
        assert_eq!(quick_action("hello"), None);
    }
}
