//! Optional live formatting for the composer. The buffer still holds Markdown, and this code paints
//! what it means and fades the markers. [`spans`] is a pure tokenizer and the rest moves tags.

use gtk::prelude::*;

use super::helpers::next_stops;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Style {
    Bold,
    Italic,
    Strike,
    Code,
    Quote,
    Heading,
    Link,
    Marker,
}

impl Style {
    fn tag_name(self) -> &'static str {
        match self {
            Self::Bold => "wysiwyg-bold",
            Self::Italic => "wysiwyg-italic",
            Self::Strike => "wysiwyg-strike",
            Self::Code => "wysiwyg-code",
            Self::Quote => "wysiwyg-quote",
            Self::Heading => "wysiwyg-heading",
            Self::Link => "wysiwyg-link",
            Self::Marker => "wysiwyg-marker",
        }
    }

    const ALL: [Self; 8] = [
        Self::Bold,
        Self::Italic,
        Self::Strike,
        Self::Code,
        Self::Quote,
        Self::Heading,
        Self::Link,
        Self::Marker,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Span {
    pub start: i32,
    pub end: i32,
    pub style: Style,
}

const INLINE: [(&str, Style); 4] = [
    ("**", Style::Bold),
    ("~~", Style::Strike),
    ("*", Style::Italic),
    ("_", Style::Italic),
];

/// The styled spans of `text`, in character offsets and in no order. An unclosed marker
/// styles nothing: half-typed formatting is normal. Code wins over emphasis inside it.
pub(super) fn spans(text: &str) -> Vec<Span> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans = Vec::new();
    let mut index = 0usize;
    let mut at_line_start = true;
    let mut link_scan: Option<LinkScan> = None;
    while index < chars.len() {
        // The first characters of the five kinds differ, so the order of the tries is free.
        if at_line_start {
            if let Some(end) = line_at(&chars, index, &mut spans) {
                index = end;
                continue;
            }
        }
        let next = code_at(&chars, index, &mut spans)
            .or_else(|| html_at(&chars, index, &mut spans))
            .or_else(|| link_at(&chars, index, &mut link_scan, &mut spans))
            .or_else(|| inline_at(&chars, index, &mut spans));
        if let Some(end) = next {
            index = end;
            at_line_start = false;
        } else {
            at_line_start = chars[index] == '\n';
            index += 1;
        }
    }
    spans
}

fn code_at(chars: &[char], index: usize, spans: &mut Vec<Span>) -> Option<usize> {
    if chars[index] != '`' {
        return None;
    }
    let fence = fence_len(chars, index);
    let close = find_run(chars, index + fence, fence)?;
    push(spans, index, close + fence, Style::Code);
    push(spans, index, index + fence, Style::Marker);
    push(spans, close, close + fence, Style::Marker);
    Some(close + fence)
}

fn line_at(chars: &[char], index: usize, spans: &mut Vec<Span>) -> Option<usize> {
    let (marker, style) = line_marker(chars, index)?;
    let end = line_end(chars, index);
    push(spans, index, end, style);
    push(spans, index, index + marker, Style::Marker);
    Some(end)
}

// A raw HTML tag (`<u>`, `<font color="…">`) has an effect Markdown lacks. The tag fades.
fn html_at(chars: &[char], index: usize, spans: &mut Vec<Span>) -> Option<usize> {
    let end = html_tag_at(chars, index)?;
    push(spans, index, end, Style::Marker);
    Some(end)
}

fn link_at(
    chars: &[char],
    index: usize,
    scan: &mut Option<LinkScan>,
    spans: &mut Vec<Span>,
) -> Option<usize> {
    if chars[index] != '[' {
        return None;
    }
    let scan = scan.get_or_insert_with(|| LinkScan::of(chars));
    let (text_start, text_end, close_end) = link_bounds(chars, index, scan)?;
    push(spans, index, close_end, Style::Marker);
    push(spans, text_start, text_end, Style::Link);
    Some(close_end)
}

