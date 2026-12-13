use super::*;

// `false` without a display. The test skips.
fn gtk_ready() -> bool {
    gtk::init().is_ok()
}

const CODE: &str = "fn main() {\n    let s = \"é\"; // note\n}\n";

#[test]
fn rust_ranges_on_char_boundaries() {
    if !gtk_ready() {
        return;
    }
    let spans = highlight("rust", CODE, false).expect("rust is a known language");
    assert!(!spans.is_empty());
    for span in &spans {
        assert!(CODE.is_char_boundary(span.start) && CODE.is_char_boundary(span.end));
        assert!(span.start < span.end);
    }
    assert!(spans.windows(2).all(|pair| pair[0].end <= pair[1].start));
    let keyword = spans
        .iter()
        .find(|span| span.start == 0)
        .expect("`fn` is colored");
    assert_eq!(&CODE[keyword.start..keyword.end], "fn");
    assert!(keyword
        .style
        .color
        .as_deref()
        .is_some_and(|color| color.starts_with('#') && color.len() == 7));
}

#[test]
fn dark_colors_differ_from_light() {
    if !gtk_ready() {
        return;
    }
    let light = highlight("rust", CODE, false).expect("light");
    let dark = highlight("rust", CODE, true).expect("dark");
    assert_ne!(light, dark);
}

#[test]
fn unknown_language_gives_none() {
    if !gtk_ready() {
        return;
    }
    assert_eq!(highlight("no-such-language", CODE, false), None);
}

#[test]
fn off_gtk_thread_gives_none() {
    if !gtk_ready() {
        return;
    }
    let result = std::thread::spawn(|| highlight("rust", CODE, false))
        .join()
        .expect("no panic");
    assert_eq!(result, None);
}

#[test]
fn empty_code_gives_no_ranges() {
    if !gtk_ready() {
        return;
    }
    assert_eq!(highlight("rust", "", false), Some(Vec::new()));
}
