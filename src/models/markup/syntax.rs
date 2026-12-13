//! Pure part of code block syntax coloring, with no GTK.
//! [`super::highlight`] finds the styled ranges that [`colored_markup`] turns into Pango markup.

use super::plain::push_escaped;

/// Largest block that gets colors. The highlighter runs on the GTK thread.
pub(super) const MAX_BYTES: usize = 16 * 1024;
pub(super) const MAX_LINES: usize = 500;
/// Regex rules run per line. One long line is slow.
pub(super) const MAX_LINE_BYTES: usize = 4 * 1024;

/// A text buffer treats NUL as the end. Code containing one stays plain.
pub(super) fn within_cap(code: &str) -> bool {
    code.len() <= MAX_BYTES
        && !code.contains('\0')
        && code.lines().count() <= MAX_LINES
        && code.lines().all(|line| line.len() <= MAX_LINE_BYTES)
}

// Fence names mapped to `GtkSourceView` language ids.
const ALIASES: [(&str, &str); 24] = [
    ("py", "python3"),
    ("python", "python3"),
    ("javascript", "js"),
    ("node", "js"),
    ("ts", "typescript"),
    ("tsx", "typescript-jsx"),
    ("bash", "sh"),
    ("shell", "sh"),
    ("zsh", "sh"),
    ("console", "sh"),
    ("c++", "cpp"),
    ("cxx", "cpp"),
    ("c#", "c-sharp"),
    ("cs", "c-sharp"),
    ("csharp", "c-sharp"),
    ("dockerfile", "docker"),
    ("rs", "rust"),
    ("yml", "yaml"),
    ("md", "markdown"),
    ("rb", "ruby"),
    ("golang", "go"),
    ("htm", "html"),
    ("patch", "diff"),
    ("tex", "latex"),
];

/// Reads the `language-xxx` entry of the Matrix spec from a `<code>` class. `None` when no entry
/// names a plain identifier.
pub(super) fn language_of_class(class: &str) -> Option<String> {
    let name = class
        .split_whitespace()
        .find_map(|entry| entry.strip_prefix("language-"))?
        .to_ascii_lowercase();
    let plain = !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '-' | '_' | '.'));
    plain.then(|| {
        ALIASES
            .iter()
            .find(|(alias, _)| *alias == name)
            .map_or(name.clone(), |(_, id)| (*id).to_owned())
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Style {
    /// `#rrggbb`.
    pub(super) color: Option<String>,
    pub(super) bold: bool,
    pub(super) italic: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) style: Style,
}

/// Skips a span that overlaps the previous one, runs past the end or splits a character.
pub(super) fn colored_markup(
    code: &str,
    spans: &[Span],
    recolor: impl Fn(&str) -> String,
) -> String {
    let mut out = String::with_capacity(code.len() + spans.len() * 24);
    let mut at = 0;
    for span in spans {
        let usable = span.start >= at
            && span.start < span.end
            && span.end <= code.len()
            && code.is_char_boundary(span.start)
            && code.is_char_boundary(span.end);
        if !usable {
            continue;
        }
        push_escaped(&mut out, &code[at..span.start]);
        push_span(&mut out, &code[span.start..span.end], &span.style, &recolor);
        at = span.end;
    }
    push_escaped(&mut out, &code[at..]);
    out
}

fn push_span(out: &mut String, text: &str, style: &Style, recolor: &impl Fn(&str) -> String) {
    if *style == Style::default() {
        push_escaped(out, text);
        return;
    }
    out.push_str("<span");
    if let Some(color) = &style.color {
        out.push_str(" foreground=\"");
        push_escaped(out, &recolor(color));
        out.push('"');
    }
    if style.bold {
        out.push_str(" weight=\"bold\"");
    }
    if style.italic {
        out.push_str(" style=\"italic\"");
    }
    out.push('>');
    push_escaped(out, text);
    out.push_str("</span>");
}

#[cfg(test)]
mod tests;