fn inline_at(chars: &[char], index: usize, spans: &mut Vec<Span>) -> Option<usize> {
    let (marker, style) = inline_marker(chars, index)?;
    let close = find_run(chars, index + marker, marker)?;
    push(spans, index + marker, close, style);
    push(spans, index, index + marker, Style::Marker);
    push(spans, close, close + marker, Style::Marker);
    Some(close + marker)
}

fn push(spans: &mut Vec<Span>, start: usize, end: usize, style: Style) {
    if end <= start {
        return;
    }
    let (Ok(start), Ok(end)) = (i32::try_from(start), i32::try_from(end)) else {
        return;
    };
    spans.push(Span { start, end, style });
}

fn fence_len(chars: &[char], index: usize) -> usize {
    let run = chars[index..]
        .iter()
        .take_while(|c| **c == '`')
        .count()
        .min(3);
    if run == 3 {
        3
    } else {
        1
    }
}

fn find_run(chars: &[char], from: usize, len: usize) -> Option<usize> {
    if from >= chars.len() {
        return None;
    }
    let marker: Vec<char> = chars.get(from.saturating_sub(len)..from)?.to_vec();
    (from..=chars.len().saturating_sub(len)).find(|start| chars[*start..*start + len] == marker[..])
}

fn line_marker(chars: &[char], index: usize) -> Option<(usize, Style)> {
    match chars.get(index)? {
        '>' => Some((1, Style::Quote)),
        '#' => {
            let hashes = chars[index..].iter().take_while(|c| **c == '#').count();
            let heading = (1..=6).contains(&hashes) && chars.get(index + hashes) == Some(&' ');
            heading.then_some((hashes, Style::Heading))
        }
        _ => None,
    }
}

fn line_end(chars: &[char], index: usize) -> usize {
    chars[index..]
        .iter()
        .position(|c| *c == '\n')
        .map_or(chars.len(), |offset| index + offset)
}

fn inline_marker(chars: &[char], index: usize) -> Option<(usize, Style)> {
    INLINE.into_iter().find_map(|(marker, style)| {
        let marker: Vec<char> = marker.chars().collect();
        (chars.len() >= index + marker.len() && chars[index..index + marker.len()] == marker[..])
            .then_some((marker.len(), style))
    })
}

fn html_tag_at(chars: &[char], index: usize) -> Option<usize> {
    if chars.get(index) != Some(&'<') {
        return None;
    }
    let first = index + usize::from(chars.get(index + 1) == Some(&'/')) + 1;
    if !chars.get(first)?.is_ascii_alphabetic() {
        return None;
    }
    (first..chars.len())
        .find(|i| chars[*i] == '>' || chars[*i] == '<')
        .filter(|i| chars[*i] == '>')
        .map(|i| i + 1)
}

// The next `]` and `)` after each index of a text. Scanning from every `[` of a long line
// would cost one pass over the line per `[`.
struct LinkScan {
    close: Vec<usize>,
    paren: Vec<usize>,
}

impl LinkScan {
    fn of(chars: &[char]) -> Self {
        Self {
            close: next_stops(chars, &[']']),
            paren: next_stops(chars, &[')']),
        }
    }
}

fn link_bounds(chars: &[char], index: usize, scan: &LinkScan) -> Option<(usize, usize, usize)> {
    if chars.get(index) != Some(&'[') {
        return None;
    }
    let close = *scan.close.get(index + 1)?;
    if chars.get(close) != Some(&']') || chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = *scan.paren.get(close + 2)?;
    if chars.get(end) != Some(&')') {
        return None;
    }
    Some((index + 1, close, end + 1))
}

fn marker_color() -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::new(0.5, 0.5, 0.5, 1.0)
}

