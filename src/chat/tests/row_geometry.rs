//! Timeline row layout under the app stylesheet: reading measure, gutter, quote block, narrow pane.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::models::ItemKind;

fn load_style(avatar: Option<&str>) {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let mut css = crate::appearance::base_css();
    if let Some(avatar) = avatar {
        crate::support::fonts::register_bundled();
        css.push_str("window { font-family: \"");
        css.push_str(avatar);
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

fn assert_hover_time_fits(avatar: Option<&str>) {
    load_style(avatar);
    crate::settings::set_message_style(crate::settings::MessageStyle::Rows);
    let row = crate::chat::row::ChatRow::default();
    let window = gtk::Window::builder().child(&row).build();
    let imp = row.imp();
    let (_, gutter) = crate::appearance::metrics().chat_gutter(false);
    imp.avatar.set_visible(false);
    imp.gutter_time.set_visible(true);
    for time in ["23:59", "12:59"] {
        imp.gutter_time.set_label(time);
        let (_, natural, _, _) = imp.avatar_gutter.measure(gtk::Orientation::Horizontal, -1);
        assert_eq!(natural, gutter, "{avatar:?}: \"{time}\" widens the gutter");
        let (_, wants, _, _) = imp.gutter_time.measure(gtk::Orientation::Horizontal, -1);
        let layout = imp.gutter_time.create_pango_layout(Some(time));
        let (_, logical) = layout.pixel_extents();
        assert!(
            wants >= logical.width(),
            "{avatar:?}: \"{time}\" ellipsized, {wants}px of {}px",
            logical.width()
        );
    }
    window.destroy();
}

#[test]
fn hover_time_fits_system_font() {
    skip_without_gtk!();
    assert_hover_time_fits(None);
}

#[test]
fn hover_time_fits_bundled_font() {
    skip_without_gtk!();
    assert_hover_time_fits(Some("Atkinson Hyperlegible"));
}

#[test]
fn site_button_hidden_by_card() {
    skip_without_gtk!();
    let item = super::item_of(crate::models::ItemKind::Message);
    item.set_sender("Someone");
    item.set_body("https://youtu.be/QChxpOUxLDY");
    let row = super::row_for(&item);
    let imp = row.imp();
    imp.link_site_url
        .replace("https://youtu.be/QChxpOUxLDY".to_owned());
    imp.extras().link_site_button.set_visible(true);

    item.set_preview_title("Inside Googlebook");
    item.set_preview_state(crate::models::TimelineItemObject::PREVIEW_READY);
    assert!(
        imp.extras().url_preview_card.is_visible(),
        "the card arrived"
    );
    assert!(
        !imp.extras().link_site_button.is_visible(),
        "card hides button"
    );

    item.set_preview_title("");
    item.set_preview_state(crate::models::TimelineItemObject::PREVIEW_ABSENT);
    assert!(
        imp.extras().link_site_button.is_visible(),
        "no card: button shown"
    );
}

#[test]
fn body_measure_caps_line_width() {
    use crate::appearance::native_metrics;
    use crate::chat::row::body_measure;
    use crate::settings::{LineWidth, MessageStyle};

    {
        let m = native_metrics();
        let (full, bubble) = (m.body_measure, m.bubble_measure);
        let comfortable = LineWidth::Comfortable;
        assert_eq!(
            body_measure(m, MessageStyle::Rows, false, true, comfortable),
            (full, gtk::Align::Start)
        );
        assert_eq!(
            body_measure(m, MessageStyle::Warm, true, true, comfortable),
            (full, gtk::Align::Start)
        );
        assert_eq!(
            body_measure(m, MessageStyle::Bubbles, true, true, comfortable),
            (bubble, gtk::Align::End)
        );
        assert_eq!(
            body_measure(m, MessageStyle::Bubbles, true, false, comfortable),
            (bubble, gtk::Align::Start)
        );
        assert_eq!(
            body_measure(m, MessageStyle::Bubbles, false, true, comfortable),
            (bubble, gtk::Align::Start)
        );
        assert_eq!(
            body_measure(m, MessageStyle::Irc, true, true, comfortable),
            (full, gtk::Align::Start)
        );
    }
}

#[test]
fn line_width_widens_line_styles() {
    use crate::appearance::native_metrics;
    use crate::chat::row::body_measure;
    use crate::settings::{LineWidth, MessageStyle};

    let m = native_metrics();
    let measure = |style, width| body_measure(m, style, false, false, width).0;

    assert_eq!(
        measure(MessageStyle::Rows, LineWidth::Comfortable),
        m.body_measure
    );
    assert!(measure(MessageStyle::Rows, LineWidth::Wide) > m.body_measure);
    assert_eq!(measure(MessageStyle::Rows, LineWidth::Full), -1, "no cap");
    assert_eq!(measure(MessageStyle::Warm, LineWidth::Full), -1);
    assert_eq!(measure(MessageStyle::Irc, LineWidth::Wide), 90);

    for width in [LineWidth::Comfortable, LineWidth::Wide, LineWidth::Full] {
        assert_eq!(
            measure(MessageStyle::Bubbles, width),
            m.bubble_measure,
            "bubble keeps cap"
        );
    }
}

// A card widens with the measure but stays narrower than the body, and with no body cap it has no
// cap.
#[test]
fn card_scales_with_reading_measure() {
    use crate::appearance::native_metrics;
    use crate::chat::row::{card_measure, CARD_TITLE_MEASURE, THREAD_PREVIEW_MEASURE};

    let comfortable = native_metrics().body_measure;
    assert!(CARD_TITLE_MEASURE < comfortable, "card narrower than body");

    assert_eq!(
        card_measure(CARD_TITLE_MEASURE, comfortable, comfortable),
        CARD_TITLE_MEASURE
    );
    let wide = card_measure(CARD_TITLE_MEASURE, 90, comfortable);
    assert!(
        wide > CARD_TITLE_MEASURE && wide < 90,
        "widened card: {wide}"
    );
    assert_eq!(card_measure(CARD_TITLE_MEASURE, -1, comfortable), -1);
    assert_eq!(card_measure(THREAD_PREVIEW_MEASURE, -1, comfortable), -1);
    assert_eq!(
        card_measure(THREAD_PREVIEW_MEASURE, 30, comfortable),
        THREAD_PREVIEW_MEASURE
    );
    assert_eq!(
        card_measure(THREAD_PREVIEW_MEASURE, 90, 0),
        THREAD_PREVIEW_MEASURE
    );
}

#[test]
fn list_class_per_message_style() {
    use crate::chat::list_class;
    use crate::settings::MessageStyle;

    assert_eq!(list_class(MessageStyle::Rows), None);
    assert_eq!(list_class(MessageStyle::Warm), Some("style-warm"));
    assert_eq!(list_class(MessageStyle::Bubbles), Some("style-bubbles"));
    assert_eq!(list_class(MessageStyle::Irc), Some("style-irc"));
}

#[test]
fn only_message_row_has_spacing() {
    use crate::chat::row::row_spacing_classes;

    // A plain message in a run of the day.
    assert_eq!(row_spacing_classes(true, false), (false, false));
    // A message under a day divider or a resume marker.
    assert_eq!(row_spacing_classes(true, true), (false, true));
    // A divider, a state line and a room-events summary get no message padding.
    assert_eq!(row_spacing_classes(false, false), (true, false));
    assert_eq!(row_spacing_classes(false, true), (true, false));
}

// Narrowest pane width in pixels, and a widget in a tab must not ask for more.
const NARROW_PANE: i32 = 360;

// The avatar and gutter widths must agree, or a grouped run loses its left alignment.
#[test]
fn sender_gutter_follows_room_kind() {
    skip_without_gtk!();
    crate::settings::set_message_style(crate::settings::MessageStyle::Rows);
    let row = crate::chat::row::ChatRow::default();
    let metrics = crate::appearance::metrics();

    let (avatar, gutter) = metrics.chat_gutter(false);
    assert_eq!(row.imp().avatar.size(), avatar);
    assert_eq!(row.imp().avatar_gutter.width_request(), gutter);

    for direct in [true, false] {
        row.set_direct_room(direct, 1.0);
        let (avatar, gutter) = metrics.chat_gutter(direct);
        assert_eq!(row.imp().avatar.size(), avatar, "direct={direct}");
        assert_eq!(
            row.imp().avatar_gutter.width_request(),
            gutter,
            "direct={direct}"
        );
        assert!(gutter > avatar, "avatar fits gutter");
    }
}

#[test]
fn gutter_follows_zoom_of_room() {
    skip_without_gtk!();
    crate::settings::set_message_style(crate::settings::MessageStyle::Rows);
    let row = crate::chat::row::ChatRow::default();
    let (avatar, gutter) = crate::appearance::metrics().chat_gutter(false);
    row.set_direct_room(false, 1.5);
    assert_eq!(
        row.imp().avatar.size(),
        crate::appearance::zoomed(avatar, 1.5)
    );
    assert_eq!(
        row.imp().avatar_gutter.width_request(),
        crate::appearance::zoomed(gutter, 1.5)
    );
    assert!(row.imp().avatar.size() > avatar);
}

// A mark in the body label can't follow a wrapped line, so the quote gets its own block.
#[test]
fn quote_reads_in_own_block() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_sender("Alice");
    item.set_body("> they said this\n\nand I answered");
    item.imp().html_source.replace(Some(
        "<blockquote><p>they said this</p></blockquote><p>and I answered</p>".to_owned(),
    ));
    item.imp().markup_computed.set(false);

    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(imp.quote_block.is_visible(), "quote block shown");
    assert_eq!(imp.quote_label.text(), "they said this");
    assert_eq!(imp.body_label.text(), "and I answered", "body drops quote");
    assert!(
        !imp.quote_label.text().contains('\u{2759}'),
        "no per-line marker"
    );
    let column = imp.quote_block.parent().expect("the content column");
    let block = visible_index(&column, imp.quote_block.get().upcast_ref());
    let body = visible_index(&column, imp.body_label.get().upcast_ref());
    assert!(block < body, "block leads answer");

    item.imp().html_source.replace(Some(
        "<p>as they put it</p><blockquote>they said this</blockquote>".to_owned(),
    ));
    item.imp().markup_computed.set(false);
    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    let block = visible_index(&column, imp.quote_block.get().upcast_ref());
    let body = visible_index(&column, imp.body_label.get().upcast_ref());
    assert!(body < block, "block follows words");

    item.imp()
        .html_source
        .replace(Some("<p>nothing quoted</p>".to_owned()));
    item.imp().markup_computed.set(false);
    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    assert!(!imp.quote_block.get_visible(), "stale block hidden");
}

// The block holds the words, so the plain body's `>` fallback must not show them again.
#[test]
fn quote_only_message_prints_once() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_sender("Alice");
    item.set_body("> they said this");
    item.imp().html_source.replace(Some(
        "<blockquote><p>they said this</p></blockquote>".to_owned(),
    ));
    item.imp().markup_computed.set(false);

    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(imp.quote_block.is_visible(), "quote block shown");
    assert_eq!(imp.quote_label.text(), "they said this");
    assert_eq!(imp.body_label.text(), "", "body empty");
    assert!(!imp.body_label.get_visible(), "empty body hidden");
}

