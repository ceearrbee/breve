use super::plain::push_escaped;
use crate::domain::web_links::find_links;

/// Appends `text`, escaped for Pango, with each link in an `<a href>`. Returns whether
/// `text` held a link.
pub(crate) fn linkify_into(out: &mut String, text: &str) -> bool {
    let links = find_links(text);
    let mut at = 0;
    for link in &links {
        push_escaped(out, &text[at..link.start]);
        out.push_str("<a href=\"");
        push_escaped(out, &link.href);
        out.push_str("\">");
        push_escaped(out, &text[link.start..link.end]);
        out.push_str("</a>");
        at = link.end;
    }
    push_escaped(out, &text[at..]);
    !links.is_empty()
}

#[cfg(test)]
mod tests {
    use super::linkify_into;

    #[test]
    fn markup_escapes_text_and_address() {
        let mut out = String::new();
        assert!(linkify_into(&mut out, "a < b https://a.example/?x=1&y=2"));
        assert_eq!(
            out,
            r#"a &lt; b <a href="https://a.example/?x=1&amp;y=2">https://a.example/?x=1&amp;y=2</a>"#
        );
        let mut plain = String::new();
        assert!(!linkify_into(&mut plain, "a < b"));
        assert_eq!(plain, "a &lt; b");
    }
}
