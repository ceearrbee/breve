// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Find and replace across every string of the review, as a list of changes to confirm one by
//! one. A match inside a `{placeholder}` or `<tag>` is left alone.

use crate::checks::{capitalized, in_markup};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub index: usize,
    pub form: usize,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub whole_word: bool,
    pub match_case: bool,
}

/// One change for each form of `texts` (the forms of each entry) that holds `find`.
pub fn plan(texts: &[Vec<String>], find: &str, with: &str, options: Options) -> Vec<Change> {
    if find.is_empty() {
        return Vec::new();
    }
    texts
        .iter()
        .enumerate()
        .flat_map(|(index, forms)| {
            forms.iter().enumerate().filter_map(move |(form, before)| {
                let after = replace_in(before, find, with, options);
                (after != *before).then(|| Change {
                    index,
                    form,
                    before: before.clone(),
                    after,
                })
            })
        })
        .collect()
}

pub fn replace_in(text: &str, find: &str, with: &str, options: Options) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let mut at = 0;
    while at < text.len() {
        let hit = match_len(&text[at..], find, options.match_case).filter(|&len| {
            let end = at + len;
            (!options.whole_word || (boundary_before(text, at) && boundary_after(text, end)))
                && !in_markup(text, at)
        });
        match hit {
            Some(len) => {
                out.push_str(&text[done..at]);
                let capital = text[at..].chars().next().is_some_and(char::is_uppercase);
                if !options.match_case && capital {
                    out.push_str(&capitalized(with));
                } else {
                    out.push_str(with);
                }
                at += len;
                done = at;
            }
            None => at += text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out.push_str(&text[done..]);
    out
}

fn match_len(rest: &str, find: &str, match_case: bool) -> Option<usize> {
    let mut len = 0;
    let mut chars = rest.chars();
    for wanted in find.chars() {
        let got = chars.next()?;
        let same = if match_case {
            got == wanted
        } else {
            got.to_lowercase().eq(wanted.to_lowercase())
        };
        if !same {
            return None;
        }
        len += got.len_utf8();
    }
    Some(len)
}

// `_` is a mnemonic mark; `_Channel` holds the whole word "Channel".
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '@'
}

fn boundary_before(text: &str, at: usize) -> bool {
    !text[..at].chars().next_back().is_some_and(is_word)
}

fn boundary_after(text: &str, end: usize) -> bool {
    !text[end..].chars().next().is_some_and(is_word)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: Options = Options {
        whole_word: true,
        match_case: false,
    };

    fn texts(list: &[&[&str]]) -> Vec<Vec<String>> {
        list.iter()
            .map(|forms| forms.iter().map(|s| (*s).to_owned()).collect())
            .collect()
    }

    #[test]
    fn whole_words_keep_capital() {
        assert_eq!(
            replace_in("Chat and chat, chats", "chat", "room", WORD),
            "Room and room, chats"
        );
    }

    #[test]
    fn matrix_mention_is_one_word() {
        assert_eq!(
            replace_in("the room (@room)", "room", "x", WORD),
            "the x (@room)"
        );
    }

    #[test]
    fn mnemonic_word_is_whole_word() {
        assert_eq!(replace_in("_Chat", "chat", "room", WORD), "_Room");
    }

    #[test]
    fn without_whole_word_part_changes() {
        let part = Options::default();
        assert_eq!(replace_in("chats", "chat", "room", part), "rooms");
    }

    #[test]
    fn match_case_skips_other_cases() {
        let exact = Options {
            whole_word: true,
            match_case: true,
        };
        assert_eq!(
            replace_in("Chat and chat", "chat", "room", exact),
            "Chat and room"
        );
    }

    #[test]
    fn placeholders_and_tags_stay() {
        assert_eq!(
            replace_in("{chat} <b>chat</b> chat", "chat", "room", WORD),
            "{chat} <b>room</b> room"
        );
        assert_eq!(replace_in("<chat>", "chat", "room", WORD), "<chat>");
    }

    #[test]
    fn non_ascii_text_is_safe() {
        assert_eq!(
            replace_in("Ünïcode chat", "chat", "room", WORD),
            "Ünïcode room"
        );
        assert_eq!(replace_in("ÉTÉ", "été", "x", WORD), "X");
    }

    #[test]
    fn plan_names_entry_and_form() {
        let found = plan(
            &texts(&[&["One chat", "{n} chats"], &["Quit"], &["Chat"]]),
            "chat",
            "room",
            WORD,
        );
        assert_eq!(
            found
                .iter()
                .map(|c| (c.index, c.form, c.after.as_str()))
                .collect::<Vec<_>>(),
            vec![(0, 0, "One room"), (2, 0, "Room")]
        );
    }

    #[test]
    fn empty_find_plans_nothing() {
        let all = texts(&[&["Chat"]]);
        assert!(plan(&all, "", "x", WORD).is_empty());
        assert!(plan(&all, "absent", "x", WORD).is_empty());
    }
}
