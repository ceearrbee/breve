//! Composer tests: geometry at the room zoom, the send path, formatting and the typing bar.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;

const CENTER_SLACK: f32 = 1.0;

// WCAG 2.2 minimum target, in px.
const MIN_TARGET: f32 = 24.0;

fn load_style(family: Option<&str>) {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let mut css = crate::appearance::base_css();
    if let Some(family) = family {
        crate::support::fonts::register_bundled();
        css.push_str("window { font-family: \"");
        css.push_str(family);
        css.push_str("\", sans-serif; }\n");
    }
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

pub(super) fn shown_view(zoom: f64, family: Option<&str>) -> (crate::chat::ChatView, gtk::Window) {
    shown_view_at(zoom, family, 720)
}

fn shown_view_at(
    zoom: f64,
    family: Option<&str>,
    width: i32,
) -> (crate::chat::ChatView, gtk::Window) {
    load_style(family);
    let view = crate::chat::ChatView::default();
    view.imp().stack.set_visible_child_name("chat");
    let class = crate::appearance::room_zoom_class("!composer:geometry");
    view.add_css_class(&class);
    crate::appearance::set_room_zoom(&class, zoom);
    let window = gtk::Window::builder()
        .default_width(width)
        .default_height(520)
        .child(&view)
        .build();
    window.present();
    let send = view.imp().send_button.get();
    assert!(
        crate::test_support::pump_until(|| send.width() > 0),
        "composer allocated"
    );
    crate::test_support::pump();
    (view, window)
}

fn bounds(widget: &impl IsA<gtk::Widget>, frame: &gtk::Widget) -> gtk::graphene::Rect {
    widget
        .compute_bounds(frame)
        .expect("the widget is inside the composer")
}

fn center_y(widget: &impl IsA<gtk::Widget>, frame: &gtk::Widget) -> f32 {
    let rect = bounds(widget, frame);
    rect.y() + rect.height() / 2.0
}

fn assert_lines_up(zoom: f64, family: Option<&str>) {
    let (view, _window) = shown_view(zoom, family);
    let imp = view.imp();
    let field = imp.composer_field.get();
    let natural = || field.measure(gtk::Orientation::Vertical, field.width()).1;
    let (_, send, _, _) = imp.send_button.measure(gtk::Orientation::Vertical, -1);
    assert!(
        (natural() - send).abs() <= 2,
        "at {zoom}: field {}px, button {send}px",
        natural()
    );
    // The first layout can come before the zoomed font's line height is known.
    crate::test_support::pump_until(|| field.height() >= natural());
    let frame = imp.composer_box.get().upcast::<gtk::Widget>();
    let entry = imp.message_entry.get();
    let (_, line) = entry.line_yrange(&entry.buffer().start_iter());
    let placeholder = imp.composer_placeholder.height();
    assert!(
        (placeholder - line).abs() <= 1,
        "at {zoom}: placeholder {placeholder}px, text {line}px"
    );
    let text = center_y(&imp.composer_placeholder.get(), &frame);
    for (name, button) in [
        ("attach", imp.attach_button.get().upcast::<gtk::Widget>()),
        ("emoji", imp.expression_button.get().upcast()),
        ("format", imp.format_button.get().upcast()),
        ("send", imp.send_button.get().upcast()),
    ] {
        let center = center_y(&button, &frame);
        assert!(
            (center - text).abs() <= CENTER_SLACK,
            "at {zoom}: {name} center {center}, text {text}"
        );
        let rect = bounds(&button, &frame);
        assert!(
            rect.height() >= MIN_TARGET && rect.width() >= MIN_TARGET,
            "at {zoom}: {name} button {}x{}",
            rect.width(),
            rect.height()
        );
    }
}

#[test]
fn composer_aligns_at_app_size() {
    skip_without_gtk!();
    assert_lines_up(1.0, None);
}

#[test]
fn composer_aligns_at_zoom_150() {
    skip_without_gtk!();
    assert_lines_up(1.5, None);
}

#[test]
fn composer_aligns_at_zoom_200() {
    skip_without_gtk!();
    assert_lines_up(2.0, None);
}

#[test]
fn composer_aligns_in_bundled_font() {
    skip_without_gtk!();
    crate::support::fonts::register_bundled();
    assert!(
        crate::support::fonts::resolves("Atkinson Hyperlegible"),
        "bundled font registered"
    );
    assert_lines_up(1.5, Some("Atkinson Hyperlegible"));
}

// Bounds of the field, attach button and send button in the composer row.
fn row_bounds(
    view: &crate::chat::ChatView,
) -> (
    gtk::graphene::Rect,
    gtk::graphene::Rect,
    gtk::graphene::Rect,
) {
    let imp = view.imp();
    let frame = imp.composer_box.get().upcast::<gtk::Widget>();
    (
        bounds(&imp.composer_field.get(), &frame),
        bounds(&imp.attach_button.get(), &frame),
        bounds(&imp.send_button.get(), &frame),
    )
}

#[test]
fn wide_composer_is_one_line() {
    skip_without_gtk!();
    let (view, _window) = shown_view(1.0, None);
    let (field, attach, send) = row_bounds(&view);
    assert!(
        attach.x() + attach.width() <= field.x() && field.x() + field.width() <= send.x(),
        "field between buttons"
    );
    assert!(send.y() < field.y() + field.height(), "send on line");
}

// The field must not shrink to a column of a few letters in a narrow pane at a large size.
#[test]
fn narrow_composer_field_over_buttons() {
    skip_without_gtk!();
    let (view, window) = shown_view_at(2.0, None, 360);
    assert!(window.width() <= 400, "the window is {}px", window.width());
    let (field, attach, send) = row_bounds(&view);
    for (name, button) in [("attach", attach), ("send", send)] {
        assert!(
            button.y() >= field.y() + field.height(),
            "{name} button under field"
        );
    }
    assert!(
        field.width() >= send.x() + send.width() - attach.x() - 1.0,
        "field {}px, buttons {}px",
        field.width(),
        send.x() + send.width() - attach.x()
    );
}

// Noto Sans has a 1.36em line, taller than 1.2em.
#[test]
fn composer_aligns_in_tall_font() {
    skip_without_gtk!();
    if crate::test_support::skip_unless(crate::support::fonts::resolves("Noto Sans"), "Noto Sans") {
        return;
    }
    assert_lines_up(1.5, Some("Noto Sans"));
}

#[test]
fn composer_rule_skips_popover_buttons() {
    skip_without_gtk!();
    let (view, _window) = shown_view(2.0, None);
    let imp = view.imp();
    let send = imp.send_button.get().height();
    imp.format_button.popup();
    crate::test_support::pump();
    let bold = imp.format_bold_button.get();
    assert!(
        crate::test_support::pump_until(|| bold.height() > 0),
        "the format popover opens"
    );
    assert!(
        bold.height() < send,
        "popover {}px, composer {send}px",
        bold.height()
    );
    imp.format_button.popdown();
}

#[test]
fn blank_input_cannot_be_submitted() {
    assert!(!crate::chat::can_submit(""));
    assert!(!crate::chat::can_submit(" \n\t "));
    assert!(crate::chat::can_submit("a"));
    assert!(crate::chat::can_submit("  hi  "));
}

#[test]
fn send_waits_for_text() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    imp.stack.set_visible_child_name("chat");
    let buffer = imp.message_entry.buffer();
    assert!(!imp.send_button.is_sensitive(), "an empty composer");
    buffer.set_text("hello");
    assert!(imp.send_button.is_sensitive(), "a composer with text");
    buffer.set_text("   ");
    assert!(!imp.send_button.is_sensitive(), "spaces-only disables send");
    assert!(imp.send_button.is_visible());
}

