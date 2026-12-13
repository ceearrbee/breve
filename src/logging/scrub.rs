//! Cuts request URLs, email addresses and Matrix IDs from log lines. A request path names a room,
//! a user or account data, and a homeserver answer can name them too.

use std::borrow::Cow;
use std::io::Write;

const MARK: &str = "for url (";

// Fields that hold a whole request URL: a span field, and the `Debug` form of a `reqwest`
// error that the SDK logs.
const FIELDS: [&str; 4] = ["uri=", "url=", "uri: ", "url: "];

/// Removes the URLs after "for url (…)", `uri=` and `url=`, and cuts each Matrix ID to its sigil.
pub(super) fn scrub_urls(line: &str) -> Cow<'_, str> {
    let line = scrub_marks(line);
    let line = if FIELDS.iter().any(|field| line.contains(field)) {
        Cow::Owned(scrub_fields(&line))
    } else {
        line
    };
    let line = match scrub_bare(&line) {
        Some(clean) => Cow::Owned(clean),
        None => line,
    };
    let line = match scrub_emails(&line) {
        Some(clean) => Cow::Owned(clean),
        None => line,
    };
    match scrub_ids(&line) {
        Some(clean) => Cow::Owned(clean),
        None => line,
    }
}

// `line` with each `http(s)://` URL cut at a space, quote or closing bracket.
// `None` if `line` has none.
fn scrub_bare(line: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("://") {
        let scheme = &rest[..at];
        let start = at + 3;
        let after = &rest[start..];
        let is_web = scheme.ends_with("https") || scheme.ends_with("http");
        if !is_web || after.starts_with('…') {
            out.push_str(&rest[..start]);
            rest = after;
            continue;
        }
        out.push_str(&rest[..start]);
        out.push('…');
        let end = after
            .find(|c: char| c.is_whitespace() || "\"'<>)]}".contains(c))
            .unwrap_or(after.len());
        rest = &after[end..];
    }
    if out.is_empty() {
        return None;
    }
    out.push_str(rest);
    Some(out)
}

// `line` with each email address cut to `…@…`, or `None` when `line` has none.
fn scrub_emails(line: &str) -> Option<String> {
    let is_local = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
    let is_domain = |c: char| c.is_ascii_alphanumeric() || ".-".contains(c);
    let mut out = String::new();
    let mut copied = 0;
    for (at, _) in line.match_indices('@') {
        if at < copied {
            continue;
        }
        let start = line[..at]
            .char_indices()
            .rev()
            .find(|&(_, c)| !is_local(c))
            .map_or(0, |(before, c)| before + c.len_utf8());
        let domain = &line[at + 1..];
        let len = domain.find(|c: char| !is_domain(c)).unwrap_or(domain.len());
        let domain = domain[..len].trim_end_matches(['.', '-']);
        let top = domain.rsplit_once('.').map(|(_, top)| top);
        let mail = start < at
            && start >= copied
            && top
                .is_some_and(|top| top.len() >= 2 && top.chars().all(|c| c.is_ascii_alphabetic()));
        if !mail {
            continue;
        }
        out.push_str(&line[copied..start]);
        out.push_str("…@…");
        copied = at + 1 + domain.len();
    }
    if copied == 0 {
        return None;
    }
    out.push_str(&line[copied..]);
    Some(out)
}

const HASH_LEN: usize = 43;

// The length of the Matrix identifier at the start of `text`, after its sigil. A
// room, user or alias has the form `localpart:server`. An event ID (eight or more
// characters) or a version 12 room ID (forty or more) is a bare hash.
fn id_len(sigil: char, text: &str) -> Option<usize> {
    let local = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || "._=-/+".contains(c)))
        .unwrap_or(text.len());
    let after = &text[local..];
    if local > 0 {
        if let Some(server) = after.strip_prefix(':') {
            let end = server_len(server);
            if end > 0 {
                return Some(local + 1 + end);
            }
        }
    }
    // An event ID from room version 3 or later, and a version 12 room ID, is 43 characters
    // of base64. Ordinary words almost never look like that.
    let base64 = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || "+/_-".contains(c)))
        .unwrap_or(text.len());
    if base64 == HASH_LEN && matches!(sigil, '$' | '!') {
        return Some(HASH_LEN);
    }
    // A hash mixes digits and lowercase letters and contains no path `/`. A variable
    // such as `$XDG_RUNTIME_DIR` or a path such as `$HOME/x` stays. The hash ends at a
    // period or at a `/` after it.
    let word = text[..local].split(['/', '.']).next().unwrap_or("");
    let hash =
        word.chars().any(|c| c.is_ascii_digit()) && word.chars().any(|c| c.is_ascii_lowercase());
    match sigil {
        '$' if hash && word.len() >= 8 => Some(word.len()),
        '!' if hash && word.len() >= 40 => Some(word.len()),
        _ => None,
    }
}