pub(super) fn install(buffer: &gtk::TextBuffer) {
    let table = buffer.tag_table();
    for style in Style::ALL {
        if table.lookup(style.tag_name()).is_some() {
            continue;
        }
        let tag = gtk::TextTag::builder().name(style.tag_name()).build();
        match style {
            Style::Bold | Style::Heading => tag.set_weight(700),
            Style::Italic => tag.set_style(gtk::pango::Style::Italic),
            Style::Strike => tag.set_strikethrough(true),
            Style::Code => tag.set_family(Some("monospace")),
            Style::Quote => {
                tag.set_style(gtk::pango::Style::Italic);
                tag.set_left_margin(12);
            }
            Style::Link => tag.set_underline(gtk::pango::Underline::Single),
            Style::Marker => tag.set_foreground_rgba(Some(&marker_color())),
        }
        table.add(&tag);
    }
    repaint(buffer);
}

pub(super) fn repaint(buffer: &gtk::TextBuffer) {
    let (start, end) = buffer.bounds();
    repaint_text(buffer, &buffer.text(&start, &end, true));
}

/// [`repaint`] with the buffer's `text`, hidden characters included, already read.
pub(super) fn repaint_text(buffer: &gtk::TextBuffer, text: &str) {
    let found = if crate::settings::COMPOSER_WYSIWYG.get() {
        spans(text)
    } else {
        Vec::new()
    };
    for style in Style::ALL {
        let ranges: Vec<(i32, i32)> = found
            .iter()
            .filter(|span| span.style == style)
            .map(|span| (span.start, span.end))
            .collect();
        set_tag_ranges(buffer, style.tag_name(), &ranges);
    }
}

/// Makes the tag `name` cover exactly `wanted`, touching the buffer only where that changes
/// something. GTK lays out every line again under a removed size tag, even where the tag
/// wasn't. A removal over the whole buffer on each key therefore delayed the field's growth.
pub(super) fn set_tag_ranges(buffer: &gtk::TextBuffer, name: &str, wanted: &[(i32, i32)]) {
    let Some(tag) = buffer.tag_table().lookup(name) else {
        return;
    };
    let wanted = merged(wanted);
    let current = tag_ranges(buffer, &tag);
    if current == wanted {
        return;
    }
    let at = |offset: i32| buffer.iter_at_offset(offset);
    for (start, end) in current {
        buffer.remove_tag(&tag, &at(start), &at(end));
    }
    for (start, end) in wanted {
        buffer.apply_tag(&tag, &at(start), &at(end));
    }
}

fn tag_ranges(buffer: &gtk::TextBuffer, tag: &gtk::TextTag) -> Vec<(i32, i32)> {
    let mut ranges = Vec::new();
    let mut iter = buffer.start_iter();
    loop {
        if !iter.starts_tag(Some(tag)) && !iter.forward_to_tag_toggle(Some(tag)) {
            break;
        }
        let start = iter.offset();
        iter.forward_to_tag_toggle(Some(tag));
        ranges.push((start, iter.offset()));
        if iter.is_end() {
            break;
        }
    }
    ranges
}