// Natural height of the field and of all its text, in px. This measures instead of reading an
// allocation: a test window the compositor doesn't paint gets no later layout.
fn field_heights(view: &crate::chat::ChatView) -> (i32, i32) {
    let entry = view.imp().message_entry.get();
    let field = view.imp().composer_field.get();
    let (_, field, _, _) = field.measure(gtk::Orientation::Vertical, field.width());
    let (_, text, _, _) = entry.measure(gtk::Orientation::Vertical, entry.width());
    (field, text)
}

fn heights_of(view: &crate::chat::ChatView, lines: usize) -> (i32, i32) {
    view.imp()
        .message_entry
        .buffer()
        .set_text(&vec!["word"; lines].join("\n"));
    crate::test_support::pump();
    field_heights(view)
}

fn line_and_inset(view: &crate::chat::ChatView) -> (i32, i32) {
    let (_, one) = heights_of(view, 1);
    let (_, two) = heights_of(view, 2);
    (two - one, one - (two - one))
}

fn assert_three_lines_show(zoom: f64) {
    let (view, _window) = shown_view(zoom, None);
    let (line, inset) = line_and_inset(&view);
    let (field, text) = heights_of(&view, 3);
    assert!(
        text >= inset + 3 * line - 1,
        "at {zoom}: three lines {text}px, line {line}px"
    );
    assert_eq!(field, text, "at {zoom}: three lines scroll");
}

