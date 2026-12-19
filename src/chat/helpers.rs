//! Chat pane helpers: composer completion, Markdown wrapping, fenced-code extraction, receipts.

use crate::models::ItemKind;

/// Visible while hovered, or while its reaction popover is open, and a move into the popover
/// doesn't close it.
pub(super) fn actions_visible(hovered: bool, popover_open: bool) -> bool {
    hovered || popover_open
}

pub(super) fn should_send_on_enter(shift: bool, ctrl: bool, send_on_enter: bool) -> bool {
    if send_on_enter {
        !shift
    } else {
        ctrl
    }
}

/// Poll author, or a user who can redact others' events (MSC3381 permits both). On a stable
/// poll a moderator's end counts once the timeline re-reads the poll's relations.
pub(super) fn can_end_poll(
    own_id: &str,
    poll: &crate::models::PollData,
    can_redact_others: bool,
) -> bool {
    !poll.ended && (own_id == poll.sender_id || can_redact_others)
}

pub(super) fn can_delete_message(
    kind: ItemKind,
    can_delete: bool,
    can_redact_others: bool,
    has_event_id: bool,
) -> bool {
    kind == ItemKind::Message && has_event_id && (can_delete || can_redact_others)
}

pub(super) fn can_bot_ban(
    kind: ItemKind,
    sender_id: &str,
    own_id: &str,
    can_ban: bool,
    has_event_id: bool,
    enabled: bool,
) -> bool {
    kind == ItemKind::Message
        && has_event_id
        && can_ban
        && enabled
        && !sender_id.is_empty()
        && sender_id != own_id
}

/// Returns `(mute, unmute)`, offered only on a sent message. `mute` is the sender's state, or
/// `None` if the user can't change the sender's level.
pub(super) fn mute_offer(kind: ItemKind, has_event_id: bool, mute: Option<bool>) -> (bool, bool) {
    match mute {
        Some(muted) if kind == ItemKind::Message && has_event_id => (!muted, muted),
        _ => (false, false),
    }
}

/// Needs a sent message in the main timeline, as the room's marker doesn't apply to a thread.
pub(super) fn mark_unread_offer(sent: bool, in_thread: bool) -> bool {
    sent && !in_thread
}

pub(super) fn pin_offer(sent: bool, can_pin: bool, pinned: bool) -> (bool, bool) {
    let offered = sent && can_pin;
    (offered && !pinned, offered && pinned)
}

// Char counts fit an `f64` exactly. The names r, g, b and i are the usual ones.
#[expect(clippy::cast_precision_loss, clippy::many_single_char_names)]
pub(super) fn rainbow_html(s: &str) -> String {
    use std::fmt::Write as _;
    let visible = s.chars().filter(|c| !c.is_whitespace()).count().max(1);
    let mut out = String::new();
    let mut i = 0usize;
    for ch in s.chars() {
        if ch.is_whitespace() {
            out.push(ch);
            continue;
        }
        let hue = (i as f64 / visible as f64) * 360.0;
        let (r, g, b) = hsl_to_rgb(hue, 0.9, 0.5);
        let _ = write!(
            out,
            "<font color=\"#{r:02x}{g:02x}{b:02x}\">{}</font>",
            glib::markup_escape_text(&ch.to_string())
        );
        i += 1;
    }
    out
}

// A hue `h` is in [0, 360), which puts `hp` in [0, 6), and `to` clamps to [0, 255] before
// the cast. The value can't truncate or lose its sign.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]
fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f64| (((v + m) * 255.0).round()).clamp(0.0, 255.0) as u8;
    (to(r), to(g), to(b))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CompletionKind {
    Command,
    User,
    Room,
    Emoji,
    /// User after `/invite`, which takes a plain user ID.
    Invitee,
}

pub(super) fn emoji_hint(name: &str, shortcode: Option<&str>) -> String {
    match shortcode {
        Some(code) => format!("{name}  :{code}:"),
        None => name.to_owned(),
    }
}

pub(super) fn emoji_matches(query: &str, limit: usize) -> Vec<(String, String)> {
    let query = crate::support::casefold::key(query);
    let mut prefix = Vec::new();
    let mut other = Vec::new();
    for emoji in emojis::iter() {
        let Some(shortcode) = emoji.shortcodes().next() else {
            continue;
        };
        if shortcode.starts_with(&query) {
            prefix.push((shortcode.to_owned(), emoji.as_str().to_owned()));
        } else if shortcode.contains(&query)
            || crate::support::casefold::contains(emoji.name(), &query)
        {
            other.push((shortcode.to_owned(), emoji.as_str().to_owned()));
        }
        if prefix.len() >= limit {
            break;
        }
    }
    prefix.extend(other);
    prefix.truncate(limit);
    prefix
}

