//! Lead of an `m.emote` (`/me`) in the body label: "* name " in italics before the text.
//! [`ChatRow::write_body`] is the only writer of that label, so every path adds the lead.

use super::*;
use crate::models::{emote_line, MentionAvatar};

/// Formats `text` for the body label of an action by `action`, plus its mention avatars. `markup`
/// says `text` is Pango markup, and the result is always markup. Avatar offsets shift by the lead's
/// byte length and count from the start of the text Pango parses. An offset that would overflow is
/// dropped. With no `action`, nothing changes. `alone` says the body has no quote or code besides
/// `text`. With no words and `alone` (a bare `/me`) the lead shows. A quote or code block alone
/// gets no lead, and its row hides the label.
pub(super) fn format_action(
    action: Option<&str>,
    text: String,
    markup: bool,
    mention_avatars: Vec<MentionAvatar>,
    alone: bool,
) -> (String, bool, Vec<MentionAvatar>) {
    let Some(sender) = action.filter(|_| alone || !text.is_empty()) else {
        return (text, markup, mention_avatars);
    };
    let body = if markup {
        text
    } else {
        glib::markup_escape_text(&text).to_string()
    };
    let lead = u32::try_from(crate::domain::action::action_lead(sender).len()).unwrap_or(u32::MAX);
    let mention_avatars = mention_avatars
        .into_iter()
        .filter_map(|mention_avatar| {
            Some(MentionAvatar {
                index: mention_avatar.index.checked_add(lead)?,
                ..mention_avatar
            })
        })
        .collect();
    (emote_line(sender, &body), true, mention_avatars)
}

impl ChatRow {
    /// Writes `text` to the body label and places the mention avatars. Returns the label text.
    /// `revealed` picks the markup with spoilers shown. `markup` and `alone` are as in
    /// `format_action`.
    pub(super) fn write_body(
        &self,
        item: &TimelineItemObject,
        text: String,
        markup: bool,
        revealed: bool,
        alone: bool,
    ) -> String {
        let imp = self.imp();
        let mention_avatars = if markup {
            item.rendered_avatars(revealed)
        } else {
            Vec::new()
        };
        let action = item.is_emote().then(|| item.sender());
        let (text, markup, mention_avatars) =
            format_action(action.as_deref(), text, markup, mention_avatars, alone);
        if markup {
            // `set_markup` sets the label and `use-markup` together; `use-markup` alone would parse
            // the plain body of a recycled row as markup.
            imp.body_label.set_markup(&text);
        } else {
            imp.body_label.set_use_markup(false);
            imp.body_label.set_label(&text);
        }
        self.place_mention_avatars(mention_avatars);
        text
    }
}

#[cfg(test)]
mod tests {
    use super::format_action;
    use crate::models::MentionAvatar;

    fn parsed(markup: &str) -> String {
        gtk::pango::parse_markup(markup, '\0')
            .expect("valid markup")
            .1
            .to_string()
    }

    fn mention_avatar(index: u32) -> MentionAvatar {
        MentionAvatar {
            index,
            user_id: "@bob:example.org".to_owned(),
        }
    }

    #[test]
    fn avatar_moves_past_lead() {
        let (text, markup, mention_avatars) = format_action(
            Some("Ana"),
            "waves at \u{202F}Bob".to_owned(),
            true,
            vec![mention_avatar(9)],
            false,
        );
        assert!(markup);
        assert_eq!(
            mention_avatars,
            vec![mention_avatar(9 + 6)],
            "\"* Ana \" is six bytes"
        );
        let read = parsed(&text);
        let at = usize::try_from(mention_avatars[0].index).expect("an offset");
        assert_eq!(
            read.get(at..).and_then(|rest| rest.chars().next()),
            Some('\u{202F}')
        );
    }

    #[test]
    fn lead_counts_text_not_markup() {
        let (text, _, mention_avatars) = format_action(
            Some("Zoë <&>"),
            "<b>hi</b> \u{202F}Bob".to_owned(),
            true,
            vec![mention_avatar(3)],
            false,
        );
        assert_eq!(
            text,
            "<i>* Zo\u{eb} &lt;&amp;&gt; <b>hi</b> \u{202F}Bob</i>"
        );
        let read = parsed(&text);
        let at = usize::try_from(mention_avatars[0].index).expect("an offset");
        assert_eq!(
            read.get(at..).and_then(|rest| rest.chars().next()),
            Some('\u{202F}')
        );
        assert_eq!(read, "* Zo\u{eb} <&> hi \u{202F}Bob");
    }

    #[test]
    fn avatars_move_by_same_length() {
        let (text, _, mention_avatars) = format_action(
            Some("Ed"),
            "\u{202F}A \u{202F}B".to_owned(),
            true,
            vec![mention_avatar(0), mention_avatar(5)],
            false,
        );
        assert_eq!(
            mention_avatars,
            vec![mention_avatar(5), mention_avatar(10)],
            "\"* Ed \" is five bytes"
        );
        let read = parsed(&text);
        for mark in &mention_avatars {
            let at = usize::try_from(mark.index).expect("an offset");
            assert_eq!(
                read.get(at..).and_then(|rest| rest.chars().next()),
                Some('\u{202F}')
            );
        }
    }

    #[test]
    fn plain_body_is_escaped() {
        let (text, markup, mention_avatars) = format_action(
            Some("A&B"),
            "x < y & z".to_owned(),
            false,
            Vec::new(),
            false,
        );
        assert!(markup);
        assert_eq!(text, "<i>* A&amp;B x &lt; y &amp; z</i>");
        assert!(mention_avatars.is_empty());
        assert_eq!(parsed(&text), "* A&B x < y & z");
    }

    #[test]
    fn message_without_action_is_unchanged() {
        let (text, markup, mention_avatars) = format_action(
            None,
            "hi \u{202F}Bob".to_owned(),
            true,
            vec![mention_avatar(3)],
            false,
        );
        assert_eq!(text, "hi \u{202F}Bob");
        assert!(markup);
        assert_eq!(mention_avatars, vec![mention_avatar(3)]);
    }

    #[test]
    fn quote_code_action_no_lead() {
        let (text, markup, mention_avatars) =
            format_action(Some("Ana"), String::new(), false, Vec::new(), false);
        assert!(text.is_empty());
        assert!(!markup);
        assert!(mention_avatars.is_empty());
    }

    #[test]
    fn empty_action_alone_shows_lead() {
        let (text, markup, mention_avatars) =
            format_action(Some("Ana"), String::new(), false, Vec::new(), true);
        assert!(markup);
        assert_eq!(text, "<i>* Ana </i>");
        assert_eq!(parsed(&text), "* Ana ");
        assert!(mention_avatars.is_empty());
    }

    #[test]
    fn empty_message_shows_no_lead() {
        let (text, markup, _) = format_action(None, String::new(), false, Vec::new(), true);
        assert!(text.is_empty());
        assert!(!markup);
    }

    #[test]
    fn immovable_avatar_dropped() {
        let (_, _, mention_avatars) = format_action(
            Some("Ana"),
            "\u{202F}x".to_owned(),
            true,
            vec![mention_avatar(u32::MAX), mention_avatar(0)],
            false,
        );
        assert_eq!(mention_avatars, vec![mention_avatar(6)]);
    }
}