#[test]
fn field_grows_with_its_lines() {
    skip_without_gtk!();
    assert_three_lines_show(1.0);
}

#[test]
fn zoomed_field_grows_with_lines() {
    skip_without_gtk!();
    assert_three_lines_show(2.0);
}

#[test]
fn long_message_scrolls_at_cap() {
    skip_without_gtk!();
    let (view, _window) = shown_view(1.0, None);
    let (line, _) = line_and_inset(&view);
    let (field, text) = heights_of(&view, 40);
    let lines = crate::chat::composer::field::MAX_LINES;
    assert!(field < text, "field {field}px, text {text}px");
    assert!(
        field >= (lines - 1) * line && field <= (lines + 1) * line,
        "field {field}px, {lines} lines {}px",
        lines * line
    );
}

#[test]
fn zoomed_field_leaves_half_window() {
    skip_without_gtk!();
    let (view, window) = shown_view(2.0, None);
    let (field, text) = heights_of(&view, 40);
    assert!(field < text, "field {field}px, text {text}px");
    assert!(
        field <= window.height() / 2,
        "field {field}px, window {}px",
        window.height()
    );
}

#[test]
fn height_cap_follows_lines_window() {
    use crate::chat::composer::field::{height_cap, MAX_LINES};
    assert_eq!(height_cap(18, 2000), 18 * MAX_LINES);
    assert_eq!(height_cap(36, 520), 260, "half a short window");
    assert_eq!(height_cap(18, 0), 18 * MAX_LINES, "no window yet");
    assert_eq!(height_cap(0, 0), MAX_LINES, "no font metrics");
    assert_eq!(height_cap(i32::MAX, 0), i32::MAX, "no overflow");
}

// Scroll animations on, whatever the desktop sets.
fn animate() {
    let settings = gtk::Settings::default().expect("a display");
    settings.set_gtk_enable_animations(true);
    // GTK 4.22 and later.
    if let Some(spec) = settings.find_property("gtk-interface-reduced-motion") {
        let value = glib::EnumClass::with_type(spec.value_type())
            .and_then(|class| class.to_value_by_nick("no-preference"))
            .expect("a reduced-motion value");
        settings.set_property_from_value(spec.name(), &value);
    }
}

// Types `text` as a key does. The view scrolls to the cursor while the field still has its old
// height, and then the field is laid out at its new height.
fn type_and_grow(view: &crate::chat::ChatView, text: &str) -> gtk::Adjustment {
    let entry = view.imp().message_entry.get();
    let buffer = entry.buffer();
    buffer.insert_at_cursor(text);
    entry.scroll_mark_onscreen(&buffer.get_insert());
    crate::test_support::pump();
    let field = view.imp().composer_field.get();
    let (_, height, _, _) = field.measure(gtk::Orientation::Vertical, field.width());
    field.allocate(field.width(), height, -1, None);
    entry.vadjustment().expect("the field scrolls")
}

#[test]
fn grown_field_shows_first_line() {
    skip_without_gtk!();
    animate();
    let (view, _window) = shown_view(1.0, None);
    view.imp().message_entry.buffer().set_text("line");
    crate::test_support::pump();
    let adjustment = type_and_grow(&view, "\nline");
    assert!(
        adjustment.page_size() >= adjustment.upper(),
        "page {} of {}px",
        adjustment.page_size(),
        adjustment.upper()
    );
    assert!(
        adjustment.value().abs() < f64::EPSILON,
        "scrolled by {}px",
        adjustment.value()
    );
}