#[test]
fn plain_quote_gets_same_block() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_sender("Alice");
    item.set_body("> they said this\nand I answered");
    item.imp().markup_computed.set(false);

    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(imp.quote_block.is_visible(), "plain quote block");
    assert_eq!(imp.quote_label.text(), "they said this");
    assert_eq!(imp.body_label.text(), "and I answered");
}

// Draws a long quote to show that the rule runs its full height. Ignored by default so a gate
// run writes no file. `BREVE_FIGURE_DIR` sets the directory. Run it with the `--ignored
// --nocapture` flags of the test runner on `long_quote_figure`.
#[test]
#[ignore = "writes a PNG file; run it to look at a wrapped quote"]
fn long_quote_figure() {
    skip_without_gtk!();
    crate::home::figures::load_style();
    let item = item_of(ItemKind::Message);
    item.set_sender("Priya Shah");
    item.set_timestamp("10:47");
    item.set_body("quoted");
    item.imp().html_source.replace(Some(
        "<blockquote><p>The source told the news that the government was expected to \
         agree to apply tariffs on all of its trading partners at a rate comparable to \
         what has been applied.</p><p>However, countries that have a free trade \
         agreement would be treated differently. In those cases, a tariff rate quota \
         would have to be established.</p></blockquote><p>Which is where this stands \
         as of this morning.</p>"
            .to_owned(),
    ));
    item.imp().markup_computed.set(false);

    let row = row_for(&item);
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
    crate::home::figures::render(&row, 760, 500, &format!("{directory}/quote-block.png"));
}

