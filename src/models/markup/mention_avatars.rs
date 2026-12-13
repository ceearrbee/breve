//! Avatars beside mentions. [`place_mention_avatars`] turns the renderer's sentinel marks into
//! non-breaking spaces and returns their byte offsets. The row draws an avatar over each space.

use gtk::pango;

pub(super) const SENTINEL: char = '\u{FFFC}';
/// Each avatar is a GTK widget and a profile request, and a message can hold a thousand mentions.
pub(crate) const MAX_AVATARS: usize = 8;
// Narrow no-break space. Same UTF-8 length as the mark. Byte offsets stay valid.
const SPACE: &str = "\u{202F}";

/// Byte offset of the avatar's space in the label text, and the user it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MentionAvatar {
    pub(crate) index: u32,
    pub(crate) user_id: String,
}

/// Offsets are byte positions in the text Pango parses out of the markup, in order.
pub(super) fn place_mention_avatars(markup: &str) -> (String, Vec<u32>) {
    if !markup.contains(SENTINEL) {
        return (markup.to_owned(), Vec::new());
    }
    let offsets = pango::parse_markup(&without_links(markup), '\0')
        .map(|(_, text, _)| {
            text.match_indices(SENTINEL)
                .filter_map(|(at, _)| u32::try_from(at).ok())
                .collect()
        })
        .unwrap_or_default();
    (markup.replace(SENTINEL, SPACE), offsets)
}

/// Strips `<a>` tags. GTK handles a label's links itself, and Pango has no such tag. Tags hold
/// no text, which keeps offsets valid. Text escapes `<`, so a `<` always starts a tag.
pub(super) fn without_links(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tag = &rest[at..];
        let end = tag.find('>').map_or(tag.len(), |end| end + 1);
        let link = tag.starts_with("</a>") || tag.starts_with("<a ") || tag.starts_with("<a>");
        if !link {
            out.push_str(&tag[..end]);
        }
        rest = &tag[end..];
    }
    out.push_str(rest);
    out
}

/// One avatar per entry of `users`, in order. If the counts don't match, there are no avatars
/// and every mark is removed.
pub(super) fn mention_avatars_of(markup: &str, users: Vec<String>) -> (String, Vec<MentionAvatar>) {
    let (markup, offsets) = place_mention_avatars(markup);
    if offsets.len() != users.len() {
        return (markup, Vec::new());
    }
    let mention_avatars = offsets
        .into_iter()
        .zip(users)
        .map(|(index, user_id)| MentionAvatar { index, user_id })
        .collect();
    (markup, mention_avatars)
}

#[cfg(test)]
mod tests {
    use super::{mention_avatars_of, place_mention_avatars, SENTINEL};

    fn marked(markup: &str) -> String {
        markup.replace('#', &SENTINEL.to_string())
    }

    #[test]
    fn mark_becomes_space_at_offset() {
        let (markup, offsets) =
            place_mention_avatars(&marked(r#"hi <a href="x">#<b>@Ana</b></a>!"#));
        assert_eq!(markup, "hi <a href=\"x\">\u{202F}<b>@Ana</b></a>!");
        assert_eq!(offsets, [3]);
    }

    #[test]
    fn without_links_drops_link_tags() {
        assert_eq!(
            super::without_links(r#"<a href="x" title="@a">x <b>y</b></a> <i>z</i>"#),
            "x <b>y</b> <i>z</i>"
        );
    }

    #[test]
    fn entity_counts_as_its_character() {
        let (_, offsets) = place_mention_avatars(&marked("a &amp; b #x #y"));
        assert_eq!(offsets, [6, 11]);
    }

    #[test]
    fn unmarked_markup_unchanged() {
        assert_eq!(
            place_mention_avatars("<b>plain</b>"),
            ("<b>plain</b>".to_owned(), Vec::new())
        );
    }

    #[test]
    fn avatars_name_people_in_order() {
        let (_, mention_avatars) = mention_avatars_of(
            &marked("#a #b"),
            vec![
                "@alice:example.org".to_owned(),
                "@bob:example.org".to_owned(),
            ],
        );
        let people: Vec<_> = mention_avatars
            .iter()
            .map(|mention_avatar| mention_avatar.user_id.as_str())
            .collect();
        assert_eq!(people, ["@alice:example.org", "@bob:example.org"]);
        assert_eq!(mention_avatars[1].index, 5);
        let (markup, none) = mention_avatars_of(&marked("#a"), Vec::new());
        assert!(none.is_empty(), "mismatched count, no avatars");
        assert!(!markup.contains(SENTINEL), "and the marks go");
    }

    #[test]
    fn only_body_mentions_get_avatars() {
        use crate::models::markup::{html_to_body, html_to_pango};
        let html = r#"hi <a href="https://matrix.to/#/@bob:example.org">Bob</a>"#;
        let body = html_to_body(html, false);
        assert_eq!(body.mention_avatars.len(), 1);
        assert_eq!(body.mention_avatars[0].user_id, "@bob:example.org");
        assert!(body.markup.contains('\u{202F}'), "{}", body.markup);
        let topic = html_to_pango(html);
        assert!(!topic.contains(['\u{FFFC}', '\u{202F}']), "{topic}");
        let quoted = html_to_body(&format!("<blockquote>{html}</blockquote>"), false);
        assert!(quoted.mention_avatars.is_empty());
        assert!(!quoted.quote.contains(['\u{FFFC}', '\u{202F}']));
    }

    #[test]
    fn only_first_mentions_get_avatars() {
        use crate::models::markup::html_to_body;
        use std::fmt::Write;
        let mut html = String::new();
        for n in 0..1000 {
            write!(
                html,
                r#"<a href="https://matrix.to/#/@u{n}:hs{n}">u{n}</a> "#
            )
            .unwrap();
        }
        let body = html_to_body(&html, false);
        assert_eq!(body.mention_avatars.len(), super::MAX_AVATARS);
        assert_eq!(body.mention_avatars[0].user_id, "@u0:hs0");
        assert_eq!(body.markup.matches('\u{202F}').count(), super::MAX_AVATARS);
        assert!(!body.markup.contains(SENTINEL));
    }
}
