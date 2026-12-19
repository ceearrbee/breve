// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The wording sets: English catalogs that name Matrix things with the words of another app.
//! `rewrite` makes the first draft of each catalog from the template; a reviewer then edits it.

pub mod catalog;

/// One wording set: its gettext domain suffix and its word map, plural forms first.
pub struct Set {
    pub name: &'static str,
    pub words: &'static [(&'static str, &'static str)],
}

pub const SETS: &[Set] = &[
    Set {
        name: "discord",
        words: &[
            ("direct messages", "DMs"),
            ("direct message", "DM"),
            ("homeservers", "providers"),
            ("homeserver", "provider"),
            ("servers", "providers"),
            ("server", "provider"),
            ("spaces", "servers"),
            ("space", "server"),
            ("rooms", "channels"),
            ("room", "channel"),
        ],
    },
    Set {
        name: "slack",
        words: &[
            ("direct messages", "DMs"),
            ("direct message", "DM"),
            ("homeservers", "providers"),
            ("homeserver", "provider"),
            ("servers", "providers"),
            ("server", "provider"),
            ("spaces", "workspaces"),
            ("space", "workspace"),
            ("rooms", "channels"),
            ("room", "channel"),
        ],
    },
    Set {
        name: "classic",
        words: &[
            ("direct messages", "private messages"),
            ("direct message", "private message"),
            ("spaces", "groups"),
            ("space", "group"),
            ("rooms", "chat rooms"),
            ("room", "chat room"),
        ],
    },
];

pub fn set(name: &str) -> Option<&'static Set> {
    SETS.iter().find(|set| set.name == name)
}

/// Texts where a mapped word has its everyday sense; they keep the Matrix wording.
pub const KEEP: &[&str] = &[
    "A shortcode can't contain a colon or a space",
    "There isn't enough space to save the export. Free up some space, or export fewer files.",
    "This user ID contains a space, asterisk, or question mark, so it can't be sent to a bot.",
    "A server name looks like matrix.org. It can use * or ? as wildcards, and it can't contain spaces.",
];

/// `text` with each mapped word replaced, in the case of the original. Placeholders (`{room}`),
/// markup tags, entities and Matrix IDs and aliases stay as they are, and so does a joined word.
pub fn rewrite(text: &str, set: &Set) -> String {
    if KEEP.contains(&text) {
        return text.to_owned();
    }
    let title = is_title(text);
    let mut out = String::with_capacity(text.len() + 16);
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if let Some(skip) = protected_len(rest) {
            out.push_str(&rest[..skip]);
            at += skip;
            continue;
        }
        if starts_word(text, at) {
            if let Some((len, to)) = match_word(rest, set) {
                out.push_str(&in_case_of(&rest[..len], to, title));
                at += len;
                continue;
            }
        }
        let c = rest.chars().next().expect("at < len");
        out.push(c);
        at += c.len_utf8();
    }
    out
}

fn protected_len(rest: &str) -> Option<usize> {
    if rest.starts_with(['#', '@', '!']) {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        return rest[..end].contains(':').then_some(end);
    }
    let close = match rest.as_bytes().first()? {
        b'{' => '}',
        b'<' => '>',
        b'&' => ';',
        _ => return None,
    };
    let end = rest.find(close)?;
    // A lone `<` or `&` in prose isn't markup when a space comes before its end.
    (close == '}' || !rest[..end].contains(' ')).then_some(end + 1)
}

// Joins a word to its neighbor, as in `room_id`, `Ctrl+Space` or `mxc://server/media`.
fn is_joiner(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '+' | '/')
}

// A `_` that opens a word is a mnemonic, as in `_Room Settings`, and doesn't join.
fn starts_word(text: &str, at: usize) -> bool {
    let mut before = text[..at].chars().rev();
    match before.next() {
        Some('_') => !before.next().is_some_and(is_joiner),
        last => !last.is_some_and(is_joiner),
    }
}