// `AdwTabView` measures every page, so one row that can't shrink keeps the whole window wide. Add
// each long content shape to this table.
#[test]
fn row_fits_narrow_pane() {
    skip_without_gtk!();
    let word = "supercalifragilisticexpialidocious".repeat(3);
    let url = format!(
        "https://example.org/{}",
        "a-very-long-path-segment".repeat(6)
    );
    let cases: Vec<(&str, Vec<(&str, glib::Value)>)> = vec![
        (
            "a long display name",
            vec![(
                "sender",
                "Mr. Dr. Prof. Nothingface the Third of the Long Name Society".to_value(),
            )],
        ),
        ("one long word", vec![("body", word.to_value())]),
        ("a long address", vec![("body", url.to_value())]),
        (
            "a long address as markup",
            vec![
                ("body", url.to_value()),
                (
                    "body_markup",
                    format!("<a href=\"{url}\">{url}</a>").to_value(),
                ),
            ],
        ),
        (
            "a fenced code block",
            vec![("body", format!("x\n```\n{word} {word}\n```\n").to_value())],
        ),
        (
            "a quoted reply",
            vec![
                ("reply_quote", word.to_value()),
                ("reply_to_id", "$abc".to_value()),
            ],
        ),
        ("a quote block", vec![("quote_markup", word.to_value())]),
        (
            "a link preview",
            vec![
                ("preview_url", "https://example.org/x".to_value()),
                ("preview_state", 2u8.to_value()),
                ("preview_title", word.to_value()),
                ("preview_description", format!("{word} {word}").to_value()),
            ],
        ),
        (
            "a thread preview",
            vec![
                ("reply_count", 3u32.to_value()),
                ("thread_preview", word.to_value()),
            ],
        ),
        (
            "a state line",
            vec![
                ("kind", ItemKind::State.to_value()),
                ("body", format!("{word} joined").to_value()),
            ],
        ),
    ];

    for style in [
        crate::settings::MessageStyle::Rows,
        crate::settings::MessageStyle::Warm,
    ] {
        crate::settings::set_message_style(style);
        for (name, props) in &cases {
            let item = item_of(ItemKind::Message);
            item.set_sender("Someone");
            item.set_timestamp("12:00");
            item.set_body("hello");
            for (key, value) in props {
                item.set_property_from_value(key, value);
            }
            let row = row_for(&item);
            let (min, _, _, _) = row.measure(gtk::Orientation::Horizontal, -1);
            assert!(min <= NARROW_PANE, "{style:?}, {name}: row needs {min}px");
        }
    }
}