// The server name length at the start of `text`: a host or bracketed IPv6 literal, optional port.
// A trailing period or colon belongs to the sentence.
fn server_len(text: &str) -> usize {
    let host = if text.starts_with('[') {
        text.find(']').map_or(0, |close| close + 1)
    } else {
        text.find(|c: char| !(c.is_ascii_alphanumeric() || ".-".contains(c)))
            .unwrap_or(text.len())
    };
    let mut end = host;
    if let Some(port) = text[host..].strip_prefix(':') {
        let digits = port
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(port.len());
        if digits > 0 {
            end = host + 1 + digits;
        }
    }
    while end > 0 && text[..end].ends_with(['.', ':']) {
        end -= 1;
    }
    end
}

// `line` with each `!room:server`, `@user:server`, `#alias:server` and
// `$event` cut to its sigil. Returns `None` when `line` has none of them.
fn scrub_ids(line: &str) -> Option<String> {
    let mut out = String::new();
    let mut copied = 0;
    let mut previous: Option<char> = None;
    for (at, c) in line.char_indices() {
        let starts = previous.is_none_or(|p| !p.is_alphanumeric() && p != '_');
        previous = Some(c);
        if at < copied || !starts || !"!@#$".contains(c) {
            continue;
        }
        let Some(len) = id_len(c, &line[at + 1..]) else {
            continue;
        };
        out.push_str(&line[copied..=at]);
        out.push('…');
        copied = at + 1 + len;
    }
    if copied == 0 {
        return None;
    }
    out.push_str(&line[copied..]);
    Some(out)
}