#[test]
fn paste_past_cap_shows_cursor() {
    skip_without_gtk!();
    animate();
    let (view, _window) = shown_view(1.0, None);
    let adjustment = type_and_grow(&view, &vec!["line"; 40].join("\n"));
    let entry = view.imp().message_entry.get();
    let buffer = entry.buffer();
    let (y, height) = entry.line_yrange(&buffer.iter_at_mark(&buffer.get_insert()));
    let top = adjustment.value() - f64::from(entry.top_margin());
    let bottom = top + adjustment.page_size();
    assert!(
        f64::from(y) >= top && f64::from(y + height) <= bottom,
        "cursor {y}px, page {top}..{bottom}px"
    );
}

#[test]
fn wrapped_first_line_respects_cap() {
    skip_without_gtk!();
    let (view, _window) = shown_view(1.0, None);
    let (line, _) = line_and_inset(&view);
    let long = vec!["word"; 120].join(" ");
    let text = format!("{long}\n{}", vec!["word"; 40].join("\n"));
    let entry = view.imp().message_entry.get();
    entry.buffer().set_text(&text);
    crate::test_support::pump();
    let (_, first) = entry.line_yrange(&entry.buffer().start_iter());
    assert!(first >= 2 * line, "the first paragraph wraps: {first}px");
    let (field, _) = field_heights(&view);
    let lines = crate::chat::composer::field::MAX_LINES;
    assert!(
        field >= (lines - 1) * line && field <= (lines + 1) * line,
        "field {field}px, {lines} lines {}px",
        lines * line
    );
}

#[test]
fn long_paragraph_shows_cursor() {
    skip_without_gtk!();
    animate();
    let (view, _window) = shown_view(1.0, None);
    let adjustment = type_and_grow(&view, &vec!["word"; 300].join(" "));
    let entry = view.imp().message_entry.get();
    let buffer = entry.buffer();
    let cursor = entry.iter_location(&buffer.iter_at_mark(&buffer.get_insert()));
    let top = adjustment.value() - f64::from(entry.top_margin());
    let bottom = top + adjustment.page_size();
    let middle = f64::from(cursor.y()) + f64::from(cursor.height()) / 2.0;
    assert!(
        middle >= top && middle <= bottom,
        "cursor {}px, page {top}..{bottom}px",
        cursor.y()
    );
}

#[test]
fn cursor_page_moves_least() {
    use crate::chat::composer::field::page_top;
    assert_eq!(page_top(0.0, 100.0, (20.0, 40.0)), None, "in view");
    assert_eq!(page_top(0.0, 100.0, (90.0, 110.0)), Some(10.0), "below");
    assert_eq!(page_top(50.0, 100.0, (20.0, 40.0)), Some(20.0), "above");
    assert_eq!(
        page_top(0.0, 10.0, (30.0, 50.0)),
        Some(30.0),
        "taller than the page"
    );
}

#[test]
fn typing_name_matches_word_size() {
    skip_without_gtk!();
    let (view, _window) = shown_view(1.0, None);
    let imp = view.imp();
    view.apply_typing(&[crate::matrix::Typist {
        user_id: "@carol:example.org".to_owned(),
        name: "Carol".to_owned(),
    }]);
    crate::test_support::pump();
    let button = imp
        .typing_names
        .first_child()
        .and_downcast::<gtk::Button>()
        .expect("the name is a control");
    let name = button.child().expect("the control holds the name");
    let size = |widget: &gtk::Widget| {
        widget
            .pango_context()
            .font_description()
            .map(|description| description.size())
    };
    assert_eq!(
        size(&name),
        size(imp.typing_label.upcast_ref()),
        "same font size"
    );
}

// The words around the names must stay whole.
#[test]
fn typing_pieces_split_around_names() {
    use crate::chat::timeline::typing_pieces;

    assert_eq!(
        typing_pieces(0),
        (String::new(), String::new(), String::new())
    );
    let (head, middle, tail) = typing_pieces(1);
    assert!(head.is_empty());
    assert!(middle.is_empty(), "one name, no middle");
    assert_eq!(tail, " is typing…");

    let (head, middle, tail) = typing_pieces(2);
    assert!(head.is_empty());
    assert_eq!(middle, " and ");
    assert_eq!(tail, " are typing…");

    let (_, middle, tail) = typing_pieces(4);
    assert_eq!(middle, ", ");
    assert_eq!(tail, " and 2 others are typing…");
}

