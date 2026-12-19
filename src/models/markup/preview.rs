/// One line of Pango markup. Empty if the body renders to nothing.
pub(crate) fn preview_markup(html: &str) -> String {
    super::one_line(&super::mention_avatars::without_links(
        &super::html_to_pango_with(
            html,
            false,
            super::current_look(),
            None,
            super::CodeColors::Off,
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::preview_markup;

    #[test]
    fn preview_maps_emphasis_flattens_links() {
        assert_eq!(
            preview_markup("<em>italic</em> and <strong>bold</strong>"),
            "<i>italic</i> and <b>bold</b>"
        );
        assert_eq!(
            preview_markup(r#"see <a href="https://a.example">the site</a>"#),
            "see the site (a.example)"
        );
        assert_eq!(
            preview_markup("<del>old</del> <code>x</code>"),
            "<s>old</s> <tt>x</tt>"
        );
    }

    #[test]
    fn paragraphs_join_text_escaped() {
        assert_eq!(preview_markup("<p>one</p><p>two</p>"), "one two");
        assert_eq!(preview_markup("a &lt; b &amp; c"), "a &lt; b &amp; c");
        assert_eq!(preview_markup("<p> </p>"), "");
    }

    #[test]
    fn mention_is_bold_text() {
        let markup = preview_markup(r#"hi <a href="https://matrix.to/#/@bob:example.org">Bob</a>"#);
        assert!(markup.starts_with("hi <span"), "{markup}");
        assert!(!markup.contains("<a "), "{markup}");
        assert!(
            gtk::pango::parse_markup(&markup, '\0').is_ok(),
            "valid markup: {markup}"
        );
    }
}