/// `ranges` in a tag's stored form: sorted, no empty range, overlapping or touching ranges merged.
pub(super) fn merged(ranges: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut sorted: Vec<(i32, i32)> = ranges
        .iter()
        .copied()
        .filter(|(start, end)| start < end)
        .collect();
    sorted.sort_unstable();
    let mut out: Vec<(i32, i32)> = Vec::with_capacity(sorted.len());
    for (start, end) in sorted {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{merged, spans, Span, Style};

    #[test]
    fn ranges_merge_as_tag_holds() {
        assert_eq!(
            merged(&[(5, 7), (0, 2), (2, 3), (6, 9), (4, 4)]),
            vec![(0, 3), (5, 9)]
        );
        assert!(merged(&[]).is_empty());
    }

    fn styled(text: &str, style: Style) -> Vec<(i32, i32)> {
        let mut found: Vec<(i32, i32)> = spans(text)
            .into_iter()
            .filter(|span| span.style == style)
            .map(|Span { start, end, .. }| (start, end))
            .collect();
        found.sort_unstable();
        found
    }

    #[test]
    fn emphasis_styled_markers_dimmed() {
        assert_eq!(styled("a **b** c", Style::Bold), vec![(4, 5)]);
        assert_eq!(styled("a **b** c", Style::Marker), vec![(2, 4), (5, 7)]);
        assert_eq!(styled("_i_", Style::Italic), vec![(1, 2)]);
        assert_eq!(styled("*i*", Style::Italic), vec![(1, 2)]);
        assert_eq!(styled("~~x~~", Style::Strike), vec![(2, 3)]);
        assert!(styled("**b**", Style::Italic).is_empty());
    }

    #[test]
    fn half_typed_formatting_styles_nothing() {
        assert!(styled("**not closed yet", Style::Bold).is_empty());
        assert!(styled("`open", Style::Code).is_empty());
        assert!(styled("[text](unfinished", Style::Link).is_empty());
        assert!(styled("****", Style::Bold).is_empty());
    }

    #[test]
    fn code_wins_over_inner_emphasis() {
        assert_eq!(styled("`a *b* c`", Style::Code), vec![(0, 9)]);
        assert!(styled("`a *b* c`", Style::Italic).is_empty());
        assert_eq!(styled("```\none\n```", Style::Code), vec![(0, 11)]);
    }

    #[test]
    fn quotes_headings_end_at_line() {
        assert_eq!(styled("> quoted\nplain", Style::Quote), vec![(0, 8)]);
        assert_eq!(styled("## Title\nplain", Style::Heading), vec![(0, 8)]);
        assert!(styled("a > b", Style::Quote).is_empty());
        assert!(styled("#nospace", Style::Heading).is_empty());
        assert!(styled("####### too many", Style::Heading).is_empty());
        assert_eq!(styled("x\n> q", Style::Quote), vec![(2, 5)]);
    }

    #[test]
    fn line_start_resets_after_span() {
        assert_eq!(styled("> a\n> b", Style::Quote), vec![(0, 3), (4, 7)]);
        assert!(styled("**b**> q", Style::Quote).is_empty());
        assert!(styled("`c`# h", Style::Heading).is_empty());
        assert_eq!(styled("`c`\n# h", Style::Heading), vec![(4, 7)]);
    }

    #[test]
    fn link_styles_text_dims_rest() {
        assert_eq!(
            styled("see [here](https://a.test)", Style::Link),
            vec![(5, 9)]
        );
        assert_eq!(
            styled("see [here](https://a.test)", Style::Marker),
            vec![(4, 26)]
        );
    }

    #[test]
    fn raw_html_tags_recede() {
        assert_eq!(styled("<u>under</u>", Style::Marker), vec![(0, 3), (8, 12)]);
        assert_eq!(
            styled(r##"<font color="#c0392b">red</font>"##, Style::Marker),
            vec![(0, 22), (25, 32)]
        );
        assert!(styled("2 < 3 and 4 > 3", Style::Marker).is_empty());
        assert!(styled("<not a tag", Style::Marker).is_empty());
    }

    // Each keystroke styles the whole composer, so an unclosed link must cost one text pass.
    #[test]
    fn long_bracket_line_scans_quickly() {
        let started = std::time::Instant::now();
        assert!(spans(&"[".repeat(60_000)).is_empty());
        assert!(spans(&format!("{}]", "[".repeat(60_000))).is_empty());
        assert!(spans(&"[a](".repeat(15_000)).is_empty());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "scan took {:?}",
            started.elapsed()
        );
        assert_eq!(
            styled("[[ [here](https://a.test)", Style::Link),
            vec![(1, 8)]
        );
        assert!(styled("[a] (b)", Style::Link).is_empty());
        assert!(styled("[a](b", Style::Link).is_empty());
    }

    #[test]
    fn plain_or_empty_no_spans() {
        assert!(spans("just a normal message").is_empty());
        assert!(spans("").is_empty());
        assert_eq!(styled("é **b**", Style::Bold), vec![(4, 5)]);
    }
}