fn scrub_marks(line: &str) -> Cow<'_, str> {
    if !line.contains(MARK) {
        return Cow::Borrowed(line);
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(at) = rest.find(MARK) {
        let after = &rest[at + MARK.len()..];
        out.push_str(&rest[..at + MARK.len()]);
        out.push('…');
        // A URL with no `)` runs to the end of the line. A `(` inside it needs its own `)`.
        rest = closing_paren(after).map_or("", |close| &after[close..]);
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn closing_paren(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(at),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

// Cuts the value of each URL field, up to its closing quote or the next space. Whole names only.
fn scrub_fields(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    loop {
        let found = FIELDS
            .iter()
            .filter_map(|field| rest.find(field).map(|at| (at, field.len())))
            .min();
        let Some((at, len)) = found else {
            break;
        };
        let starts_word = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric() && before != '_');
        out.push_str(&rest[..at + len]);
        let value = &rest[at + len..];
        if !starts_word {
            rest = value;
            continue;
        }
        out.push('…');
        rest = match value.strip_prefix('"') {
            Some(quoted) => quoted.find('"').map_or("", |close| &quoted[close + 1..]),
            // The `Debug` form of a `Url`: up to its closing brace.
            None if value.starts_with("Url {") => {
                value.find('}').map_or("", |close| &value[close + 1..])
            }
            None => value
                .find(|c: char| c.is_whitespace() || c == '}')
                .map_or("", |end| &value[end..]),
        };
    }
    out.push_str(rest);
    out
}

pub(super) struct Scrubbed<W>(pub(super) W);

impl<W: Write> Write for Scrubbed<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        self.0.write_all(scrub_urls(&text).as_bytes())?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::{scrub_urls, Scrubbed};
    use std::io::Write;

    #[test]
    fn request_error_hides_url() {
        let line = "WARN failed error=error sending request for url (https://hs.example/_matrix/client/v3/rooms/!a:example.org/members) kind=x";
        assert_eq!(
            scrub_urls(line),
            "WARN failed error=error sending request for url (…) kind=x"
        );
    }

    #[test]
    fn url_scrub_cuts_open_addresses() {
        assert_eq!(scrub_urls("INFO synced rooms=3"), "INFO synced rooms=3");
        assert_eq!(
            scrub_urls("a for url (https://x/@me:example.org"),
            "a for url (…"
        );
        assert_eq!(
            scrub_urls("for url (https://a) and for url (https://b)"),
            "for url (…) and for url (…)"
        );
    }

    #[test]
    fn span_fields_lose_address() {
        assert_eq!(
            scrub_urls(
                r#"send{method=GET uri="https://hs/_matrix/client/v3/rooms/!a:example.org/x"}: WARN x"#
            ),
            "send{method=GET uri=…}: WARN x"
        );
        assert_eq!(
            scrub_urls("x url=https://hs/@me:example.org/y status=500"),
            "x url=… status=500"
        );
        assert_eq!(scrub_urls("a curl=keep b"), "a curl=keep b");
        assert_eq!(scrub_urls(r#"uri="open"#), "uri=…");
    }

    #[test]
    fn reqwest_debug_drops_url() {
        assert_eq!(
            scrub_urls(
                r#"ERROR Error while sending request: Reqwest(reqwest::Error { kind: Request, url: "https://hs/_matrix/client/v3/rooms/!a:example.org/x", source: E })"#
            ),
            "ERROR Error while sending request: Reqwest(reqwest::Error { kind: Request, url: …, source: E })"
        );
    }

    #[test]
    fn matrix_ids_become_ellipses() {
        assert_eq!(
            scrub_urls(
                "WARN [403 / M_FORBIDDEN] User @a.b:example.org not in room !r_X:hs.org, kind=x"
            ),
            "WARN [403 / M_FORBIDDEN] User @… not in room !…, kind=x"
        );
        assert_eq!(
            scrub_urls("no event $Ab3_-x9QzKk7Lw2p here, alias #room:example.org:8448"),
            "no event $… here, alias #…"
        );
        assert_eq!(scrub_urls("[::1]:8448 host"), "[::1]:8448 host");
        assert_eq!(
            scrub_urls("room !7VZ9k_2GqQFpoXLbP0I2xXd3kJ2TN7qCxXAJkLU1nfg gone"),
            "room !… gone",
            "v12 room, no server"
        );
        assert_eq!(scrub_urls("by @alice:example.org. Then"), "by @…. Then");
        assert_eq!(scrub_urls("[@alice:example.org] x"), "[@…] x");
        assert_eq!(scrub_urls("at @a:[::1]:8448 now"), "at @… now");
    }

    #[test]
    fn event_ids_scrubbed_from_lines() {
        assert_eq!(
            scrub_urls("sent $Yi9qXzAb3_-k7Lw2pQ. Next"),
            "sent $…. Next"
        );
        assert_eq!(
            scrub_urls("x /redact/$Yi9qXzAb3_-k7Lw2pQ/txn y"),
            "x /redact/$…/txn y"
        );
    }

    // Event IDs of newer rooms and version 12 room IDs are 43 characters of base64.
    // One with no digit is cut, and so is a version 3 room's event ID,
    // whose base64 contains `+` and `/`.
    #[test]
    fn long_hash_scrubbed_any_form() {
        let no_digit = "YiqXzAbcdefghijklmnoPQRSTUVWXYZABCDEFGHIJKL";
        assert_eq!(no_digit.len(), 43);
        assert_eq!(
            scrub_urls(&format!("event ${no_digit} gone")),
            "event $… gone"
        );
        assert_eq!(scrub_urls(&format!("room !{no_digit}.")), "room !….");
        let v3 = "Kq7+Zx2vBp9WdLr4/Tn8sYc1HgFe5JuAo3XiVzMa6Rt";
        assert_eq!(v3.len(), 43);
        assert_eq!(scrub_urls(&format!("redact ${v3} now")), "redact $… now");
    }

    #[test]
    fn variable_or_path_stays() {
        for line in [
            "$HOME/.config/breve/x",
            "$XDG_RUNTIME_DIR",
            "cost $12345678/day",
        ] {
            assert_eq!(scrub_urls(line), line);
        }
    }

    #[test]
    fn sigil_words_stay() {
        for line in [
            "INFO synced rooms=3",
            "a@b c! #3 done",
            "cost $5 and mail me@home",
            "x=!true @ y",
        ] {
            assert_eq!(scrub_urls(line), line);
        }
    }

    #[test]
    fn non_utf8_bytes_scrubbed() {
        let mut out = Scrubbed(Vec::new());
        out.write_all(b"\xff error for url (https://hs/@me:example.org)\n")
            .expect("write");
        assert_eq!(
            String::from_utf8(out.0).expect("utf-8"),
            "\u{fffd} error for url (…)\n"
        );
    }

    #[test]
    fn urls_and_emails_scrubbed() {
        assert_eq!(
            scrub_urls("GET https://hs/_matrix/client/v3/rooms/!a:example.org/x failed"),
            "GET https://… failed"
        );
        assert_eq!(
            scrub_urls(
                r#"x url: Url { scheme: "https", path: "/rooms/!a:example.org" }, source: E"#
            ),
            "x url: …, source: E"
        );
        assert_eq!(
            scrub_urls("for url (https://hs/a(b)c) kind=x"),
            "for url (…) kind=x"
        );
        assert_eq!(
            scrub_urls("invite for alice.b+tag@mail.example.org. Done"),
            "invite for …@…. Done"
        );
        assert_eq!(
            scrub_urls("file:///home/x and a://b"),
            "file:///home/x and a://b"
        );
        assert_eq!(
            scrub_urls("invite for “bob@mail.example.org” sent"),
            "invite for “…@…” sent",
            "multibyte quotes"
        );
    }

    #[test]
    fn writer_scrubs_what_goes_through() {
        let mut out = Scrubbed(Vec::new());
        out.write_all(b"error for url (https://hs/@me:example.org)\n")
            .expect("write");
        assert_eq!(
            String::from_utf8(out.0).expect("utf-8"),
            "error for url (…)\n"
        );
    }
}
