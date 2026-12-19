use super::super::{html_to_body, html_to_pango};
use super::{
    collapse_whitespace, href_allowed, render_node, safe_color, spoiler_bar_color, write_chip,
    Look, Render,
};

#[test]
fn author_colors_render_validated() {
    assert_eq!(
        html_to_pango(r##"<span data-mx-color="#ff0000">red</span>"##),
        r##"<span foreground="#ff0000">red</span>"##
    );
    assert_eq!(
        html_to_pango(r##"<font color="red" data-mx-bg-color="#eee">hi</font>"##),
        r##"<span foreground="red" background="#eee">hi</span>"##
    );
    assert_eq!(html_to_pango("<span>plain</span>"), "plain");
    // A bad or hostile value is dropped. A broken attribute fails the whole label.
    for hostile in [
        r#"<span data-mx-color="\" foreground=&quot;x">t</span>"#,
        r#"<span data-mx-color="url(javascript:alert(1))">t</span>"#,
        r##"<span data-mx-color="#ff00">t</span>"##,
        r#"<span data-mx-color="">t</span>"#,
    ] {
        assert_eq!(html_to_pango(hostile), "t", "for {hostile}");
    }
}

#[test]
fn unknown_color_name_is_dropped() {
    for html in [
        r#"<span data-mx-color="notacolor">x</span>"#,
        r"<font color=notacolor>x</font>",
        r#"<span data-mx-bg-color="foobar">x</span>"#,
        r##"<font bgcolor="foobar" color="#ff0000">x</font>"##,
    ] {
        let out = html_to_pango(html);
        assert!(
            !out.contains("notacolor") && !out.contains("foobar"),
            "{html} gave {out}"
        );
        assert!(
            gtk::pango::parse_markup(&out, '\0').is_ok(),
            "{html} gave {out}"
        );
    }
    assert_eq!(
        html_to_pango(r#"<span data-mx-color="notacolor">x</span>"#),
        "x"
    );
    assert_eq!(safe_color("notacolor"), None);
    assert_eq!(safe_color("foobar"), None);
    assert_eq!(safe_color("Red").as_deref(), Some("Red"));
}

#[test]
fn safe_color_accepts_valid_only() {
    assert_eq!(safe_color("#abc").as_deref(), Some("#abc"));
    assert_eq!(safe_color("#AABBCC").as_deref(), Some("#AABBCC"));
    assert_eq!(
        safe_color(" cornflowerblue ").as_deref(),
        Some("cornflowerblue")
    );
    assert_eq!(
        safe_color("#aabbccddeeff").as_deref(),
        Some("#aabbccddeeff")
    );
    // Reject lengths Pango doesn't parse (4 or 8 digits), non-hex digits, punctuation,
    // and spaces inside.
    assert_eq!(safe_color("#ff00"), None);
    assert_eq!(safe_color("#ff0000ff"), None);
    assert_eq!(safe_color("#gggggg"), None);
    assert_eq!(safe_color("rgb(1,2,3)"), None);
    assert_eq!(safe_color("light blue"), None);
    assert_eq!(safe_color(""), None);
}

#[test]
fn blocks_keep_their_shape() {
    assert_eq!(
        html_to_pango("before<pre><code>one\ntwo</code></pre>after"),
        "before\n<tt><tt>one\ntwo</tt></tt>\nafter"
    );
    assert_eq!(
        html_to_pango("<ol><li>one</li><li>two</li></ol>"),
        "1. one\n2. two"
    );
    assert_eq!(
        html_to_pango("<ul><li>one</li><li>two</li></ul>"),
        "• one\n• two"
    );
    assert_eq!(
        html_to_pango("<blockquote><p>said this</p><p>and this</p></blockquote>"),
        "❙ said this\n❙ and this"
    );
}

#[test]
fn block_whitespace_is_not_line() {
    assert_eq!(html_to_pango("<p>a</p>\n<p>b</p>"), "a\nb");
    assert_eq!(html_to_pango("<p>a</p><p>b</p>"), "a\nb");
    assert_eq!(html_to_pango("<p>a</p>\n\n  \n<p>b</p>"), "a\nb");
    assert_eq!(html_to_pango("<p>\n  a\n</p>"), "a");
    assert_eq!(
        html_to_pango("<div>\n<div>a</div>\n<div>b</div>\n</div>"),
        "a\nb"
    );
    assert_eq!(html_to_pango("a<br/>\n  b"), "a\nb");
    assert_eq!(html_to_pango("a\n\n\nb"), "a b");
    assert_eq!(
        html_to_pango("<ul>\n<li>one</li>\n<li>two</li>\n</ul>"),
        "• one\n• two"
    );
}

#[test]
fn space_beside_inline_run_survives() {
    assert_eq!(html_to_pango("a <b>b</b> c"), "a <b>b</b> c");
    assert_eq!(html_to_pango("<p>a <i>b</i>\n c</p>"), "a <i>b</i> c");
    assert_eq!(html_to_pango("<b>a</b> <b>b</b>"), "<b>a</b> <b>b</b>");
}

#[test]
fn code_fence_preserves_indent() {
    assert_eq!(
        html_to_pango("<pre><code>one\n  two</code></pre>"),
        // `<pre>` and the `<code>` in it each map to `<tt>`.
        "<tt><tt>one\n  two</tt></tt>"
    );
}

#[test]
fn collapse_whitespace_trims_on_request() {
    assert_eq!(collapse_whitespace("a  \n b", false, false), "a b");
    assert_eq!(collapse_whitespace(" a ", false, false), " a ");
    assert_eq!(collapse_whitespace(" a ", true, false), "a ");
    assert_eq!(collapse_whitespace(" a ", false, true), " a");
    assert_eq!(collapse_whitespace(" a ", true, true), "a");
    assert_eq!(collapse_whitespace("\n  ", false, false), " ");
    assert_eq!(collapse_whitespace("\n  ", true, false), "");
    assert_eq!(collapse_whitespace("", false, false), "");
}

#[test]
fn emphasis_maps_to_pango_tags() {
    assert_eq!(
        html_to_pango("<strong>bold</strong> and <em>italic</em>"),
        "<b>bold</b> and <i>italic</i>"
    );
    assert_eq!(html_to_pango("<code>x = 1</code>"), "<tt>x = 1</tt>");
}

#[test]
fn links_are_preserved_and_escaped() {
    assert_eq!(
        html_to_pango(r#"<a href="https://a.test/?x=1&y=2">site</a>"#),
        r#"<a href="https://a.test/?x=1&amp;y=2">site</a> (a.test)"#
    );
}

#[test]
fn bare_address_becomes_link() {
    assert_eq!(
        html_to_pango("<p>see <b>www.example.org</b> and ana@example.org</p>"),
        r#"see <b><a href="https://www.example.org">www.example.org</a></b> and <a href="mailto:ana@example.org">ana@example.org</a>"#
    );
}

#[test]
fn no_autolinks_in_links_code() {
    assert_eq!(
        html_to_pango(r#"<a href="https://a.test">see www.example.org</a>"#),
        r#"<a href="https://a.test">see www.example.org</a> (a.test)"#
    );
    assert_eq!(
        html_to_pango("<code>https://a.test</code>"),
        "<tt>https://a.test</tt>"
    );
    assert!(!html_to_pango("<pre><code>https://a.test\n</code></pre>").contains("<a "));
}

#[test]
fn mention_renders_name_chip() {
    // With no resolved name, the link's own text stays.
    assert_eq!(
        html_to_pango(r#"<a href="https://matrix.to/#/@bob:example.org">Bob</a>"#),
        r#"<a href="https://matrix.to/#/@bob:example.org" title="@bob:example.org"><span underline="none" weight="bold">@Bob</span></a>"#
    );
    assert_eq!(
        html_to_pango(r#"<a href="https://matrix.to/#/@bob:example.org">@bob:example.org</a>"#),
        r#"<a href="https://matrix.to/#/@bob:example.org" title="@bob:example.org"><span underline="none" weight="bold">@bob:example.org</span></a>"#
    );
    for inner in ["carol", "@carol"] {
        let mut out = String::new();
        write_chip(
            &mut out,
            "https://matrix.to/#/@carol:example.org",
            "@carol:example.org",
            inner,
            true,
        );
        let label = out
            .split(super::super::mention_avatars::SENTINEL)
            .nth(1)
            .expect("an avatar mark");
        assert!(label.starts_with("carol</span>"), "{out}");
    }
    // A `matrix.to` path on another host is an ordinary link, not a chip.
    for (spoof, host) in [
        (
            "https://evil.example/matrix.to/#/@bob:example.org",
            " (evil.example)",
        ),
        (
            "https://matrix.to.evil.example/#/@bob:example.org",
            " (matrix.to.evil.example)",
        ),
        ("http://matrix.to/#/@bob:example.org", ""),
    ] {
        let html = format!(r#"<a href="{spoof}">Bob</a>"#);
        assert_eq!(
            html_to_pango(&html),
            format!(r#"<a href="{spoof}">Bob</a>{host}"#),
            "{spoof}"
        );
    }
    assert_eq!(
        html_to_pango(r#"<a href="https://a.test">a.test</a>"#),
        r#"<a href="https://a.test">a.test</a>"#
    );
}

// A mark in a name would break the avatar count, and every mention in the message would lose its
// avatar.
#[test]
fn name_cannot_contain_avatar_mark() {
    use super::super::mention_avatars::SENTINEL;
    let mark = format!("a{SENTINEL}b");
    let label = super::mention_label(Some(mark), "x");
    assert!(!label.contains(SENTINEL), "{label:?}");
    assert_eq!(label, "a\u{FFFD}b");
    let mut room = String::new();
    super::super::plain::push_escaped(&mut room, &format!("#{SENTINEL}"));
    assert!(!room.contains(SENTINEL));
    // A mention with no name uses the link's own text, which is already escaped.
    assert_eq!(super::mention_label(None, "<b>x</b>"), "<b>x</b>");
}

#[test]
fn text_is_markup_escaped() {
    assert_eq!(html_to_pango("a < b && c"), "a &lt; b &amp;&amp; c");
}

#[test]
fn reply_fallback_is_dropped() {
    let html = "<mx-reply><blockquote>quoted</blockquote></mx-reply>actual";
    assert_eq!(html_to_pango(html), "actual");
}

#[test]
fn disallowed_tags_are_sanitized_away() {
    // The sanitizer drops <script>. Its text content remains.
    let out = html_to_pango("<script>alert(1)</script>safe");
    assert!(!out.contains("script"));
    assert!(out.contains("safe"));
}

#[test]
fn list_items_become_bullets() {
    let out = html_to_pango("<ul><li>one</li><li>two</li></ul>");
    assert!(out.contains("• one"));
    assert!(out.contains("• two"));
}

#[test]
fn spoilers_are_obscured_until_revealed() {
    let html = r"<span data-mx-spoiler>secret</span>";
    // Hidden, a spoiler link draws the text on a same-color bar, so it can be copied but not read.
    let hidden = html_to_pango(html);
    assert!(
        hidden.contains(r#"<a href="breve-spoiler">"#),
        "hidden: {hidden}"
    );
    assert!(
        hidden.contains(r##"background="#808080""##),
        "hidden: {hidden}"
    );
    assert!(hidden.contains("secret"));
    assert_eq!(html_to_body(html, true).markup, "secret");
}

#[test]
fn spoiler_reason_shows_while_hidden() {
    let html = r#"<span data-mx-spoiler="the ending">Vader is the father</span>"#;
    let hidden = html_to_pango(html);
    assert!(hidden.contains("(the ending)"), "hidden: {hidden}");
    assert_eq!(html_to_body(html, true).markup, "Vader is the father");
}

#[test]
fn image_uses_alt_or_title() {
    // Element custom emoji carry the shortcode in both alt and title.
    assert_eq!(
        html_to_pango(r#"<img data-mx-emoticon src="mxc://hs/abc" alt=":blob:" title=":blob:">"#),
        ":blob:"
    );
    assert_eq!(
        html_to_pango(r#"hi <img src="mxc://hs/abc" alt=":blob:"> there"#),
        "hi :blob: there"
    );
    // With no alt text, or a blank one, the title shows. The alt text wins otherwise.
    assert_eq!(
        html_to_pango(r#"<img src="mxc://hs/abc" title="A cat">"#),
        "A cat"
    );
    assert_eq!(
        html_to_pango(r#"<img src="mxc://hs/abc" alt=" " title="A cat">"#),
        "A cat"
    );
    assert_eq!(
        html_to_pango(r#"<img src="mxc://hs/abc" alt="one" title="two">"#),
        "one"
    );
}

#[test]
fn textless_image_shows_nothing() {
    assert_eq!(html_to_pango(r#"<img src="mxc://hs/abc">"#), "");
    assert_eq!(html_to_pango(r#"<img src="mxc://hs/abc" alt="">"#), "");
    assert_eq!(html_to_pango(r#"a<img src="mxc://hs/abc">b"#), "ab");
}

#[test]
fn image_alt_text_escaped() {
    let out = html_to_pango(r#"<img src="mxc://hs/abc" alt="a &lt;b&gt; &amp; c">"#);
    assert_eq!(out, "a &lt;b&gt; &amp; c");
    assert!(gtk::pango::parse_markup(&out, '\0').is_ok(), "{out}");
    let title = html_to_pango(r#"<img src="mxc://hs/abc" title="&lt;i&gt;x">"#);
    assert_eq!(title, "&lt;i&gt;x");
}

#[test]
fn heading_bold_and_ends_line() {
    for level in 1..=6 {
        let html = format!("<h{level}>Title</h{level}>after");
        assert_eq!(
            render_with(&html, Look::default()),
            "<b>Title</b>\nafter",
            "h{level}"
        );
    }
    assert_eq!(
        html_to_pango("<h2>One <i>two</i></h2><p>three</p>"),
        "<b>One <i>two</i></b>\nthree"
    );
    // An empty heading adds no tag, and a message of only that falls back to the plain body.
    assert_eq!(html_to_pango("<h1></h1>"), "");
    assert_eq!(html_to_pango("<h3> </h3>text"), "text");
}

fn render_with(html: &str, look: Look) -> String {
    let parsed = ruma_html::Html::parse(html);
    parsed.sanitize();
    let ctx = Render::plain(false, look);
    let mut out = String::new();
    for child in parsed.children() {
        render_node(&child, &ctx, &mut out);
    }
    out
}

#[test]
fn spoiler_bar_follows_given_look() {
    let light = Look::default();
    let dark = Look {
        dark: true,
        ..light
    };
    let contrast = Look {
        high_contrast: true,
        ..light
    };
    let contrast_dark = Look {
        high_contrast: true,
        dark: true,
    };
    assert_eq!(spoiler_bar_color(light), "#808080");
    assert_eq!(spoiler_bar_color(dark), "#808080");
    assert_eq!(spoiler_bar_color(contrast), "#000000");
    assert_eq!(spoiler_bar_color(contrast_dark), "#ffffff");
    let html = "<span data-mx-spoiler>secret</span>";
    for (look, bar) in [
        (light, "#808080"),
        (contrast, "#000000"),
        (contrast_dark, "#ffffff"),
    ] {
        let out = render_with(html, look);
        assert!(out.contains(&format!(r#"foreground="{bar}""#)), "{out}");
        assert!(out.contains(&format!(r#"background="{bar}""#)), "{out}");
    }
}

#[test]
fn author_colors_follow_look() {
    let html = r##"<span data-mx-color="#2a6fb0">x</span>"##;
    let light = render_with(html, Look::default());
    assert_eq!(light, r##"<span foreground="#2a6fb0">x</span>"##);
    let dark = render_with(
        html,
        Look {
            dark: true,
            ..Look::default()
        },
    );
    assert!(
        dark.contains("foreground=") && !dark.contains("#2a6fb0"),
        "{dark}"
    );
    let contrast = render_with(
        html,
        Look {
            high_contrast: true,
            ..Look::default()
        },
    );
    assert_eq!(contrast, "x");
}

// An attribute before `href` can hide a foreign scheme from the sanitizer.
#[test]
fn foreign_scheme_link_is_text() {
    for attr in ["class=\"x\"", "data-x=\"1\"", "download", "id=\"a\""] {
        let html = format!(r#"<a {attr} href="javascript:alert(1)">t</a>"#);
        assert_eq!(html_to_pango(&html), "t", "{attr}");
        assert!(
            !html_to_body(&html, true).markup.contains("javascript"),
            "{attr}"
        );
    }
    assert_eq!(
        html_to_pango(r#"<a class="x" href="file:///etc/passwd">f</a>"#),
        "f"
    );
    assert_eq!(
        html_to_pango(r#"<a href="https://example.org/">e</a>"#),
        r#"<a href="https://example.org/">e</a> (example.org)"#
    );
}

#[test]
fn only_allowed_link_schemes_pass() {
    for good in [
        "https://a.org",
        "http://a",
        "mailto:a@b.c",
        "matrix:u/a:b",
        "magnet:?xt=x",
        "ftp://a",
    ] {
        assert!(href_allowed(good), "{good}");
    }
    for bad in [
        "javascript:x",
        "JavaScript:x",
        " javascript:x",
        "file:///x",
        "breve-spoiler",
        "/relative",
        "#top",
        "data:text/html,x",
    ] {
        assert!(!href_allowed(bad), "{bad}");
    }
}

// `false` without a display. The test skips.
fn gtk_ready() -> bool {
    gtk::init().is_ok()
}

#[test]
fn known_language_gets_syntax_colors() {
    if !gtk_ready() {
        return;
    }
    let markup = html_to_pango("<pre><code class=\"language-rust\">fn main() {}\n</code></pre>");
    assert!(markup.contains("<span foreground=\"#"), "{markup}");
    assert!(
        markup.starts_with("<tt>") && markup.ends_with("</tt>"),
        "{markup}"
    );
    let (parsed, text, _) = gtk::pango::parse_markup(&markup, '\0').expect("valid markup");
    drop(parsed);
    assert_eq!(text.trim(), "fn main() {}");
}

#[test]
fn unknown_language_block_unhighlighted() {
    for html in [
        "<pre><code>fn main() {}</code></pre>",
        "<pre><code class=\"language-no-such-thing\">fn main() {}</code></pre>",
        "<pre><code class=\"highlight\">fn main() {}</code></pre>",
    ] {
        assert_eq!(
            html_to_pango(html),
            "<tt><tt>fn main() {}</tt></tt>",
            "{html}"
        );
    }
}

#[test]
fn block_over_cap_unhighlighted() {
    if !gtk_ready() {
        return;
    }
    let code = "let x = 1;\n".repeat(super::super::syntax::MAX_LINES + 1);
    let markup = html_to_pango(&format!(
        "<pre><code class=\"language-rust\">{code}</code></pre>"
    ));
    assert!(!markup.contains("<span foreground"), "no colors over cap");
}

#[test]
fn inner_markup_block_unhighlighted() {
    if !gtk_ready() {
        return;
    }
    let markup =
        html_to_pango("<pre><code class=\"language-rust\">fn <b>main</b>() {}</code></pre>");
    assert!(!markup.contains("<span foreground"), "{markup}");
    assert!(markup.contains("<b>main</b>"), "{markup}");
}

#[test]
fn link_text_hiding_host_names_it() {
    assert_eq!(
        html_to_pango(r#"<a href="https://evil.example/">https://github.com/breve</a>"#),
        r#"<a href="https://evil.example/">https://github.com/breve</a> (evil.example)"#
    );
}

#[test]
fn non_ascii_host_shown_punycode() {
    assert_eq!(
        html_to_pango(r#"<a href="https://bücher.example/">shop</a>"#),
        r#"<a href="https://bücher.example/">shop</a> (xn--bcher-kva.example)"#
    );
}

#[test]
fn host_inside_longer_name_shown() {
    assert_eq!(
        html_to_pango(r#"<a href="https://bay.com/">ebay.com</a>"#),
        r#"<a href="https://bay.com/">ebay.com</a> (bay.com)"#
    );
}

#[test]
fn link_text_naming_host_unchanged() {
    let html = r#"<a href="https://example.org/a">example.org/a</a>"#;
    assert_eq!(html_to_pango(html), html);
}