// A button label doesn't wrap, so a long poll answer would set the row's minimum width.
#[test]
fn poll_answer_can_shrink() {
    skip_without_gtk!();
    for answer in [
        "Do we move the weekly meeting to Thursday afternoon, or keep it where \
         it is and shorten it?",
        // One unbreakable word, like a URL in an answer.
        "https://example.org/a-very-long-path-that-no-space-ever-interrupts-at-all",
    ] {
        let button = crate::chat::row::actions::answer_button(
            answer,
            Some(crate::chat::row::actions::Share {
                count: 3,
                percent: 75,
            }),
            true,
        );
        let (min, _, _, _) = button.measure(gtk::Orientation::Horizontal, -1);
        assert!(min <= NARROW_PANE, "answer button needs {min}px");
    }
}

// `Adw.TabView` measures every page, and the widest page sets the window's minimum width.
#[test]
fn every_tab_pane_fits_window() {
    skip_without_gtk!();
    let panes: Vec<(&str, gtk::Widget)> = vec![
        ("a conversation", crate::chat::ChatView::default().upcast()),
        ("Home", crate::home::HomeView::default().upcast()),
        ("a room tab", crate::room_tab::RoomTab::default().upcast()),
    ];
    for (name, pane) in panes {
        let (min, _, _, _) = pane.measure(gtk::Orientation::Horizontal, -1);
        assert!(min <= NARROW_PANE, "{name}: pane needs {min}px");
    }
}

// Index of `widget` among the visible children of `column`. Panics if it isn't visible.
fn visible_index(column: &gtk::Widget, widget: &gtk::Widget) -> usize {
    std::iter::successors(column.first_child(), gtk::Widget::next_sibling)
        .filter(gtk::Widget::is_visible)
        .position(|child| &child == widget)
        .unwrap_or_else(|| panic!("{} is not a visible child", widget.type_().name()))
}

