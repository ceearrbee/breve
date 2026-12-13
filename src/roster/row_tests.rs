//! Tests of the buddy-list row: its avatar, its status line and its marks.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::row::RoomRow;
use crate::models::RoomObject;

#[test]
fn room_avatar_square_direct_round() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    let row = RoomRow::default();
    row.bind(&room);
    assert!(row.imp().avatar.has_css_class("room-avatar"));

    room.set_is_direct(true);
    assert!(!row.imp().avatar.has_css_class("room-avatar"));

    let person: RoomObject = glib::Object::new();
    person.set_is_direct(true);
    row.unbind();
    row.bind(&person);
    assert!(!row.imp().avatar.has_css_class("room-avatar"));
    row.unbind();
    row.bind(&room);
    assert!(!row.imp().avatar.has_css_class("room-avatar"));
    room.set_is_direct(false);
    assert!(row.imp().avatar.has_css_class("room-avatar"));
}

#[test]
fn direct_row_status_beside_name() {
    use super::liveliness::{set_row_stage, RowStage};

    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    room.set_is_direct(true);
    room.set_partner_status("🎧 Listening".to_owned());
    let row = RoomRow::default();
    let status = || row.imp().status_label.clone();

    for unread in [false, true] {
        room.set_has_unread(unread);
        row.bind(&room);
        assert!(status().is_visible(), "unread {unread}");
        assert_eq!(status().label(), "🎧 Listening");
        row.unbind();
    }
    for stage in [RowStage::Names, RowStage::Icons] {
        set_row_stage(stage);
        row.bind(&room);
        assert!(!status().is_visible(), "{stage:?}");
        row.unbind();
    }
    set_row_stage(RowStage::Rows);

    row.bind(&room);
    room.set_partner_status(String::new());
    assert!(!status().is_visible());
    room.set_partner_status("Away".to_owned());
    assert!(status().is_visible());
}

#[test]
fn direct_message_row_marks_call() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    room.set_is_direct(true);
    let row = RoomRow::default();
    row.bind(&room);
    assert!(!row.imp().call_mark.is_visible());
    room.set_partner_call("In a call · 5m".to_owned());
    assert!(row.imp().call_mark.is_visible());
    assert_eq!(
        row.imp().call_mark.tooltip_text().as_deref(),
        Some("In a call · 5m")
    );
    room.set_partner_call(String::new());
    assert!(!row.imp().call_mark.is_visible());
}

#[test]
fn long_status_fits_narrow_list() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    room.set_is_direct(true);
    room.set_display_name("Bartholomew Featherstonehaugh-Smythe".to_owned());
    room.set_partner_status("🌴 Away on a long walk along the coast until next week".to_owned());
    room.set_partner_call("In a call · 2h".to_owned());
    // The widest stamp: a date of another year.
    room.set_last_ts(1_577_836_800_000);
    room.set_has_unread(true);
    room.set_unread_count(120);
    for scale in [1.0, 1.5, 2.0] {
        crate::appearance::apply_text_scale(scale);
        let row = RoomRow::default();
        row.bind(&room);
        let (least, ..) = row.measure(gtk::Orientation::Horizontal, -1);
        assert!(least <= 360, "{scale}x asks {least}px");
    }
    crate::appearance::apply_text_scale(1.0);
}

#[test]
fn row_open_apart_has_marker() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    let row = RoomRow::default();
    row.bind(&room);
    assert!(!row.has_css_class("room-open-apart"));
    room.set_is_open_apart(true);
    assert!(row.has_css_class("room-open-apart"));
    room.set_is_open_apart(false);
    assert!(!row.has_css_class("room-open-apart"));
}

fn avatar_corner_alpha(room: &RoomObject) -> u8 {
    let row = RoomRow::default();
    row.bind(room);
    let window = gtk::Window::builder().child(&row).build();
    window.present();
    crate::test_support::pump();
    let avatar = row.imp().avatar.get();
    let size = f64::from(avatar.size());
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(&avatar)).snapshot(&snapshot, size, size);
    let node = snapshot.to_node().expect("a drawn avatar");
    let renderer = window
        .native()
        .and_then(|native| native.renderer())
        .expect("a renderer");
    let texture = renderer.render_texture(&node, None);
    let stride = usize::try_from(texture.width() * 4).expect("a width");
    let mut pixels = vec![0_u8; stride * usize::try_from(texture.height()).expect("a height")];
    texture.download(&mut pixels, stride);
    window.destroy();
    pixels[3 * stride + 3 * 4 + 3]
}

