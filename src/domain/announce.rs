//! Builds the line a screen reader reads for a timeline message or a buddy list row. Rows show
//! the same facts as icons, colors and badges.

use gettextrs::gettext;

use crate::support::i18n::ngettext;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools)]
pub(crate) struct MessageFacts<'a> {
    pub(crate) sender: &'a str,
    pub(crate) own: bool,
    /// An `m.notice` (bot or homeserver).
    pub(crate) notice: bool,
    pub(crate) time: &'a str,
    /// Plain-text quote of the message replied to, or empty if there is none.
    pub(crate) reply: &'a str,
    pub(crate) body: &'a str,
    pub(crate) edited: bool,
    pub(crate) mention: bool,
    /// Error text of a failed send, or empty if there is none.
    pub(crate) failure: &'a str,
    /// (key, count, true if the user sent this reaction).
    pub(crate) reactions: Vec<(&'a str, usize, bool)>,
    pub(crate) receipts: usize,
    pub(crate) trust: Option<&'a str>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct RoomFacts<'a> {
    pub(crate) name: &'a str,
    pub(crate) unread: u32,
    pub(crate) mentions: u32,
    pub(crate) marked_unread: bool,
    pub(crate) muted: bool,
    /// Latest message with its sender, or empty if there is none.
    pub(crate) preview: &'a str,
    /// Number of users in a call in the room.
    pub(crate) call_count: u32,
    /// Call status of the other user in a DM, or empty if there is none.
    pub(crate) partner_call: &'a str,
    /// Number of other users typing in the room.
    pub(crate) typists: u32,
}

// Maximum body length in the line. The row's own label shows the whole message, and every
// bind sends this line to the screen reader.
const BODY_CHARS: usize = 1000;

// A reaction key can be any text, so this caps its length.
const KEY_CHARS: usize = 16;

const REACTION_KEYS: usize = 20;

const QUOTE_CHARS: usize = 200;

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// Joins the non-empty parts, adding a full stop after each part that lacks one.
pub(crate) fn sentences(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .map(|part| part.trim().trim_end_matches('.').to_owned())
        .filter(|part| !part.is_empty())
        .map(|part| {
            if part.ends_with(['?', '!', '…']) {
                part
            } else {
                format!("{part}.")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn message_announcement(facts: &MessageFacts<'_>) -> String {
    let you = gettext("You");
    let sender = if facts.own {
        you.as_str()
    } else {
        facts.sender
    };
    let mut parts = vec![[sender, facts.time]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")];
    if facts.notice {
        parts.push(gettext("Notice"));
    }
    if !facts.reply.is_empty() {
        parts.push(gettext("Reply to {quote}").replace("{quote}", &cut(facts.reply, QUOTE_CHARS)));
    }
    parts.push(cut(facts.body, BODY_CHARS));
    if facts.edited {
        parts.push(gettext("Edited"));
    }
    if facts.mention {
        parts.push(gettext("Mentions you"));
    }
    parts.push(facts.failure.to_owned());
    if !facts.reactions.is_empty() {
        let mut chips = facts
            .reactions
            .iter()
            .take(REACTION_KEYS)
            .map(|(key, count, mine)| {
                let chip = format!("{} {count}", cut(key, KEY_CHARS));
                if *mine {
                    gettext("{reaction} with yours").replace("{reaction}", &chip)
                } else {
                    chip
                }
            })
            .collect::<Vec<_>>();
        let rest = facts.reactions.len().saturating_sub(REACTION_KEYS);
        if rest > 0 {
            chips.push(
                ngettext("and {n} more reaction", "and {n} more reactions", rest)
                    .replace("{n}", &rest.to_string()),
            );
        }
        let list = chips.join(", ");
        parts.push(gettext("Reactions: {list}").replace("{list}", &list));
    }
    if facts.receipts > 0 {
        parts.push(
            ngettext("Seen by {n} person", "Seen by {n} people", facts.receipts)
                .replace("{n}", &facts.receipts.to_string()),
        );
    }
    if let Some(trust) = facts.trust {
        parts.push(trust.to_owned());
    }
    sentences(parts)
}

pub(crate) fn room_announcement(facts: &RoomFacts<'_>) -> String {
    let mut parts = vec![facts.name.to_owned()];
    if facts.unread > 0 {
        parts.push(
            ngettext("{n} unread message", "{n} unread messages", facts.unread)
                .replace("{n}", &facts.unread.to_string()),
        );
    } else if facts.marked_unread {
        parts.push(gettext("Marked as unread"));
    }
    if facts.mentions > 0 {
        parts.push(
            ngettext("{n} mention", "{n} mentions", facts.mentions)
                .replace("{n}", &facts.mentions.to_string()),
        );
    }
    if facts.muted {
        parts.push(gettext("Muted"));
    }
    if facts.call_count > 0 {
        parts.push(
            ngettext(
                "{n} person is in a call",
                "{n} people are in a call",
                facts.call_count,
            )
            .replace("{n}", &facts.call_count.to_string()),
        );
    } else if !facts.partner_call.is_empty() {
        parts.push(facts.partner_call.to_owned());
    }
    if facts.typists > 0 {
        parts.push(
            ngettext(
                "{n} person is typing",
                "{n} people are typing",
                facts.typists,
            )
            .replace("{n}", &facts.typists.to_string()),
        );
    }
    parts.push(facts.preview.to_owned());
    sentences(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_reaction_list_is_cut() {
        let keys: Vec<String> = (0..500).map(|n| format!("k{n}")).collect();
        let facts = MessageFacts {
            body: "x",
            reactions: keys.iter().map(|k| (k.as_str(), 1, false)).collect(),
            ..MessageFacts::default()
        };
        let line = message_announcement(&facts);
        assert!(line.contains("k19 1"), "{line}");
        assert!(!line.contains("k20 1"), "{line}");
        assert!(line.contains("and 480 more reactions"), "{line}");
        assert!(line.chars().count() < 600);
        let facts = MessageFacts {
            reactions: keys
                .iter()
                .take(21)
                .map(|k| (k.as_str(), 1, false))
                .collect(),
            ..facts
        };
        let line = message_announcement(&facts);
        assert!(line.contains("and 1 more reaction"), "{line}");
        assert!(!line.contains("and 1 more reactions"), "{line}");
    }

    #[test]
    fn long_body_cut_short_kept() {
        let long = "word ".repeat(20_000);
        let facts = MessageFacts {
            sender: "Ana",
            body: &long,
            reactions: vec![(&long, 2, false), ("👍", 1, false)],
            ..MessageFacts::default()
        };
        let line = message_announcement(&facts);
        assert!(
            line.chars().count() < 1200,
            "{} characters",
            line.chars().count()
        );
        assert!(line.contains("…"));
        assert!(line.contains("👍 1"));

        let edge = "é".repeat(BODY_CHARS);
        let facts = MessageFacts {
            body: &edge,
            ..MessageFacts::default()
        };
        assert_eq!(message_announcement(&facts), format!("{edge}."));
    }

    // A notice says so after the sender. A screen reader can't hear the dimming.
    #[test]
    fn notice_is_announced_as_notice() {
        let facts = MessageFacts {
            sender: "Backup Bot",
            time: "03:00",
            body: "Backup done",
            notice: true,
            ..MessageFacts::default()
        };
        assert_eq!(
            message_announcement(&facts),
            "Backup Bot, 03:00. Notice. Backup done."
        );
        let text = MessageFacts {
            notice: false,
            ..facts
        };
        assert_eq!(
            message_announcement(&text),
            "Backup Bot, 03:00. Backup done."
        );
    }

    #[test]
    fn plain_message_sender_time_body() {
        let facts = MessageFacts {
            sender: "Ana",
            time: "10:42",
            body: "Hello",
            ..MessageFacts::default()
        };
        assert_eq!(message_announcement(&facts), "Ana, 10:42. Hello.");
    }

    #[test]
    fn message_reads_every_flag() {
        let facts = MessageFacts {
            sender: "Ana",
            time: "10:42",
            body: "Hello.",
            edited: true,
            mention: true,
            reactions: vec![("👍", 2, true), ("🎉", 1, false)],
            receipts: 3,
            trust: Some("You did not verify the sender"),
            ..MessageFacts::default()
        };
        assert_eq!(
            message_announcement(&facts),
            "Ana, 10:42. Hello. Edited. Mentions you. Reactions: 👍 2 with yours, 🎉 1. \
             Seen by 3 people. You did not verify the sender."
        );
    }

    // A quote that ends in a question mark gets no full stop.
    #[test]
    fn own_failed_reply_names_error() {
        let facts = MessageFacts {
            sender: "Alice",
            own: true,
            time: "10:43",
            reply: "Ana: Lunch?",
            body: "Yes",
            failure: "The message did not send.",
            ..MessageFacts::default()
        };
        assert_eq!(
            message_announcement(&facts),
            "You, 10:43. Reply to Ana: Lunch? Yes. The message did not send."
        );
    }

    #[test]
    fn long_reply_quote_is_cut() {
        let quote = "q".repeat(QUOTE_CHARS * 3);
        let facts = MessageFacts {
            reply: &quote,
            body: "x",
            ..MessageFacts::default()
        };
        let line = message_announcement(&facts);
        assert!(line.chars().count() < QUOTE_CHARS + 40, "{line}");
        assert!(line.contains('…'));
    }

    #[test]
    fn one_receipt_is_singular() {
        let facts = MessageFacts {
            body: "x",
            receipts: 1,
            ..MessageFacts::default()
        };
        assert_eq!(message_announcement(&facts), "x. Seen by 1 person.");
    }

    #[test]
    fn empty_message_reads_empty() {
        assert_eq!(message_announcement(&MessageFacts::default()), "");
        let no_time = MessageFacts {
            sender: "Ana",
            ..MessageFacts::default()
        };
        assert_eq!(message_announcement(&no_time), "Ana.");
    }

    #[test]
    fn quiet_room_reads_name_preview() {
        let facts = RoomFacts {
            name: "Kitchen",
            preview: "Ana: Hello",
            ..RoomFacts::default()
        };
        assert_eq!(room_announcement(&facts), "Kitchen. Ana: Hello.");
    }

    #[test]
    fn busy_room_reads_counts() {
        let facts = RoomFacts {
            name: "Kitchen",
            unread: 3,
            mentions: 1,
            muted: true,
            call_count: 2,
            preview: "Ana: Hello",
            ..RoomFacts::default()
        };
        assert_eq!(
            room_announcement(&facts),
            "Kitchen. 3 unread messages. 1 mention. Muted. 2 people are in a call. Ana: Hello."
        );
    }

    #[test]
    fn marked_unread_with_partner_call() {
        let facts = RoomFacts {
            name: "Ana",
            marked_unread: true,
            partner_call: "In a call",
            ..RoomFacts::default()
        };
        assert_eq!(
            room_announcement(&facts),
            "Ana. Marked as unread. In a call."
        );
    }

    #[test]
    fn unread_count_beats_marked_unread() {
        let facts = RoomFacts {
            name: "Ana",
            unread: 1,
            marked_unread: true,
            ..RoomFacts::default()
        };
        assert_eq!(room_announcement(&facts), "Ana. 1 unread message.");
    }

    #[test]
    fn typing_people_are_announced() {
        let one = RoomFacts {
            name: "Ana",
            typists: 1,
            preview: "Ana: Hello",
            ..RoomFacts::default()
        };
        assert_eq!(
            room_announcement(&one),
            "Ana. 1 person is typing. Ana: Hello."
        );
        let two = RoomFacts {
            name: "Kitchen",
            typists: 2,
            ..RoomFacts::default()
        };
        assert_eq!(room_announcement(&two), "Kitchen. 2 people are typing.");
    }
}
