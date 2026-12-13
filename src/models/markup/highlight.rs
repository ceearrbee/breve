//! Finds the styled ranges of a code block with a `GtkSourceView` buffer. The buffer applies the
//! Adwaita scheme as text tags, and each tag change starts a new range.

use gtk::prelude::*;
use sourceview::prelude::*;

use super::syntax::{Span, Style};

/// `language` is a `GtkSourceView` id. `None` if the language or scheme is unknown, or off the GTK
/// thread, where the library may not run. The ranges don't overlap.
pub(super) fn highlight(language: &str, code: &str, dark: bool) -> Option<Vec<Span>> {
    if !gtk::is_initialized_main_thread() {
        return None;
    }
    let language = sourceview::LanguageManager::default().language(language)?;
    let scheme = sourceview::StyleSchemeManager::default().scheme(if dark {
        "Adwaita-dark"
    } else {
        "Adwaita"
    })?;
    let buffer = sourceview::Buffer::new(None);
    buffer.set_highlight_matching_brackets(false);
    buffer.set_style_scheme(Some(&scheme));
    buffer.set_language(Some(&language));
    buffer.set_highlight_syntax(true);
    buffer.set_text(code);
    let (start, end) = buffer.bounds();
    buffer.ensure_highlight(&start, &end);
    Some(ranges(&buffer, code))
}

// Returns byte offsets into `code`. Ranges with the plain style are left out.
fn ranges(buffer: &sourceview::Buffer, code: &str) -> Vec<Span> {
    // A character offset in the buffer to a byte offset in the text.
    let bytes: Vec<usize> = code
        .char_indices()
        .map(|(at, _)| at)
        .chain(std::iter::once(code.len()))
        .collect();
    let byte_of = |iter: &gtk::TextIter| {
        usize::try_from(iter.offset())
            .ok()
            .and_then(|at| bytes.get(at).copied())
    };
    let mut spans = Vec::new();
    let mut from = buffer.start_iter();
    while !from.is_end() {
        let mut to = from;
        if !to.forward_to_tag_toggle(None::<&gtk::TextTag>) {
            to = buffer.end_iter();
        }
        let style = style_of(&from.tags());
        if let (Some(start), Some(end)) = (byte_of(&from), byte_of(&to)) {
            if style != Style::default() && start < end {
                spans.push(Span { start, end, style });
            }
        }
        from = to;
    }
    spans
}

// A tag later in the list has the higher priority.
fn style_of(tags: &[gtk::TextTag]) -> Style {
    let mut style = Style::default();
    for tag in tags {
        if tag.property::<bool>("foreground-set") {
            if let Some(color) = tag.property::<Option<gtk::gdk::RGBA>>("foreground-rgba") {
                style.color = Some(hex(&color));
            }
        }
        if tag.property::<bool>("weight-set") {
            style.bold = tag.property::<i32>("weight") >= 700;
        }
        if tag.property::<bool>("style-set") {
            style.italic = tag.property::<gtk::pango::Style>("style") == gtk::pango::Style::Italic;
        }
    }
    style
}

fn hex(color: &gtk::gdk::RGBA) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first"
    )]
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        channel(color.red()),
        channel(color.green()),
        channel(color.blue())
    )
}

#[cfg(test)]
mod tests;