fn long_warm_message() -> crate::models::TimelineItemObject {
    load_style(None);
    crate::settings::set_message_style(crate::settings::MessageStyle::Warm);
    crate::settings::set_line_width(crate::settings::LineWidth::Full);
    let item = item_of(ItemKind::Message);
    item.set_sender("Someone");
    item.set_timestamp("12:00");
    let body = "The meeting moves to Thursday at three, and the notes go out the day \
                before so that each person can read them first. "
        .repeat(2);
    item.set_body(&body[..200]);
    item
}

#[test]
fn warm_body_wraps_in_column() {
    skip_without_gtk!();
    let item = long_warm_message();
    let row = row_for(&item);
    let window = gtk::Window::builder()
        .default_width(1470)
        .default_height(400)
        .child(&row)
        .build();
    window.present();
    let imp = row.imp();
    let label = imp.body_label.get();
    assert!(
        crate::test_support::pump_until(|| label.width() > 0),
        "body allocated"
    );
    crate::test_support::pump();

    let frame: &gtk::Widget = row.upcast_ref();
    let column = label.parent().expect("the content column");
    let column = column
        .compute_bounds(frame)
        .expect("the column is in the row");
    let text = label.compute_bounds(frame).expect("the body is in the row");
    let row_width = f32::from(i16::try_from(row.width()).expect("a row width"));
    let (column_end, text_end) = (column.x() + column.width(), text.x() + text.width());
    let lines = label.layout().line_count();
    window.destroy();
    crate::settings::set_line_width(crate::settings::LineWidth::Comfortable);
    assert!(row_width >= 1400.0, "row width {row_width}px");
    assert!(
        text_end <= column_end + 0.5,
        "body {text_end}px, column {column_end}px"
    );
    assert!(
        column_end <= row_width + 0.5,
        "column {column_end}px, row {row_width}px"
    );
    assert!(
        text.width() >= column.width() * 0.9,
        "body {}px of {}px, {lines} lines",
        text.width(),
        column.width()
    );
}

fn first_row(widget: &gtk::Widget) -> Option<crate::chat::row::ChatRow> {
    if let Some(row) = widget.downcast_ref::<crate::chat::row::ChatRow>() {
        return Some(row.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(row) = first_row(&current) {
            return Some(row);
        }
        child = current.next_sibling();
    }
    None
}

// Same message through the view's row factory, in a warm-style list inside a timeline-wide
// scroller.
#[test]
fn warm_body_takes_timeline_width() {
    skip_without_gtk!();
    let item = long_warm_message();
    let store = gtk::gio::ListStore::new::<crate::models::TimelineItemObject>();
    store.append(&item);
    let view = crate::chat::ChatView::default();
    let list = gtk::ListView::builder()
        .model(&gtk::NoSelection::new(Some(store)))
        .factory(&crate::chat::timeline::row_factory(&view))
        .css_classes(["message-list", "focus-region", "style-warm"])
        .build();
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();
    let window = gtk::Window::builder()
        .default_width(1470)
        .default_height(400)
        .child(&scrolled)
        .build();
    window.present();
    assert!(
        crate::test_support::pump_until(|| first_row(list.upcast_ref()).is_some_and(|row| row
            .imp()
            .body_label
            .width()
            > 0)),
        "body allocated"
    );
    crate::test_support::pump();
    let row = first_row(list.upcast_ref()).expect("a row");
    let label = row.imp().body_label.get();
    let frame: &gtk::Widget = row.upcast_ref();
    let column = label.parent().expect("the content column");
    let column = column
        .compute_bounds(frame)
        .expect("the column is in the row");
    let text = label.compute_bounds(frame).expect("the body is in the row");
    let row_width = f32::from(i16::try_from(row.width()).expect("a row width"));
    let lines = label.layout().line_count();
    window.destroy();
    assert!(row_width >= 1400.0, "the row takes the log: {row_width}px");
    assert!(
        text.x() + text.width() <= column.x() + column.width() + 0.5,
        "body within column"
    );
    assert!(
        text.width() >= column.width() * 0.9,
        "body {}px of {}px, {lines} lines",
        text.width(),
        column.width()
    );
}
