use gtk::subclass::prelude::ObjectSubclassIsExt;

use super::{ItemKind, TimelineItemObject};

// 30 000 short lines fit in one event, but laying them all out in one label blocks the main thread.
fn lines() -> String {
    "a\n".repeat(30_000)
}

fn message(body: &str) -> TimelineItemObject {
    let item: TimelineItemObject = glib::Object::new();
    item.set_kind(ItemKind::Message);
    item.set_body(body);
    item.imp().markup_computed.set(false);
    item
}

#[test]
fn long_message_shows_part_first() {
    let item = message(&lines());
    assert!(item.body_clamped());
    assert!(item.shown_body().lines().count() <= 100);
    assert!(item.rendered_markup().lines().count() <= 100);
    assert_eq!(item.body().len(), 60_000);

    item.show_full_message();
    assert!(!item.body_clamped());
    assert_eq!(item.shown_body().len(), 60_000);
}

#[test]
fn long_formatted_whole_on_expand() {
    let item = message(&lines());
    item.imp()
        .html_source
        .replace(Some("<p>a</p>".repeat(3_000)));
    item.imp().markup_computed.set(false);
    assert!(item.body_clamped());
    assert!(item.rendered_markup().lines().count() <= 100);
    assert!(
        item.imp().html_source.borrow().is_some(),
        "HTML source kept"
    );

    item.show_full_message();
    assert!(!item.body_clamped());
    assert_eq!(item.rendered_markup().lines().count(), 3_000);
    assert!(item.imp().html_source.borrow().is_none());
}

#[test]
fn short_message_whole_without_button() {
    let item = message("hello\nworld");
    assert!(!item.body_clamped());
    assert_eq!(item.shown_body(), "hello\nworld");
    item.imp().html_source.replace(Some("<b>hi</b>".to_owned()));
    item.imp().markup_computed.set(false);
    assert!(!item.body_clamped());
    assert_eq!(item.rendered_markup(), "<b>hi</b>");
}

#[test]
fn long_caption_starts_with_file_name() {
    let lead = "📎 notes.txt (60 KB)";
    let item = message(&format!("{lead}\n{}", lines()));
    item.imp().attachment_lead.replace(Some(lead.to_owned()));
    item.imp()
        .html_source
        .replace(Some("<p>a</p>".repeat(3_000)));
    item.imp().markup_computed.set(false);
    assert!(item.body_clamped());
    let markup = item.rendered_markup();
    assert!(markup.starts_with(lead), "{markup}");
    // One line for the file name, then the caption lines.
    assert!(markup.lines().count() <= 101);

    item.show_full_message();
    assert!(item.rendered_markup().lines().count() > 1000);
}

#[test]
fn long_caption_text_cut() {
    let lead = "📎 notes.txt (60 KB)";
    let item = message(&format!("{lead}\n{}", lines()));
    item.imp().attachment_lead.replace(Some(lead.to_owned()));
    item.imp().markup_computed.set(false);
    assert!(item.body_clamped());
    let shown = item.shown_body();
    assert!(shown.starts_with(lead), "{shown}");
    assert!(shown.lines().count() <= 100);
}

#[test]
fn new_text_is_cut_again() {
    let item = message(&lines());
    assert!(item.body_clamped());
    item.show_full_message();
    assert!(!item.body_clamped());
    item.imp().show_full.set(false);
    item.clear_rendered_markup();
    item.imp().markup_computed.set(false);
    assert!(item.body_clamped());
}