/// Makes a display name safe as remote text in a Markdown line. Drops characters with Markdown or
/// HTML meaning, turns control characters into spaces and breaks `@room`. Empty if nothing is left.
pub(super) fn plain_label(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '[' | ']' | '(' | ')' | '<' | '>' | '\\' | '*' | '_' | '`' | '~'
            )
        })
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words: Vec<String> = kept
        .split_whitespace()
        .map(|word| {
            if word.trim_end_matches(|c: char| !c.is_alphanumeric()) == "@room" {
                // Insert a word joiner to keep the text but break the room mention.
                word.replacen('@', "@\u{2060}", 1)
            } else {
                word.to_owned()
            }
        })
        .collect();
    words.join(" ")
}

const TARGET_ENCODE_SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'@')
    .remove(b'!')
    .remove(b'#')
    .remove(b':')
    .remove(b'.')
    .remove(b'-')
    .remove(b'_')
    .remove(b'=');

pub(super) fn mention_link(prefix: &str, name: &str, id: &str) -> String {
    format!(
        "[{prefix}{}]({}{}) ",
        mention_label(name, id),
        crate::domain::matrix_uri::MATRIX_TO,
        percent_encoding::utf8_percent_encode(id, TARGET_ENCODE_SET)
    )
}

/// `existing` with `link` after it, separated by a space unless the text ends in one.
pub(super) fn with_mention(existing: &str, link: &str) -> String {
    if existing.is_empty() || existing.ends_with(char::is_whitespace) {
        format!("{existing}{link}")
    } else {
        format!("{existing} {link}")
    }
}

pub(super) fn mention_label(name: &str, id: &str) -> String {
    let words = plain_label(name);
    if words.is_empty() {
        id.to_owned()
    } else {
        words
    }
}

pub(super) use crate::support::chars::clip_text;

/// For each index in `chars`, the first index at or after it holding a char in `stops`, or
/// `chars.len()`. One pass answers every `[` in a long line, which keeps the scan linear.
pub(super) fn next_stops(chars: &[char], stops: &[char]) -> Vec<usize> {
    let mut next = vec![chars.len(); chars.len()];
    let mut ahead = chars.len();
    for (index, c) in chars.iter().enumerate().rev() {
        if stops.contains(c) {
            ahead = index;
        }
        next[index] = ahead;
    }
    next
}

/// Cheap pre-check from the text's first character and the word's first character.
/// A plain word skips [`completion_query`].
pub(super) fn may_complete(text_start: char, word_start: Option<char>) -> bool {
    text_start == '/' || matches!(word_start, Some('@' | '#' | ':'))
}

/// Kind, start offset and query of the token at the caret, or `None` if it can't be completed.
/// Only the first word of a text that starts with a single `/` is a command.
pub(super) fn completion_query(
    text: &str,
    cursor: usize,
) -> Option<(CompletionKind, usize, String)> {
    // After `/invite `, each word is a user, with or without `@`. The parser needs the lowercase
    // name, and the list opens for that name only.
    const INVITE: &str = "/invite ";
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    let invite = text.starts_with(INVITE);
    if invite && cursor >= INVITE.len() {
        let mut start = cursor;
        while start > INVITE.len() - 1
            && !chars[start - 1].is_whitespace()
            && chars[start - 1] != ','
        {
            start -= 1;
        }
        let query: String = chars[start..cursor].iter().collect();
        return Some((
            CompletionKind::Invitee,
            start,
            query.trim_start_matches('@').to_owned(),
        ));
    }
    // A first "/word" with the caret in it is a command, and "//" escapes the slash.
    if cursor > 0 && chars.first() == Some(&'/') && chars.get(1) != Some(&'/') {
        let word = &chars[1..cursor];
        if !word.iter().any(|c| c.is_whitespace()) {
            return Some((CompletionKind::Command, 0, word.iter().collect()));
        }
    }
    let mut start = cursor;
    while start > 0 && !chars[start - 1].is_whitespace() {
        start -= 1;
    }
    if start >= cursor {
        return None;
    }
    let kind = match chars[start] {
        '@' => CompletionKind::User,
        '#' => CompletionKind::Room,
        ':' => CompletionKind::Emoji,
        _ => return None,
    };
    let query: String = chars[start + 1..cursor].iter().collect();
    // A `:shortcode` needs two letters, else a bare `:` fills the list. A closed
    // `:emoji:` token doesn't complete.
    if kind == CompletionKind::Emoji && (query.chars().count() < 2 || query.contains(':')) {
        return None;
    }
    Some((kind, start, query))
}

