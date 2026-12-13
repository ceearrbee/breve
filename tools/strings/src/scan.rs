// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Finds each string literal that a `gettext` call marks, in Rust and Blueprint. The scan lexes the file,
//! skips comments and keeps only a literal in the argument place that `xgettext` extracts.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Rust,
    Blueprint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    pub span: std::ops::Range<usize>,
    pub line: usize,
    pub column: usize,
    pub value: String,
    /// Second form of a plural call; the literal before it in [`marked`] is its first form.
    pub plural: bool,
}

enum Token {
    Ident(String),
    Punct(char),
    Str(Literal),
}

pub fn marked(lang: Lang, source: &str) -> Vec<Literal> {
    let tokens = lex(lang, source);
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let Token::Ident(name) = token else { continue };
        let Some(places) = argument_places(lang, name) else {
            continue;
        };
        if !matches!(tokens.get(index + 1), Some(Token::Punct('('))) {
            continue;
        }
        let args = literal_arguments(&tokens[index + 2..]);
        found.extend(places.iter().enumerate().filter_map(|(form, &place)| {
            args.get(place).map(|lit| Literal {
                plural: form == 1,
                ..(*lit).clone()
            })
        }));
    }
    found
}

fn argument_places(lang: Lang, name: &str) -> Option<&'static [usize]> {
    match (lang, name) {
        (Lang::Rust, "gettext" | "N_") | (Lang::Blueprint, "_") => Some(&[0]),
        (Lang::Rust, "ngettext") => Some(&[0, 1]),
        (Lang::Rust, "pgettext") | (Lang::Blueprint, "C_") => Some(&[1]),
        (Lang::Rust, "npgettext") => Some(&[1, 2]),
        _ => None,
    }
}

fn literal_arguments(tokens: &[Token]) -> Vec<&Literal> {
    let mut args = Vec::new();
    let mut rest = tokens.iter();
    while let Some(Token::Str(lit)) = rest.next() {
        args.push(lit);
        if !matches!(rest.next(), Some(Token::Punct(','))) {
            break;
        }
    }
    args
}

struct Lexer<'a> {
    source: &'a str,
    pos: usize,
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.source[self.pos..].chars().nth(ahead)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn rest(&self) -> &str {
        &self.source[self.pos..]
    }

    fn place(&self, offset: usize) -> (usize, usize) {
        let before = &self.source[..offset];
        let line_start = before.rfind('\n').map_or(0, |at| at + 1);
        (
            before.matches('\n').count() + 1,
            before[line_start..].chars().count(),
        )
    }

    fn skip_block_comment(&mut self) {
        let mut depth = 0usize;
        while !self.rest().is_empty() {
            if self.rest().starts_with("/*") {
                depth += 1;
                self.pos += 2;
            } else if self.rest().starts_with("*/") {
                self.pos += 2;
                depth -= 1;
                if depth == 0 {
                    return;
                }
            } else {
                self.bump();
            }
        }
    }

    // A quoted string whose opening `quote` is next. `None` when it doesn't close, which leaves
    // the rest of the file unread.
    fn quoted(&mut self, start: usize, quote: char, continuation: bool) -> Option<Literal> {
        self.bump();
        let mut value = String::new();
        loop {
            match self.bump()? {
                '\\' => escape(self, &mut value, continuation)?,
                c if c == quote => break,
                c => value.push(c),
            }
        }
        Some(self.literal(start, value))
    }

    fn raw(&mut self, start: usize) -> Option<Literal> {
        let hashes = self.rest().chars().take_while(|&c| c == '#').count();
        self.pos += hashes;
        self.bump();
        let close = format!("\"{}", "#".repeat(hashes));
        let end = self.rest().find(&close)?;
        let value = self.rest()[..end].to_owned();
        self.pos += end + close.len();
        Some(self.literal(start, value))
    }

    fn literal(&self, start: usize, value: String) -> Literal {
        let (line, column) = self.place(start);
        Literal {
            span: start..self.pos,
            line,
            column,
            value,
            plural: false,
        }
    }

    fn skip_quote_mark(&mut self) {
        self.bump();
        if self.peek(0) == Some('\\') {
            self.bump();
            self.bump();
            while let Some(c) = self.bump() {
                if c == '\'' {
                    break;
                }
            }
        } else if self.peek(1) == Some('\'') {
            self.bump();
            self.bump();
        }
    }
}