#[test]
fn typing_text_phrasing() {
    let names = |n: &[&str]| n.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(typing_text(&[]), "");
    assert_eq!(typing_text(&names(&["Alice"])), "Alice is typing…");
    assert_eq!(
        typing_text(&names(&["Alice", "Bob"])),
        "Alice and Bob are typing…"
    );
    assert_eq!(
        typing_text(&names(&["Alice", "Bob", "Carol"])),
        "Alice, Bob and 1 other are typing…"
    );
    assert_eq!(
        typing_text(&names(&["Alice", "Bob", "Carol", "Dave"])),
        "Alice, Bob and 2 others are typing…"
    );
}

#[test]
fn compose_blank_input_is_none() {
    assert!(compose_outcome(None, "").is_none());
    assert!(compose_outcome(None, "   \t ").is_none());
    assert!(compose_outcome(Some(an_id()), "  ").is_none());
}

#[test]
fn compose_sends_trimmed_unless_editing() {
    match compose_outcome(None, "  hello world  ") {
        Some(ComposeOutcome::Send(body)) => assert_eq!(body, "hello world"),
        other => panic!("expected Send, got {other:?}"),
    }
}

#[test]
fn compose_edits_trimmed_when_editing() {
    match compose_outcome(Some(an_id()), "  fixed text ") {
        Some(ComposeOutcome::Edit(_, body)) => assert_eq!(body, "fixed text"),
        other => panic!("expected Edit, got {other:?}"),
    }
}

#[test]
fn wrap_selection_range_and_caret() {
    use crate::chat::wrap_selection;
    let (text, cursor) = wrap_selection("hello world", 6, 11, "**", "**");
    assert_eq!(text, "hello **world**");
    assert_eq!(cursor, 15);
    let (text, cursor) = wrap_selection("ab", 1, 1, "*", "*");
    assert_eq!(text, "a**b");
    assert_eq!(cursor, 2);
    // Multi-byte characters are handled by character index, not byte.
    let (text, cursor) = wrap_selection("café", 0, 4, "`", "`");
    assert_eq!(text, "`café`");
    assert_eq!(cursor, 6);
}

#[test]
fn wrap_code_inline_or_fenced() {
    use crate::chat::wrap_code;
    let (text, cursor) = wrap_code("run cmd here", 4, 7);
    assert_eq!(text, "run `cmd` here");
    assert_eq!(cursor, 9);
    let (text, _) = wrap_code("a\nb", 0, 3);
    assert_eq!(text, "```\na\nb\n```");
    let (text, cursor) = wrap_code("xy", 1, 1);
    assert_eq!(text, "x``y");
    assert_eq!(cursor, 2);
}

#[test]
fn quote_prefixes_each_selected_line() {
    use crate::chat::quote_lines;
    let (text, cursor) = quote_lines("one\ntwo", 0, 7);
    assert_eq!(text, "> one\n> two");
    assert_eq!(cursor, 11);
    let (text, cursor) = quote_lines("hi", 0, 0);
    assert_eq!(text, "> hi");
    assert_eq!(cursor, 2);
}

#[test]
fn extract_code_splits_fenced_blocks() {
    use crate::chat::extract_code;
    assert_eq!(
        extract_code("before\n```\nx = 1\ny = 2\n```\nafter"),
        Some(("before\nafter".to_owned(), "x = 1\ny = 2".to_owned()))
    );
    assert_eq!(
        extract_code("```rust\nfn main() {}\n```"),
        Some((String::new(), "fn main() {}".to_owned()))
    );
    assert_eq!(extract_code("just text"), None);
    assert_eq!(extract_code("```\n```"), None);
}

#[test]
fn composer_prompt_states_encryption() {
    use crate::chat::composer::composer_prompt;
    assert_eq!(composer_prompt(Some(true)), "Write an encrypted message…");
    assert_eq!(
        composer_prompt(Some(false)),
        "Write a message (not encrypted)…"
    );
    assert_eq!(composer_prompt(None), "Write a message…", "no claim");
}

// A swatch needs a word as its name: a screen reader reads a hex value one character at a time.
#[test]
fn text_colors_have_names() {
    let names = crate::chat::text_color_names();
    assert_eq!(names.len(), crate::chat::TEXT_COLORS.len());
    for name in &names {
        assert!(!name.trim().is_empty(), "swatch has name");
        assert!(!name.starts_with('#'), "hex name: {name}");
    }
}