/// Remote names go through [`plain_label`], which keeps them from ending the quote, link or
/// mention. No angle brackets: `<name>` is a Markdown tag and `a href=...` would write one.
pub(super) fn quote_into(existing: &str, sender: &str, body: &str) -> String {
    let name = plain_label(sender);
    let lead = if name.is_empty() {
        String::new()
    } else {
        format!("‹{name}›")
    };
    let mut out = String::new();
    let existing = existing.trim_end();
    if !existing.is_empty() {
        out.push_str(existing);
        out.push_str("\n\n");
    }
    for (index, line) in body.trim_end().lines().enumerate() {
        out.push_str("> ");
        if index == 0 && !lead.is_empty() {
            out.push_str(&lead);
            out.push(' ');
        }
        out.push_str(line);
        out.push('\n');
    }
    if body.trim_end().is_empty() {
        out.push('>');
        if !lead.is_empty() {
            out.push(' ');
            out.push_str(&lead);
        }
        out.push('\n');
    }
    out.push('\n');
    out
}

/// Actions read "* name action" and the quote has no separate sender, so the name goes through
/// [`plain_label`]. The asterisk is backslash-escaped, otherwise Markdown would make the line a
/// list.
pub(crate) fn quote_source(sender: &str, body: &str, action: bool) -> (String, String) {
    if !action {
        return (sender.to_owned(), body.to_owned());
    }
    let name = plain_label(sender);
    let line = if name.is_empty() {
        format!("* {body}")
    } else {
        crate::domain::action::action_text(&name, body)
    };
    (String::new(), format!("\\{line}"))
}