#[test]
fn room_avatar_draws_square_corners() {
    skip_without_gtk!();
    crate::home::figures::load_style();
    let room: RoomObject = glib::Object::new();
    room.set_display_name("Book Club".to_owned());
    let person: RoomObject = glib::Object::new();
    person.set_display_name("Priya Shah".to_owned());
    person.set_is_direct(true);
    let (square, round) = (avatar_corner_alpha(&room), avatar_corner_alpha(&person));
    assert!(
        square > round.saturating_add(100),
        "room corner {square}, person {round}"
    );
}

// A line with no formatting shows as plain text, with `<` and `&` unchanged.
#[test]
fn preview_shows_format_of_message() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    let row = RoomRow::default();
    row.bind(&room);
    room.set_last_message("Ana: italics");
    room.set_last_message_markup("Ana: <i>italics</i>");
    let label = row.imp().preview_label.get();
    assert_eq!(label.text(), "Ana: italics", "markup is not text");
    assert!(label.uses_markup());

    room.set_last_message("Bo: a < b & c");
    assert_eq!(label.text(), "Bo: a < b & c", "plain line escaped");
    row.unbind();
}

#[test]
fn old_message_date_live_row() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    let now = crate::support::time::now_ms();
    let old = now - 3 * 24 * crate::support::time::HOUR_MS;
    room.set_last_ts(old);
    room.set_last_time("09:05".to_owned());
    room.set_has_unread(true);
    let row = RoomRow::default();
    row.bind(&room);
    let label = row.imp().time_label.label();
    assert_eq!(label.as_str(), crate::support::time::row_stamp_ms(old));
    assert_ne!(label.as_str(), "09:05");
    assert_eq!(
        row.imp().time_label.tooltip_text().as_deref(),
        Some(crate::support::time::format_full(old).as_str())
    );
    // A new message within the hour reads as a time again.
    room.set_last_ts(now);
    assert_eq!(
        row.imp().time_label.label().as_str(),
        crate::support::time::row_stamp_ms(now)
    );
}

#[test]
fn typing_dots_until_typing_stops() {
    use super::liveliness::{set_row_stage, RowStage};

    skip_without_gtk!();
    let store = crate::models::typing::store();
    let room: RoomObject = glib::Object::new();
    room.set_room_id("!typing:example.org");
    room.set_display_name("Ana".to_owned());
    let row = RoomRow::default();
    row.bind(&room);
    let dots = row.imp().typing_dots.get();
    let corner = row.imp().avatar_typing.get();
    assert!(!dots.get_visible() && !corner.get_visible());

    store.set("!typing:example.org", vec!["@alice:example.org".to_owned()]);
    assert!(dots.get_visible());
    assert!(!corner.get_visible());
    store.set("!other:example.org", Vec::new());
    assert!(dots.get_visible());

    set_row_stage(RowStage::Icons);
    row.restyle();
    assert!(corner.get_visible());
    assert!(!dots.get_visible());
    set_row_stage(RowStage::Names);
    row.restyle();
    assert!(dots.get_visible());
    assert!(!corner.get_visible());
    set_row_stage(RowStage::Rows);
    row.restyle();

    store.set("!typing:example.org", Vec::new());
    assert!(!dots.get_visible() && !corner.get_visible());

    // A row bound to another room does not follow this one.
    store.set("!typing:example.org", vec!["@alice:example.org".to_owned()]);
    let other: RoomObject = glib::Object::new();
    other.set_room_id("!quiet:example.org");
    row.unbind();
    row.bind(&other);
    assert!(!dots.get_visible());
    store.set("!typing:example.org", Vec::new());
}

#[test]
fn dropped_row_leaves_no_handler() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::new();
    let row = RoomRow::default();
    row.bind(&room);
    crate::test_support::assert_dropped(row);
    let notify = glib::subclass::SignalId::lookup("notify", RoomObject::static_type())
        .expect("every object has notify");
    let detail = glib::Quark::from_str("unread-count");
    assert!(!glib::signal::signal_has_handler_pending(
        &room,
        notify,
        Some(detail),
        true
    ));
}