fn escape(lexer: &mut Lexer<'_>, value: &mut String, continuation: bool) -> Option<()> {
    let c = lexer.bump()?;
    match c {
        'n' => value.push('\n'),
        't' => value.push('\t'),
        'r' => value.push('\r'),
        '0' => value.push('\0'),
        '\n' if continuation => {
            while lexer.peek(0).is_some_and(char::is_whitespace) {
                lexer.bump();
            }
        }
        'x' => {
            let hex: String = (0..2).filter_map(|_| lexer.bump()).collect();
            value.push(char::from(u8::from_str_radix(&hex, 16).ok()?));
        }
        'u' if lexer.peek(0) == Some('{') => {
            let close = lexer.rest().find('}')?;
            let hex = lexer.rest()[1..close].replace('_', "");
            lexer.pos += close + 1;
            value.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
        }
        other => value.push(other),
    }
    Some(())
}

fn is_ident(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

fn lex(lang: Lang, source: &str) -> Vec<Token> {
    let mut lexer = Lexer { source, pos: 0 };
    let mut tokens = Vec::new();
    while let Some(c) = lexer.peek(0) {
        let start = lexer.pos;
        if c.is_whitespace() {
            lexer.bump();
        } else if lexer.rest().starts_with("//") {
            let end = lexer.rest().find('\n').unwrap_or(lexer.rest().len());
            lexer.pos += end;
        } else if lexer.rest().starts_with("/*") {
            lexer.skip_block_comment();
        } else if c == '"' || (c == '\'' && lang == Lang::Blueprint) {
            match lexer.quoted(start, c, lang == Lang::Rust) {
                Some(lit) => tokens.push(Token::Str(lit)),
                None => break,
            }
        } else if c == '\'' {
            lexer.skip_quote_mark();
        } else if is_ident(c) {
            while lexer.peek(0).is_some_and(is_ident) {
                lexer.bump();
            }
            let word = &source[start..lexer.pos];
            if lang == Lang::Rust && prefixes_string(word, lexer.rest()) {
                let lit = if word.ends_with('r') {
                    lexer.raw(start)
                } else {
                    lexer.quoted(start, '"', true)
                };
                match (lit, word) {
                    (Some(lit), "r") => tokens.push(Token::Str(lit)),
                    (Some(_), _) => {}
                    (None, _) => break,
                }
            } else {
                tokens.push(Token::Ident(word.to_owned()));
            }
        } else {
            lexer.bump();
            tokens.push(Token::Punct(c));
        }
    }
    tokens
}

// Whether `word` prefixes a string literal at `rest` (like `r"` or `br"`), not a raw identifier.
fn prefixes_string(word: &str, rest: &str) -> bool {
    match word {
        "b" | "c" => rest.starts_with('"'),
        "r" | "br" | "cr" => rest.trim_start_matches('#').starts_with('"'),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(lang: Lang, source: &str) -> Vec<String> {
        marked(lang, source).into_iter().map(|l| l.value).collect()
    }

    #[test]
    fn only_marked_argument_is_kept() {
        let source = r#"
            let a = gettext("Open");
            let b = other("Open");
            let c = ngettext("One file", "{n} files", n);
            let d = pgettext("verb", "Close");
            let e = gettextrs::gettext("Path");
            const F: &str = N_("Table");
        "#;
        assert_eq!(
            values(Lang::Rust, source),
            ["Open", "One file", "{n} files", "Close", "Path", "Table"]
        );
    }

    #[test]
    fn comment_and_char_literal_ignored() {
        let source = r#"
            // gettext("in a comment")
            /* gettext("in a block /* nested */ comment") */
            let q = '"'; let e = '\''; fn f<'a>(x: &'a str) {}
            gettext("real")
        "#;
        assert_eq!(values(Lang::Rust, source), ["real"]);
    }

    #[test]
    fn escapes_and_continuation_resolve() {
        let source = "gettext(\"Say \\\"hi\\\" \\\n     now\\n\\u{e9}\")";
        assert_eq!(values(Lang::Rust, source), ["Say \"hi\" now\né"]);
    }

    #[test]
    fn raw_string_read_verbatim() {
        let source = r####"gettext(r#"a "quoted" \n word"#)"####;
        assert_eq!(values(Lang::Rust, source), [r#"a "quoted" \n word"#]);
    }

    #[test]
    fn variable_call_is_no_message() {
        assert!(values(Lang::Rust, "gettext(label); fn gettext(m: &str) {}").is_empty());
    }

    #[test]
    fn place_is_literal_line() {
        let source = "let x = 1;\nlet y = gettext(\n    \"Two\",\n);";
        let lit = &marked(Lang::Rust, source)[0];
        assert_eq!((lit.line, lit.column), (3, 4));
        assert_eq!(&source[lit.span.clone()], "\"Two\"");
    }

    #[test]
    fn blueprint_quotes_and_context() {
        let source = r#"
            title: _("Breve");
            label: C_("menu", 'It\'s');
            name: "not-marked";
        "#;
        assert_eq!(values(Lang::Blueprint, source), ["Breve", "It's"]);
    }

    #[test]
    fn unclosed_string_stops_scan() {
        assert!(values(Lang::Rust, "gettext(\"open").is_empty());
    }
}