#[test]
fn composer_asks_keyboard_for_prose() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    assert_eq!(
        view.imp().message_entry.input_hints(),
        crate::support::widgets::PROSE
    );
    assert_eq!(
        view.imp().message_entry.input_purpose(),
        gtk::InputPurpose::FreeForm
    );
}

#[test]
fn composer_wires_spellcheck_adapter() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    assert!(view.imp().composer.spell_adapter.borrow().is_some());
}

#[test]
fn typing_bar_fades_before_hiding() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    view.imp().stack.set_visible_child_name("chat");
    let bar = view.imp().typing_bar.get();

    let alice = [crate::matrix::Typist {
        user_id: "@alice:example.org".to_owned(),
        name: "Alice".to_owned(),
    }];
    view.apply_typing(&alice);
    assert!(bar.is_visible());
    assert!(!bar.has_css_class("stopped"));

    view.apply_typing(&[]);
    assert!(bar.is_visible());
    assert!(bar.has_css_class("stopped"));

    view.apply_typing(&alice);
    assert!(!bar.has_css_class("stopped"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while std::time::Instant::now() < deadline {
        crate::test_support::pump();
    }
    assert!(bar.is_visible(), "no late hide");

    view.apply_typing(&[]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while bar.is_visible() && std::time::Instant::now() < deadline {
        crate::test_support::pump();
    }
    assert!(!bar.is_visible(), "bar still visible");
}

// The status bar has a fixed height, so a typing notice can't move the timeline.
#[test]
fn typing_bar_inside_composer() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let composer = view.imp().composer_bar.get().upcast::<gtk::Widget>();

    let mut parent = view.imp().typing_bar.parent();
    while let Some(widget) = parent {
        if widget == composer {
            return;
        }
        parent = widget.parent();
    }
    panic!("typing_bar must be a descendant of composer_bar");
}

#[test]
fn typing_names_are_buttons() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    assert_eq!(imp.typing_bar.halign(), gtk::Align::Start);

    let typists = vec![
        crate::matrix::Typist {
            user_id: "@carol:example.org".to_owned(),
            name: "Carol".to_owned(),
        },
        crate::matrix::Typist {
            user_id: "@bob:example.org".to_owned(),
            name: "Bo".to_owned(),
        },
    ];
    view.apply_typing(&typists);

    let names: Vec<gtk::Widget> = {
        let mut found = Vec::new();
        let mut child = imp.typing_names.first_child();
        while let Some(node) = child {
            child = node.next_sibling();
            found.push(node);
        }
        found
    };
    let buttons: Vec<&gtk::Widget> = names
        .iter()
        .filter(|node| node.is::<gtk::Button>())
        .collect();
    assert_eq!(buttons.len(), 2, "one control per name");
    for (button, typist) in buttons.iter().zip(&typists) {
        let button = button.downcast_ref::<gtk::Button>().expect("a control");
        assert_eq!(button.label().unwrap_or_default(), typist.name);
        assert!(
            button
                .tooltip_text()
                .unwrap_or_default()
                .contains("copy username"),
            "tooltip names the action"
        );
    }
    assert_eq!(imp.typing_label.label(), " are typing…");
    assert!(
        names.iter().any(|node| node
            .downcast_ref::<gtk::Label>()
            .is_some_and(|label| label.label() == " and ")),
        "and between names"
    );

    // A live region announces the whole sentence, not the tail alone.
    view.apply_typing(&typists[..1]);
    assert_eq!(imp.typing_label.label(), " is typing…");
    let mut child = imp.typing_names.first_child();
    let mut controls = 0;
    while let Some(node) = child {
        child = node.next_sibling();
        controls += usize::from(node.is::<gtk::Button>());
    }
    assert_eq!(controls, 1, "one control per typist");

    view.apply_typing(&[]);
    assert!(
        imp.typing_names.first_child().is_none(),
        "nobody typing, nobody named"
    );
}

#[test]
fn send_before_timeline_leaves_text() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    view.imp().message_entry.buffer().set_text("hello there");

    view.imp().send_button.emit_clicked();
    crate::test_support::pump();

    assert!(!composer_is_empty(&view));
}

