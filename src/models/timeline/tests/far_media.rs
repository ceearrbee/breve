//! A bound row fetches only on a new bind. An image released under it never comes back.

use super::TimelineItemObject;

fn item_with_picture() -> TimelineItemObject {
    let item: TimelineItemObject = gtk::glib::Object::new();
    item.set_media_image(Some(gtk::gdk::Paintable::new_empty(1, 1)));
    item
}

#[test]
fn bound_row_survives_sweep() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let item = item_with_picture();
    item.note_row_bound(true);
    assert!(!item.release_far_media(), "bound row kept");
    assert!(item.media_image().is_some());
}

#[test]
fn unbound_row_releases_its_picture() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let item = item_with_picture();
    item.note_row_bound(true);
    item.note_row_bound(false);
    assert!(item.release_far_media());
    assert!(item.media_image().is_none());
}

#[test]
fn unbind_alone_pins_nothing() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let item = item_with_picture();
    item.note_row_bound(false);
    assert!(item.release_far_media());
}

#[test]
fn second_bound_row_blocks_release() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let item = item_with_picture();
    item.note_row_bound(true);
    item.note_row_bound(true);
    item.note_row_bound(false);
    assert!(!item.release_far_media());
}
