use std::collections::HashMap;

// Links past this limit show their own text.
const MAX_TARGETS: usize = 64;
// Longest URL that gets a name and longest character reference that is decoded. A body can be
// 64 KB, and scanning from each start to the end of it grows quadratically.
const MAX_URL_LEN: usize = 2048;
const MAX_REFERENCE: usize = 12;

/// The two link-name settings plus the known name of each user and room the body links to.
#[derive(Debug, Default)]
pub(crate) struct LinkNames {
    user_names: bool,
    rooms: bool,
    names: HashMap<String, String>,
}

impl LinkNames {
    /// Resolves each `matrix.to` target as the GTK thread currently knows it.
    pub(crate) fn of(html: &str) -> Self {
        let user_names = crate::settings::SHOW_LINK_USER_NAMES.get();
        let rooms = crate::settings::SHOW_ROOM_NAMES_IN_LINKS.get();
        let mut names = HashMap::new();
        let mut tried = std::collections::HashSet::new();
        for target in targets(html) {
            // Look up each target once and stop at a limit. Resolving a room alias reads every
            // room on the GTK thread.
            if tried.len() >= MAX_TARGETS || !tried.insert(target.clone()) {
                continue;
            }
            let name = if target.starts_with('@') {
                user_names
                    .then(|| crate::matrix::user_display_name(&target))
                    .flatten()
            } else {
                rooms
                    .then(|| crate::matrix::room_display_name(&target))
                    .flatten()
            };
            if let Some(name) = name {
                names.insert(target, name);
            }
        }
        Self {
            user_names,
            rooms,
            names,
        }
    }

    pub(super) fn user(&self, user: &str) -> Option<String> {
        self.user_names
            .then(|| self.names.get(user).cloned())
            .flatten()
    }

    pub(super) fn room(&self, room: &str) -> Option<String> {
        self.rooms.then(|| self.names.get(room).cloned()).flatten()
    }
}

// Reads `href`s to match the renderer, with scheme and host in any letter case, an optional
// port and decoded character references. A URL ends at a quote, a bracket or a space.
fn targets(html: &str) -> impl Iterator<Item = String> + '_ {
    // ASCII lowercasing keeps byte offsets unchanged.
    let lower = html.to_ascii_lowercase();
    let starts: Vec<usize> = lower
        .match_indices("https://matrix.to")
        .map(|(at, _)| at)
        .collect();
    starts.into_iter().filter_map(move |at| {
        let rest = &html[at..];
        // Stop scanning past the longest URL. A longer one can't get a name on a link chip.
        let end = rest
            .char_indices()
            .take_while(|(at, _)| *at <= MAX_URL_LEN)
            .find(|(_, c)| matches!(c, '"' | '\'' | '<' | '>') || c.is_whitespace())
            .map(|(at, _)| at)
            .or((rest.len() <= MAX_URL_LEN).then_some(rest.len()))?;
        super::matrix_to_target(&decode_references(&rest[..end]))
    })
}

// Decodes numeric references (`&#64;`, `&#x40;`) and the named ones for `&`, `@`, `#`, `!` and
// `:`. Other references stay as they are.
fn decode_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let decoded = tail
            .char_indices()
            .take_while(|(at, _)| *at < MAX_REFERENCE)
            .find(|(_, c)| *c == ';')
            .map(|(at, _)| at)
            .and_then(|end| {
                let name = &tail[1..end];
                let c = match name {
                    "amp" => Some('&'),
                    "commat" => Some('@'),
                    "num" => Some('#'),
                    "excl" => Some('!'),
                    "colon" => Some(':'),
                    _ => {
                        let number = name.strip_prefix('#')?;
                        let code = match number.strip_prefix(['x', 'X']) {
                            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                            None => number.parse().ok()?,
                        };
                        char::from_u32(code)
                    }
                }?;
                Some((c, end + 1))
            });
        if let Some((c, used)) = decoded {
            out.push(c);
            rest = &tail[used..];
        } else {
            out.push('&');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn matrix_to_targets_found() {
        let html = r#"<a href="https://matrix.to/#/@alice:example.org">x</a> and
            <a href='https://matrix.to/#/%23room:example.org?via=a&amp;via=b'>y</a>
            <a href="https://evil.example/https://matrix.to/#/@no:example.org">z</a>"#;
        let found: Vec<String> = super::targets(html).collect();
        assert!(found.contains(&"@alice:example.org".to_owned()));
        assert!(found.contains(&"#room:example.org".to_owned()));
        let names = super::LinkNames {
            user_names: true,
            rooms: false,
            names: [
                ("@alice:example.org".to_owned(), "Alice".to_owned()),
                ("#room:example.org".to_owned(), "Room".to_owned()),
            ]
            .into(),
        };
        assert_eq!(names.user("@alice:example.org").as_deref(), Some("Alice"));
        assert_eq!(names.room("#room:example.org"), None, "the setting is off");
        assert_eq!(names.user("@bob:example.org"), None);
    }

    #[test]
    fn other_link_forms_found() {
        let html = r#"<a href="HTTPS://Matrix.To/#/@alice:example.org">a</a>
            <a href="https://matrix.to:443/#/@bob:example.org">b</a>
            <a href="https://matrix.to/#/&#64;carol:example.org">c</a>
            <a href="https://matrix.to/#/&commat;dave:example.org">d</a>
            <a href="https://matrix.to/#/&#x40;erin:example.org?via=a&amp;via=b">e</a>
            <a href="https://matrix.to.evil/#/@no:example.org">f</a>"#;
        let found: Vec<String> = super::targets(html).collect();
        for user in [
            "@alice:example.org",
            "@bob:example.org",
            "@carol:example.org",
            "@dave:example.org",
            "@erin:example.org",
        ] {
            assert!(found.contains(&user.to_owned()), "{user}: {found:?}");
        }
        assert!(!found.contains(&"@no:example.org".to_owned()));
    }

    #[test]
    fn unknown_reference_left_literal() {
        assert_eq!(super::decode_references("a&b &zz; &#x40;"), "a&b &zz; @");
        assert_eq!(super::decode_references("&#xZZ; &;"), "&#xZZ; &;");
        // Don't cut in the middle of a multi-byte character at the limit.
        assert_eq!(super::decode_references("&ééééééé;"), "&ééééééé;");
    }

    #[test]
    fn long_unclosed_body_scans_cheaply() {
        let started = std::time::Instant::now();
        let ampersands = format!("https://matrix.to/#/{}", "&".repeat(64 * 1024));
        assert_eq!(super::targets(&ampersands).count(), 0);
        let starts = "https://matrix.to/".repeat(3500);
        assert_eq!(super::targets(&starts).count(), 0);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }
}
