//! Composer focus when a conversation is shown, and repainting of text styles as the field grows.

use adw::subclass::prelude::*;
use gtk::prelude::*;

#[test]
fn shown_chat_focuses_ready_composer() {
    skip_without_gtk!();
    let window = gtk::Window::new();
    let view = crate::chat::ChatView::default();
    let row = gtk::Button::new();
    let other = gtk::Entry::new();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&row);
    column.append(&other);
    column.append(&view);
    window.set_child(Some(&column));
    window.present();
    let imp = view.imp();
    imp.stack.set_visible_child_name("loading");
    crate::test_support::pump();
    row.grab_focus();
    view.focus_composer_when_ready();
    crate::test_support::pump();
    assert!(!imp.message_entry.is_focus(), "hidden composer unfocused");

    imp.stack.set_visible_child_name("chat");
    assert!(crate::test_support::pump_until(|| imp
        .message_entry
        .is_focus()));

    // Once focused, showing the composer again leaves focus where the user put it.
    other.grab_focus();
    imp.stack.set_visible_child_name("loading");
    crate::test_support::pump();
    imp.stack.set_visible_child_name("chat");
    crate::test_support::pump();
    assert!(!imp.message_entry.is_focus());

    view.focus_composer_when_ready();
    assert!(imp.message_entry.is_focus(), "visible composer focuses");

    // A user who went to type elsewhere while the room loaded keeps the focus there.
    imp.stack.set_visible_child_name("loading");
    crate::test_support::pump();
    view.focus_composer_when_ready();
    other.grab_focus();
    imp.stack.set_visible_child_name("chat");
    crate::test_support::pump();
    assert!(!imp.message_entry.is_focus(), "focus stays on field");
    assert!(!imp.composer.focus_on_show.get(), "the request is dropped");
    window.destroy();
}

// Removing a tag that changes the size makes GTK lay out every line it covers again, and
// removing tags from the whole buffer on every key slowed the field's growth.
#[test]
fn typing_touches_only_changed_styles() {
    skip_without_gtk!();
    // Formatting as you type is off by default, so no key touches a style.
    let view = crate::chat::ChatView::default();
    let buffer = view.imp().message_entry.buffer();
    buffer.set_text("hello **world** and more");
    let touched = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(String, i32, i32)>::new()));
    // The spell check tags each new word with an unnamed tag of its own.
    let record = |log: std::rc::Rc<std::cell::RefCell<Vec<(String, i32, i32)>>>| {
        move |_: &gtk::TextBuffer,
              tag: &gtk::TextTag,
              start: &gtk::TextIter,
              end: &gtk::TextIter| {
            if let Some(name) = tag.name() {
                log.borrow_mut()
                    .push((name.into(), start.offset(), end.offset()));
            }
        }
    };
    buffer.connect_remove_tag(record(touched.clone()));
    buffer.connect_apply_tag(record(touched.clone()));
    buffer.insert(&mut buffer.end_iter(), "x");
    assert!(touched.borrow().is_empty(), "{:?}", touched.borrow());

    // A tag moves with the text, and a key before the bold changes no style either.
    buffer.insert(&mut buffer.start_iter(), "y");
    assert!(touched.borrow().is_empty(), "{:?}", touched.borrow());

    // With formatting shown as typed, a key before the bold moves it without repainting, and a
    // new bold is painted only where it is.
    crate::settings::COMPOSER_WYSIWYG.set(true);
    crate::chat::wysiwyg::repaint(&buffer);
    touched.borrow_mut().clear();
    buffer.insert(&mut buffer.start_iter(), "w");
    let before = touched.borrow().clone();
    buffer.insert(&mut buffer.end_iter(), " **z**");
    crate::settings::COMPOSER_WYSIWYG.set(false);
    assert!(before.is_empty(), "{before:?}");
    let length = buffer.char_count();
    assert!(!touched.borrow().is_empty());
    assert!(
        touched
            .borrow()
            .iter()
            .all(|(_, start, end)| end - start < length),
        "{:?}",
        touched.borrow()
    );
}

// While an input method has uncommitted text, the composer leaves Enter, Tab and Up to it.
#[test]
fn composer_tracks_input_method_preedit() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let entry = view.imp().message_entry.get();
    entry.emit_by_name::<()>("preedit-changed", &[&"か"]);
    assert!(view.imp().composer_preedit.get());
    entry.emit_by_name::<()>("preedit-changed", &[&""]);
    assert!(!view.imp().composer_preedit.get());
}
