//! The About section shows the topic in three lines, rich if `m.topic` has an HTML part (MSC3765).
//! A link whose text isn't its URL also shows the URL, so link text can't hide its target.

use adw::prelude::*;

use super::{section, Data};
use crate::room_directory::RoomDirectoryDialog;

// Lines of the topic before Show More.
const LINES: i32 = 3;
// A topic longer than this, or with more lines than `LINES`, gets Show More.
const SHORT_CHARS: usize = 180;

impl RoomDirectoryDialog {
    pub(super) fn render_about(&self, slot: &gtk::Box, data: &Data) {
        let state = data.read_state();
        let html = state.and_then(|state| state.topic_html.clone());
        let plain = state
            .and_then(|state| state.topic.clone())
            .unwrap_or_else(|| data.room.topic.clone());
        if html.is_none() && plain.trim().is_empty() {
            super::clear(slot);
            slot.remove_css_class("directory-section");
            return;
        }
        let content = section(slot, &gettextrs::gettext("About"));
        let source = html.unwrap_or(plain);
        let markup = spell_out_links(&crate::models::topic_to_pango(&source));
        let label = gtk::Label::builder()
            .use_markup(true)
            .label(&markup)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .selectable(true)
            .build();
        let open = crate::room_directory::window::is_showing_all(self.is_wide(), data.about_open);
        set_open(&label, open);
        label.connect_activate_link(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, uri| {
                crate::support::uri::open_link_from(&dialog, uri);
                glib::Propagation::Stop
            }
        ));
        content.append(&label);
        // A wide pane shows the whole topic, with nothing to collapse.
        if !self.is_wide() && needs_more(&markup) {
            let more = gtk::Button::builder()
                .label(more_words(data.about_open))
                .halign(gtk::Align::Start)
                .css_classes(["flat", "directory-more"])
                .build();
            more.connect_clicked(glib::clone!(
                #[weak]
                label,
                #[weak(rename_to = dialog)]
                self,
                move |button| {
                    let open = label.lines() == LINES;
                    set_open(&label, open);
                    button.set_label(&more_words(open));
                    dialog.update(dialog.current_details(), |data| data.about_open = open);
                }
            ));
            content.append(&more);
        }
    }
}

fn set_open(label: &gtk::Label, open: bool) {
    label.set_lines(if open { -1 } else { LINES });
    label.set_ellipsize(if open {
        gtk::pango::EllipsizeMode::None
    } else {
        gtk::pango::EllipsizeMode::End
    });
}

fn more_words(open: bool) -> String {
    if open {
        gettextrs::gettext("Show Less")
    } else {
        gettextrs::gettext("Show More")
    }
}

/// Counts the full link URLs too.
pub(crate) fn needs_more(markup: &str) -> bool {
    let shown = visible_text(markup);
    shown.chars().count() > SHORT_CHARS || shown.lines().count() > LINES as usize
}

/// Appends the URL of each link after its text, where the text isn't the URL. The input is
/// Pango markup, and the URL is escaped.
pub(crate) fn spell_out_links(markup: &str) -> String {
    const OPEN: &str = "<a href=\"";
    const CLOSE: &str = "</a>";
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(start) = rest.find(OPEN) {
        let after_href = &rest[start + OPEN.len()..];
        let Some(quote) = after_href.find('"') else {
            break;
        };
        let href = &after_href[..quote];
        let Some(tag_end) = after_href[quote..].find('>') else {
            break;
        };
        let body_start = quote + tag_end + 1;
        let Some(close) = after_href[body_start..].find(CLOSE) else {
            break;
        };
        let body = &after_href[body_start..body_start + close];
        let end = start + OPEN.len() + body_start + close + CLOSE.len();
        out.push_str(&rest[..end]);
        if visible_text(body) != unescape(href) {
            out.push_str(" (");
            out.push_str(href);
            out.push(')');
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn visible_text(markup: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for c in markup.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    unescape(text.trim())
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::{needs_more, spell_out_links};

    #[test]
    fn long_or_multiline_needs_more() {
        assert!(!needs_more("A short topic"));
        let link = format!(
            r#"<a href="https://example.org/{}">Site</a>"#,
            "x".repeat(200)
        );
        assert!(needs_more(&spell_out_links(&link)), "a long address counts");
        assert!(needs_more("one\ntwo\nthree\nfour"));
    }

    #[test]
    fn link_text_equal_url_unchanged() {
        let markup = r#"See <a href="https://a.org/x">https://a.org/x</a> now"#;
        assert_eq!(spell_out_links(markup), markup);
    }

    #[test]
    fn link_with_text_appends_url() {
        let markup = r#"<a href="https://evil.org/?a=1&amp;b=2">Official site</a> and more"#;
        assert_eq!(
            spell_out_links(markup),
            r#"<a href="https://evil.org/?a=1&amp;b=2">Official site</a> (https://evil.org/?a=1&amp;b=2) and more"#
        );
    }

    #[test]
    fn link_markup_counts_as_text() {
        let markup = r#"<a href="https://a.org"><b>https://a.org</b></a>"#;
        assert_eq!(spell_out_links(markup), markup);
        let other = r#"<a href="https://a.org"><b>a</b></a>"#;
        assert!(spell_out_links(other).ends_with("(https://a.org)"));
    }

    #[test]
    fn links_broken_markup_keep_text() {
        let markup = r#"<a href="https://a.org">A</a>, <a href="https://b.org">https://b.org</a>"#;
        assert_eq!(
            spell_out_links(markup),
            r#"<a href="https://a.org">A</a> (https://a.org), <a href="https://b.org">https://b.org</a>"#
        );
        let broken = r#"text <a href="https://a.org">no close"#;
        assert_eq!(spell_out_links(broken), broken);
        assert_eq!(spell_out_links("plain"), "plain");
    }
}