// The keys of the bold, italic, strikethrough, code, underline and quote buttons, in that
// order, shown in their tooltips. Each maps through `formatting_shortcut`.
pub(super) const FORMAT_KEYS: [&str; 6] = [
    "<Control>b",
    "<Control>i",
    "<Control><Shift>x",
    "<Control>e",
    "<Control>u",
    "<Control><Shift>period",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Formatting {
    Wrap(&'static str, &'static str),
    Code,
    Quote,
}

/// Alt, Super and Meta belong to window shortcuts, so a text key with one of them does nothing.
pub(super) fn has_window_modifier(state: gtk::gdk::ModifierType) -> bool {
    use gtk::gdk::ModifierType as M;
    state.intersects(M::ALT_MASK | M::SUPER_MASK | M::META_MASK)
}

/// Enter accepts an open completion with no Shift, Ctrl, Super or Meta. Alt+Enter sends with the
/// list closed and accepts when it is open.
pub(super) fn accepts_completion(state: gtk::gdk::ModifierType) -> bool {
    use gtk::gdk::ModifierType as M;
    !state.intersects(M::SHIFT_MASK | M::CONTROL_MASK | M::SUPER_MASK | M::META_MASK)
}

/// Ctrl alone, with no Shift or window modifier, for the composer's own Ctrl keys.
pub(super) fn plain_ctrl(state: gtk::gdk::ModifierType) -> bool {
    use gtk::gdk::ModifierType as M;
    state.contains(M::CONTROL_MASK) && !state.contains(M::SHIFT_MASK) && !has_window_modifier(state)
}

/// Alt+Enter is the room settings key, and a text field keeps it to send
/// (`application::accels::COMPOSER_ALT_ENTER`).
pub(super) fn sends_on_enter(state: gtk::gdk::ModifierType, send_on_enter: bool) -> bool {
    use gtk::gdk::ModifierType as M;
    !state.intersects(M::SUPER_MASK | M::META_MASK)
        && should_send_on_enter(
            state.contains(M::SHIFT_MASK),
            state.contains(M::CONTROL_MASK),
            send_on_enter,
        )
}

pub(super) fn formatting_shortcut(
    key: gtk::gdk::Key,
    state: gtk::gdk::ModifierType,
) -> Option<Formatting> {
    use gtk::gdk::{Key, ModifierType as M};
    if !state.contains(M::CONTROL_MASK) || has_window_modifier(state) {
        return None;
    }
    let shift = state.contains(M::SHIFT_MASK);
    match key {
        Key::b | Key::B if !shift => Some(Formatting::Wrap("**", "**")),
        Key::i | Key::I if !shift => Some(Formatting::Wrap("*", "*")),
        Key::e | Key::E if !shift => Some(Formatting::Code),
        Key::u | Key::U if !shift => Some(Formatting::Wrap("<u>", "</u>")),
        Key::x | Key::X if shift => Some(Formatting::Wrap("~~", "~~")),
        // Far from Ctrl+Q, which quits. The caller passes the key without Shift.
        Key::period if shift => Some(Formatting::Quote),
        _ => None,
    }
}

fn split_range(text: &str, start: usize, end: usize) -> (&str, &str, &str) {
    let len = text.chars().count();
    let start = start.min(len);
    let end = end.min(len).max(start);
    let byte = |chars: usize| {
        text.char_indices()
            .nth(chars)
            .map_or(text.len(), |(at, _)| at)
    };
    let (from, to) = (byte(start), byte(end));
    (&text[..from], &text[from..to], &text[to..])
}

pub(super) fn wrap_selection(
    text: &str,
    start: usize,
    end: usize,
    prefix: &str,
    suffix: &str,
) -> (String, usize) {
    let (before, selected, after) = split_range(text, start, end);
    let new_text = format!("{before}{prefix}{selected}{suffix}{after}");
    let mut cursor = before.chars().count() + prefix.chars().count();
    if !selected.is_empty() {
        cursor += selected.chars().count() + suffix.chars().count();
    }
    (new_text, cursor)
}

pub(super) fn wrap_code(text: &str, start: usize, end: usize) -> (String, usize) {
    let (_, selected, _) = split_range(text, start, end);
    let (prefix, suffix) = if selected.contains('\n') {
        ("```\n", "\n```")
    } else {
        ("`", "`")
    };
    wrap_selection(text, start, end, prefix, suffix)
}

pub(super) fn quote_lines(text: &str, start: usize, end: usize) -> (String, usize) {
    let (before, selected, after) = split_range(text, start, end);
    let quoted = if selected.is_empty() {
        "> ".to_owned()
    } else {
        selected
            .split('\n')
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let cursor = before.chars().count() + quoted.chars().count();
    (format!("{before}{quoted}{after}"), cursor)
}

pub(super) fn extract_code(body: &str) -> Option<(String, String)> {
    if !body.contains("```") {
        return None;
    }
    let mut text = String::new();
    let mut code = String::new();
    let mut in_code = false;
    for line in body.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        let target = if in_code { &mut code } else { &mut text };
        if !target.is_empty() {
            target.push('\n');
        }
        target.push_str(line);
    }
    if code.is_empty() {
        return None;
    }
    Some((text.trim().to_owned(), code))
}

/// Avatars to draw and the "+N" count of the rest. Past the slots, the last slot shows "+N".
pub(super) fn receipt_display(readers: usize, slots: usize) -> (usize, Option<usize>) {
    if readers > slots {
        let shown = slots.saturating_sub(1);
        (shown, Some(readers - shown))
    } else {
        (readers, None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReceiptPlan {
    Skip,
    /// Same readers but an avatar hasn't arrived, so retry only it. A rebuild refetches all.
    RetryPending,
    Rebuild,
}

pub(super) fn receipt_refresh_plan(keys_unchanged: bool, any_avatar_pending: bool) -> ReceiptPlan {
    match (keys_unchanged, any_avatar_pending) {
        (false, _) => ReceiptPlan::Rebuild,
        (true, true) => ReceiptPlan::RetryPending,
        (true, false) => ReceiptPlan::Skip,
    }
}

#[cfg(test)]
mod mention_tests {
    #[test]
    fn mention_follows_text_one_space() {
        assert_eq!(super::with_mention("", "[Ada](x) "), "[Ada](x) ");
        assert_eq!(super::with_mention("hi", "[Ada](x) "), "hi [Ada](x) ");
        assert_eq!(super::with_mention("hi ", "[Ada](x) "), "hi [Ada](x) ");
        assert_eq!(super::with_mention("hi\n", "[Ada](x) "), "hi\n[Ada](x) ");
    }
}