// The mapped word at the start of `rest`, longest first, with a word end after it.
fn match_word(rest: &str, set: &Set) -> Option<(usize, &'static str)> {
    set.words.iter().find_map(|&(from, to)| {
        let head = rest.get(..from.len())?;
        let ends = !rest[from.len()..].chars().next().is_some_and(is_joiner);
        (head.eq_ignore_ascii_case(from) && ends).then_some((from.len(), to))
    })
}

// Whether `text` is in title case: every word of four letters or more starts with a capital.
// Placeholders such as `{server}` don't count.
fn is_title(text: &str) -> bool {
    let mut prose = String::with_capacity(text.len());
    let mut depth = 0_usize;
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ if depth == 0 => prose.push(c),
            _ => prose.push(' '),
        }
    }
    prose
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.chars().count() > 3)
        .all(|w| w.chars().next().is_some_and(char::is_uppercase))
}

// `to` in the case of `original` (lower, first-word capital or title); acronyms keep capitals.
fn in_case_of(original: &str, to: &str, title: bool) -> String {
    if !original.chars().next().is_some_and(char::is_uppercase) {
        return to.to_owned();
    }
    to.split(' ')
        .enumerate()
        .map(|(i, w)| {
            if i == 0 || title {
                upper_first(w)
            } else {
                w.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn upper_first(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().chain(chars).collect::<String>()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discord(text: &str) -> String {
        rewrite(text, set("discord").unwrap())
    }

    fn classic(text: &str) -> String {
        rewrite(text, set("classic").unwrap())
    }

    #[test]
    fn lower_words_stay_lower() {
        assert_eq!(discord("Leave the room"), "Leave the channel");
        assert_eq!(discord("in spaces"), "in servers");
    }

    #[test]
    fn capital_and_title_case_kept() {
        assert_eq!(discord("Room settings"), "Channel settings");
        assert_eq!(discord("New Direct Message"), "New DM");
        assert_eq!(discord("direct messages"), "DMs");
        assert_eq!(classic("Join a Room"), "Join a Chat Room");
        assert_eq!(classic("Room members"), "Chat room members");
        assert_eq!(classic("Room"), "Chat Room");
        assert_eq!(
            classic("Report Room to {server}"),
            "Report Chat Room to {server}"
        );
    }

    #[test]
    fn placeholders_tags_and_entities_stay() {
        assert_eq!(discord("Add Rooms to {space}"), "Add Channels to {space}");
        assert_eq!(
            discord("<b>room</b> &amp; space"),
            "<b>channel</b> &amp; server"
        );
    }

    #[test]
    fn word_inside_another_word_stays() {
        assert_eq!(discord("roomy spaceship"), "roomy spaceship");
        assert_eq!(discord("room_id Ctrl+Space"), "room_id Ctrl+Space");
        assert_eq!(discord("mxc://server/media"), "mxc://server/media");
        assert_eq!(discord("Homeserver"), "Provider");
    }

    #[test]
    fn mnemonic_word_rewritten() {
        assert_eq!(discord("_Room Settings"), "_Channel Settings");
        assert_eq!(discord("Leave _Space"), "Leave _Server");
        assert_eq!(discord("user_room"), "user_room");
    }

    #[test]
    fn punctuation_ends_word() {
        assert_eq!(discord("room, space."), "channel, server.");
        assert_eq!(discord("per-room"), "per-channel");
    }

    #[test]
    fn matrix_address_stays() {
        assert_eq!(
            discord("such as /join #room:example.org."),
            "such as /join #room:example.org."
        );
        assert_eq!(discord("#room is a tag"), "#channel is a tag");
    }

    #[test]
    fn matrix_server_becomes_provider() {
        assert_eq!(
            discord("Public rooms on many servers"),
            "Public channels on many providers"
        );
        assert_eq!(discord("Join Space"), "Join Server");
    }

    #[test]
    fn kept_text_unchanged() {
        assert_eq!(discord(KEEP[0]), KEEP[0]);
    }

    #[test]
    fn lone_angle_bracket_prose() {
        assert_eq!(discord("< 3 rooms"), "< 3 channels");
    }

    #[test]
    fn empty_and_multibyte_text() {
        assert_eq!(discord(""), "");
        assert_eq!(discord("café room ✓"), "café channel ✓");
    }
}
