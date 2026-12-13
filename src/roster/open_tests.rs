//! Tests for the "Open" list and Open Next Unread.

use adw::subclass::prelude::*;

use super::RosterView;

#[test]
fn open_list_row_opens_room() {
    skip_without_gtk!();
    let view = RosterView::default();
    let roster = view.imp().roster.get().expect("roster").clone();
    let room: crate::models::RoomObject = glib::Object::new();
    room.set_room_id("!open:example.org");
    room.set_display_name("Open");
    roster.insert_synthetic(&room);
    let open = std::collections::HashSet::from(["!open:example.org".to_owned()]);
    roster.set_open_state(&open, &std::collections::HashSet::new(), None);
    let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
    let sink = opened.clone();
    view.connect_room_activated(move |room| {
        sink.replace(Some(room.room_id()));
    });

    gtk::prelude::ObjectExt::emit_by_name::<()>(&view.imp().open_list.get(), "activate", &[&0_u32]);

    assert_eq!(opened.borrow().as_deref(), Some("!open:example.org"));
}

#[test]
fn many_open_rooms_keep_low() {
    use gtk::prelude::*;

    skip_without_gtk!();
    let view = RosterView::default();
    let imp = view.imp();
    let roster = imp.roster.get().expect("roster").clone();
    let mut open = std::collections::HashSet::new();
    for i in 0..12 {
        let room: crate::models::RoomObject = glib::Object::new();
        let id = format!("!open{i}:example.org");
        room.set_room_id(id.as_str());
        room.set_display_name("Open");
        roster.insert_synthetic(&room);
        open.insert(id);
    }
    roster.set_open_state(&open, &std::collections::HashSet::new(), None);
    imp.open_section.set_visible(true);
    let one = imp.open_list.measure(gtk::Orientation::Vertical, -1).0 / 12;

    let (minimum, _, _, _) = imp.open_section.measure(gtk::Orientation::Vertical, -1);

    assert!(one > 0, "row has height");
    assert!(
        minimum < one * 4,
        "floor {minimum}px, {} rows",
        minimum / one
    );
}

fn unread_room(id: &str, last_ts: u64) -> crate::models::RoomObject {
    let room: crate::models::RoomObject = glib::Object::new();
    room.set_room_id(id);
    room.set_display_name(id);
    room.set_has_unread(true);
    room.set_unread_count(1);
    room.set_last_ts(last_ts);
    room
}

fn catch_up_opens(view: &RosterView) -> Option<String> {
    let opened = std::rc::Rc::new(std::cell::RefCell::new(None));
    let sink = opened.clone();
    view.connect_room_activated(move |room| {
        sink.replace(Some(room.room_id()));
    });
    view.catch_up();
    opened.take()
}

#[test]
fn next_unread_ignores_space_filter() {
    skip_without_gtk!();
    let view = RosterView::default();
    let roster = view.imp().roster.get().expect("roster").clone();
    roster.insert_synthetic(&unread_room("!a:example.org", 1));
    roster.set_space(Some(std::collections::HashSet::from([
        "!elsewhere:example.org".to_owned(),
    ])));
    assert_eq!(catch_up_opens(&view).as_deref(), Some("!a:example.org"));
}

#[test]
fn counted_mention_makes_next_unread() {
    skip_without_gtk!();
    let view = RosterView::default();
    let roster = view.imp().roster.get().expect("roster").clone();
    let mention = unread_room("!x:example.org", 10);
    mention.set_mention_count(1);
    roster.insert_synthetic(&mention);
    roster.insert_synthetic(&unread_room("!y:example.org", 20));
    assert_eq!(catch_up_opens(&view).as_deref(), Some("!x:example.org"));
}