#[test]
fn send_button_emits_send_command() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();
    view.imp().message_entry.buffer().set_text("hello there");

    view.imp().send_button.emit_clicked();
    crate::test_support::pump();

    match next_non_typing(&mut rx) {
        crate::chat::TimelineCommand::Send(body) => assert_eq!(body, "hello there"),
        other => panic!("expected Send, got {other:?}"),
    }
    assert!(composer_is_empty(&view));
}

#[test]
fn editing_submit_edits_and_clears() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();
    view.imp()
        .composer
        .editing
        .replace(Some(crate::chat::TimelineEventItemId::TransactionId(
            matrix_sdk::ruma::TransactionId::new(),
        )));
    view.imp().editing_banner.set_reveal_child(true);
    view.imp().message_entry.buffer().set_text("corrected text");

    // The clicked handler must not hold a borrow across the send.
    view.imp().send_button.emit_clicked();
    crate::test_support::pump();

    match next_non_typing(&mut rx) {
        crate::chat::TimelineCommand::Edit(_, body) => assert_eq!(body, "corrected text"),
        other => panic!("expected Edit, got {other:?}"),
    }
    assert!(
        view.imp().composer.editing.borrow().is_none(),
        "edit state cleared"
    );
    assert!(!view.imp().editing_banner.reveals_child(), "banner hidden");
    assert!(composer_is_empty(&view));
}

#[test]
fn quote_into_builds_attributed_blockquote() {
    use crate::chat::helpers::quote_into;

    assert_eq!(
        quote_into("", "Alice", "hello"),
        "> ‹Alice› hello\n\n",
        "single-line quote attributed"
    );
    assert_eq!(
        quote_into("", "Bob", "one\ntwo\nthree"),
        "> ‹Bob› one\n> two\n> three\n\n"
    );
    assert_eq!(
        quote_into("my draft", "Alice", "hi"),
        "my draft\n\n> ‹Alice› hi\n\n"
    );
    assert_eq!(
        quote_into("draft\n\n\n", "Alice", "hi\n\n"),
        "draft\n\n> ‹Alice› hi\n\n"
    );
    assert_eq!(quote_into("", "Carol", ""), "> ‹Carol›\n\n");
    let once = quote_into("", "Alice", "hi");
    assert_eq!(
        quote_into(&once, "Bob", "yo"),
        "> ‹Alice› hi\n\n> ‹Bob› yo\n\n"
    );
}

// A redaction removes one message, and the dialog must not claim more.
#[test]
fn redact_dialog_states_scope() {
    use crate::chat::composer::redact_wording;

    let own = redact_wording(true);
    let other = redact_wording(false);
    assert_ne!(own, other, "wording differs by owner");
    assert!(other.contains("another person"), "{other}");
    for words in [&own, &other] {
        assert!(words.contains("message "), "one message: {words}");
        assert!(!words.contains("all"), "a wider scope: {words}");
        assert!(!words.contains("messages"), "a wider scope: {words}");
    }
}

#[test]
fn spoiler_button_hides_selection() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    view.set_composer_text("a secret b");
    let buffer = view.imp().message_entry.buffer();
    buffer.select_range(&buffer.iter_at_offset(2), &buffer.iter_at_offset(8));
    view.imp().format_spoiler_button.emit_clicked();
    assert_eq!(
        view.composer_text(),
        "a <span data-mx-spoiler>secret</span> b"
    );
}

#[test]
fn picker_built_on_first_open() {
    skip_without_gtk!();
    let (view, window) = shown_view(1.0, None);
    let imp = view.imp();
    assert!(imp.picker.shell.borrow().is_none(), "built with the view");
    assert!(imp.expression_button.popover().is_none());
    imp.expression_button.popup();
    // Under load the popover maps over more than one turn of the loop.
    assert!(crate::test_support::pump_until(|| imp
        .expression_button
        .popover()
        .is_some_and(|popover| popover.is_visible())));
    let popover = imp.expression_button.popover().expect("built on open");
    assert!(popover.is_visible(), "first open shows");
    popover.popdown();
    view.ensure_expression_picker();
    assert_eq!(imp.expression_button.popover(), Some(popover), "built once");
    window.destroy();
}
