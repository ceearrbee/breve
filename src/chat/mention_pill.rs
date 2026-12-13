//! A composer mention shows as one pill with the name. The buffer keeps the Markdown link, and an
//! invisible tag hides the brackets and URL. Backspace and Delete remove the whole mention.

use gtk::prelude::*;

use super::helpers::next_stops;

const HIDDEN_TAG: &str = "mention-hidden";
const PILL_TAG: &str = "mention-pill";
const AVATAR_TAG: &str = "mention-avatar";
// Width reserved for an avatar before the font size is known (px). For a user the `[` has no ink
// and holds the avatar (`composer::avatars`) inside the pill's tint.
const AVATAR_SPACE: i32 = 20;
use crate::domain::matrix_uri::MATRIX_TO as MENTION_PREFIX;

/// One mention in the composer text, in character offsets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Mention {
    pub start: i32,
    pub name_start: i32,
    pub name_end: i32,
    /// Just past the closing `)`.
    pub end: i32,
    pub person: bool,
}

/// Replaces each mention with its name, for messages Markdown doesn't process.
pub(super) fn names_only(text: &str) -> String {
    let found = mentions(text);
    if found.is_empty() {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let at = |offset: i32| usize::try_from(offset).unwrap_or(0).min(chars.len());
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for mention in found {
        out.extend(&chars[copied..at(mention.start)]);
        out.extend(&chars[at(mention.name_start)..at(mention.name_end)]);
        copied = at(mention.end);
    }
    out.extend(&chars[copied..]);
    out
}

/// Finds Markdown links to the `matrix.to` URL of a user or room.
pub(super) fn mentions(text: &str) -> Vec<Mention> {
    if !text.contains('[') {
        return Vec::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let prefix: Vec<char> = MENTION_PREFIX.chars().collect();
    // The next `]` and `)` for each index, each cut at a newline. Scanning from every `[` of
    // a long line would cost one pass over the line per `[`.
    let scan = Stops {
        close: next_stops(&chars, &[']', '\n']),
        paren: next_stops(&chars, &[')', '\n']),
    };
    let mut found = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '[' {
            if let Some(mention) = mention_at(&chars, index, &prefix, &scan) {
                index = usize::try_from(mention.end).unwrap_or(chars.len());
                found.push(mention);
                continue;
            }
        }
        index += 1;
    }
    found
}

struct Stops {
    close: Vec<usize>,
    paren: Vec<usize>,
}

fn mention_at(chars: &[char], index: usize, prefix: &[char], scan: &Stops) -> Option<Mention> {
    let close = *scan.close.get(index + 1)?;
    if chars.get(close) != Some(&']') || close == index + 1 || chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let url_start = close + 2;
    if chars.get(url_start..url_start + prefix.len())? != prefix {
        return None;
    }
    let end = *scan.paren.get(url_start)?;
    if chars.get(end) != Some(&')') {
        return None;
    }
    let offset = |i: usize| i32::try_from(i).ok();
    let target = chars.get(url_start + prefix.len()..end)?;
    Some(Mention {
        start: offset(index)?,
        name_start: offset(index + 1)?,
        name_end: offset(close)?,
        end: offset(end + 1)?,
        person: target.first() == Some(&'@') || target.starts_with(&['%', '4', '0']),
    })
}

/// Range of the mention that one key press removes: Backspace just after it, Delete just before it.
/// Backspace after a user's avatar (in the `[`) removes it too. `None` leaves the key alone.
pub(super) fn unit_to_delete(text: &str, cursor: i32, backwards: bool) -> Option<(i32, i32)> {
    mentions(text)
        .into_iter()
        .find(|m| {
            if backwards {
                m.end == cursor || (m.person && m.name_start == cursor)
            } else {
                m.start == cursor
            }
        })
        .map(|m| (m.start, m.end))
}

/// Installs the mention tags on `buffer` (idempotent) and paints it once.
pub(super) fn install(buffer: &gtk::TextBuffer) {
    let table = buffer.tag_table();
    if table.lookup(HIDDEN_TAG).is_none() {
        let hidden = gtk::TextTag::builder()
            .name(HIDDEN_TAG)
            .invisible(true)
            .build();
        table.add(&hidden);
    }
    if table.lookup(PILL_TAG).is_none() {
        let mut accent = crate::appearance::accent_fill();
        accent.set_alpha(0.2);
        let pill = gtk::TextTag::builder()
            .name(PILL_TAG)
            .background_rgba(&accent)
            .weight(600)
            .build();
        table.add(&pill);
    }
    if table.lookup(AVATAR_TAG).is_none() {
        let mention_avatar = gtk::TextTag::builder()
            .name(AVATAR_TAG)
            .foreground_rgba(&gtk::gdk::RGBA::TRANSPARENT)
            .letter_spacing(AVATAR_SPACE * gtk::pango::SCALE)
            .build();
        table.add(&mention_avatar);
    }
    repaint(buffer);
}

pub(super) fn size_avatar_room(buffer: &gtk::TextBuffer, pixels: i32) {
    if let Some(mention_avatar) = buffer.tag_table().lookup(AVATAR_TAG) {
        let spacing = pixels * gtk::pango::SCALE;
        if mention_avatar.letter_spacing() != spacing {
            mention_avatar.set_letter_spacing(spacing);
        }
    }
}

pub(super) fn repaint(buffer: &gtk::TextBuffer) {
    let (start, end) = buffer.bounds();
    repaint_text(buffer, &buffer.text(&start, &end, true));
}

/// [`repaint`] with the buffer's `text`, hidden characters included, already read.
pub(super) fn repaint_text(buffer: &gtk::TextBuffer, text: &str) {
    let (mut hidden, mut pill, mut avatar) = (Vec::new(), Vec::new(), Vec::new());
    for mention in mentions(text) {
        let opening = (mention.start, mention.name_start);
        if mention.person {
            avatar.push(opening);
            pill.push((mention.start, mention.name_end));
        } else {
            hidden.push(opening);
            pill.push((mention.name_start, mention.name_end));
        }
        hidden.push((mention.name_end, mention.end));
    }
    super::wysiwyg::set_tag_ranges(buffer, HIDDEN_TAG, &hidden);
    super::wysiwyg::set_tag_ranges(buffer, PILL_TAG, &pill);
    super::wysiwyg::set_tag_ranges(buffer, AVATAR_TAG, &avatar);
}

/// Returns true when a mention was removed, and the caller then stops the key.
pub(super) fn delete_unit(buffer: &gtk::TextBuffer, backwards: bool) -> bool {
    let (start, end) = buffer.bounds();
    let text = buffer.text(&start, &end, true);
    let Some((from, to)) = unit_to_delete(&text, buffer.cursor_position(), backwards) else {
        return false;
    };
    let mut from = buffer.iter_at_offset(from);
    let mut to = buffer.iter_at_offset(to);
    buffer.delete(&mut from, &mut to);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOB: &str = "hi [Bob](https://matrix.to/#/@bob:example.org) there";

    #[test]
    fn user_id_paren_stays_linked() {
        use crate::chat::helpers::mention_link;
        let link = mention_link("", "Eve", "@x)<b>y:evil.example");
        assert_eq!(
            link,
            "[Eve](https://matrix.to/#/@x%29%3Cb%3Ey:evil.example) "
        );
        let found = mentions(&link);
        assert_eq!(found.len(), 1);
        assert_eq!(
            usize::try_from(found[0].end).unwrap(),
            link.trim_end().chars().count()
        );
        assert_eq!(
            mention_link("", "Bob", "@bob:example.org"),
            "[Bob](https://matrix.to/#/@bob:example.org) "
        );
        assert_eq!(
            mention_link("#", "Room", "#room:example.org"),
            "[#Room](https://matrix.to/#/#room:example.org) "
        );
        assert!(mention_link("", "x", "@a%41:hs").contains("%2541"));
    }

    #[test]
    fn matrix_to_link_is_mention() {
        let found = mentions(BOB);
        assert_eq!(found.len(), 1);
        let m = found[0];
        assert_eq!((m.start, m.name_start, m.name_end), (3, 4, 7));
        let at = |offset: i32| usize::try_from(offset).expect("an offset");
        assert_eq!(&BOB[at(m.name_start)..at(m.name_end)], "Bob");
        assert_eq!(BOB.chars().nth(at(m.end) - 1), Some(')'));
        assert!(mentions("[site](https://example.org)").is_empty());
        assert!(mentions("[](https://matrix.to/#/@a:b)").is_empty());
        assert!(mentions("[Bob](https://matrix.to/#/@bob:example.org").is_empty());
    }

    #[test]
    fn next_stops_for_every_index() {
        let chars: Vec<char> = "a[b]c)".chars().collect();
        assert_eq!(next_stops(&chars, &[']']), vec![3, 3, 3, 3, 6, 6]);
        assert_eq!(next_stops(&chars, &[']', ')']), vec![3, 3, 3, 3, 5, 5]);
        assert!(next_stops(&[], &[']']).is_empty());
    }

    #[test]
    fn bracket_line_scans_one_pass() {
        let started = std::time::Instant::now();
        assert!(mentions(&"[".repeat(60_000)).is_empty());
        assert!(mentions(&format!("{}]", "[".repeat(60_000))).is_empty());
        let open_links = "[a](https://matrix.to/#/".repeat(3_000);
        assert!(mentions(&open_links).is_empty());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "scan under 3s: {:?}",
            started.elapsed()
        );
        let found = mentions(&format!("{BOB}\n[x](https://matrix.to/#/@a:b"));
        assert_eq!(found.len(), 1);
        assert!(mentions("[Bob\n](https://matrix.to/#/@bob:example.org)").is_empty());
        assert!(mentions("[Bob](https://matrix.to/#/@bob\n:x)").is_empty());
    }

    #[test]
    fn adjacent_mentions_are_each_found() {
        let text =
            "[A](https://matrix.to/#/@alice:example.org)[#r](https://matrix.to/#/#r:example.org)";
        assert_eq!(mentions(text).len(), 2);
    }

    #[test]
    fn one_key_takes_whole_mention() {
        let m = mentions(BOB)[0];
        assert_eq!(unit_to_delete(BOB, m.end, true), Some((m.start, m.end)));
        assert_eq!(unit_to_delete(BOB, m.start, false), Some((m.start, m.end)));
        assert_eq!(unit_to_delete(BOB, m.end + 1, true), None);
        assert_eq!(unit_to_delete(BOB, m.start, true), None);
        // A user's avatar sits in the `[`, and Backspace right after it removes the whole mention.
        assert_eq!(
            unit_to_delete(BOB, m.name_start, true),
            Some((m.start, m.end))
        );
        let room = "[#r](https://matrix.to/#/#r:example.org)";
        assert_eq!(unit_to_delete(room, 1, true), None, "room mention");
    }

    #[test]
    fn mention_knows_person_from_room() {
        assert!(mentions(BOB)[0].person);
        assert!(mentions("[x](https://matrix.to/#/%40x:hs)")[0].person);
        assert!(!mentions("[#r](https://matrix.to/#/#r:example.org)")[0].person);
    }

    #[test]
    fn letter_spacing_widens_avatar_slot() {
        skip_without_gtk!();
        let view = gtk::TextView::new();
        let buffer = view.buffer();
        buffer.set_text("a[b");
        let room = gtk::TextTag::builder()
            .letter_spacing(20 * gtk::pango::SCALE)
            .build();
        buffer.tag_table().add(&room);
        let window = gtk::Window::builder()
            .child(&view)
            .default_width(300)
            .build();
        window.present();
        crate::test_support::pump();
        let plain = view.iter_location(&buffer.iter_at_offset(1)).width();
        buffer.apply_tag(&room, &buffer.iter_at_offset(1), &buffer.iter_at_offset(2));
        crate::test_support::pump();
        let spaced = view.iter_location(&buffer.iter_at_offset(1));
        let next = view.iter_location(&buffer.iter_at_offset(2));
        eprintln!("plain {plain}, spaced {spaced:?}, next {next:?}");
        assert!(
            next.x() - spaced.x() >= plain + 18,
            "{plain} {spaced:?} {next:?}"
        );
        window.destroy();
    }

    #[test]
    fn pill_buffer_deletes_whole_mention() {
        skip_without_gtk!();
        let buffer = gtk::TextBuffer::new(None);
        buffer.set_text(BOB);
        install(&buffer);
        let hidden = buffer.tag_table().lookup(HIDDEN_TAG).expect("installed");
        let pill = buffer.tag_table().lookup(PILL_TAG).expect("installed");
        let mention_avatar = buffer.tag_table().lookup(AVATAR_TAG).expect("installed");
        assert!(
            buffer.iter_at_offset(3).has_tag(&mention_avatar),
            "`[` has avatar tag"
        );
        assert!(buffer.iter_at_offset(3).has_tag(&pill), "`[` has pill tag");
        assert!(!buffer.iter_at_offset(3).has_tag(&hidden));
        assert!(buffer.iter_at_offset(4).has_tag(&pill));
        assert!(buffer.iter_at_offset(8).has_tag(&hidden));
        assert!(!buffer.iter_at_offset(0).has_tag(&hidden));

        let m = mentions(BOB)[0];
        buffer.place_cursor(&buffer.iter_at_offset(m.end));
        assert!(delete_unit(&buffer, true));
        let (start, end) = buffer.bounds();
        assert_eq!(buffer.text(&start, &end, true), "hi  there");
        assert!(!delete_unit(&buffer, true));
    }
}
