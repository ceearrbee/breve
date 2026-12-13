//! Tests that the time and the badge of a buddy-list row end at one edge on every row,
//! whatever else the row has.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::liveliness::{set_row_stage, RowStage};
use super::row::RoomRow;
use crate::models::RoomObject;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Unread,
    Muted,
    Threads,
    LongName,
    Status,
}

#[derive(Clone, Copy, Default)]
struct Sample(&'static [Mark]);

impl Sample {
    fn has(self, mark: Mark) -> bool {
        self.0.contains(&mark)
    }
}

fn sample_room(sample: Sample) -> RoomObject {
    let room: RoomObject = glib::Object::new();
    let name = if sample.has(Mark::LongName) {
        "Bartholomew Featherstonehaugh-Smythe of the Long Name Society"
    } else {
        "Ana"
    };
    room.set_display_name(name.to_owned());
    room.set_last_ts(crate::support::time::now_ms());
    room.set_last_message("Ana: see you at noon");
    room.set_last_message_markup("Ana: see you at noon");
    // A favorite never rests. A row with no unread keeps its two lines.
    room.set_is_favourite(true);
    if sample.has(Mark::Unread) {
        room.set_has_unread(true);
        room.set_unread_count(7);
    }
    room.set_is_muted(sample.has(Mark::Muted));
    if sample.has(Mark::Status) {
        room.set_is_direct(true);
        room.set_direct_user_id("@alice:example.org".to_owned());
        room.set_partner_status("🌴 Away on a long walk".to_owned());
    }
    room
}

// The rows of `samples`, bound, in a list `width` px wide, presented.
fn shown_rows(samples: &[Sample], width: i32) -> (Vec<RoomRow>, gtk::Box, gtk::Window) {
    crate::home::figures::load_style();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let store = gtk::gio::ListStore::new::<RoomObject>();
    let model = gtk::TreeListModel::new(store.clone(), false, false, |_| {
        Some(gtk::gio::ListStore::new::<RoomObject>().upcast())
    });
    let mut rows = Vec::new();
    for sample in samples {
        let room = sample_room(*sample);
        let row = RoomRow::default();
        row.bind(&room);
        if sample.has(Mark::Threads) {
            store.append(&room);
            let list_row = model.row(store.n_items() - 1).expect("a tree row");
            row.offer_threads(Some(&list_row));
        }
        column.append(&row);
        rows.push(row);
    }
    let window = gtk::Window::builder()
        .default_width(width)
        .default_height(600)
        .child(&column)
        .build();
    window.present();
    let first = rows[0].clone();
    assert!(
        crate::test_support::pump_until(|| first.width() > 0),
        "rows get an allocation"
    );
    crate::test_support::pump();
    (rows, column, window)
}

fn right_edge(widget: &impl IsA<gtk::Widget>, frame: &gtk::Box) -> f32 {
    let rect = widget
        .compute_bounds(frame)
        .expect("the widget is inside the list");
    rect.x() + rect.width()
}

fn samples() -> Vec<Sample> {
    vec![
        Sample::default(),
        Sample(&[Mark::Unread]),
        Sample(&[Mark::Muted]),
        Sample(&[Mark::Unread, Mark::Muted]),
        Sample(&[Mark::Threads]),
        Sample(&[Mark::Unread, Mark::Threads]),
        Sample(&[Mark::LongName, Mark::Unread]),
        Sample(&[Mark::LongName]),
        Sample(&[Mark::Status, Mark::Unread]),
        Sample(&[Mark::Status, Mark::Muted]),
    ]
}

#[test]
fn time_badge_share_right_edge() {
    skip_without_gtk!();
    set_row_stage(RowStage::Rows);
    let samples = samples();
    for width in [280, 420] {
        let (rows, column, window) = shown_rows(&samples, width);
        let times: Vec<f32> = rows
            .iter()
            .map(|row| right_edge(&row.imp().time_label.get(), &column))
            .collect();
        let badges: Vec<f32> = rows
            .iter()
            .zip(&samples)
            .filter(|(_, sample)| sample.has(Mark::Unread))
            .map(|(row, _)| {
                let badge = row.imp().badge_label.get();
                assert!(badge.is_visible());
                right_edge(&badge, &column)
            })
            .collect();
        let edge = times[0];
        for (index, time) in times.iter().enumerate() {
            assert!(
                (time - edge).abs() < 0.5,
                "{width}px row {index} time {time}, row 0 {edge}"
            );
        }
        for (index, badge) in badges.iter().enumerate() {
            assert!(
                (badge - edge).abs() < 0.5,
                "{width}px badge {index} {badge}, time {edge}"
            );
        }
        // The mute icon stands on the line of the preview, before the badge.
        for (row, sample) in rows.iter().zip(&samples) {
            let imp = row.imp();
            if sample.has(Mark::Muted) {
                let mute = imp.muted_icon.get();
                assert!(mute.is_visible());
                assert!(mute.is_ancestor(&imp.preview_line.get()));
            }
            assert!(imp.badge_label.get().is_ancestor(&imp.preview_line.get()));
        }
        window.destroy();
    }
}

#[test]
fn names_stage_badge_second_line() {
    skip_without_gtk!();
    set_row_stage(RowStage::Names);
    let samples = [
        Sample(&[Mark::Unread]),
        Sample(&[Mark::Unread, Mark::Muted, Mark::LongName]),
        Sample(&[Mark::Muted]),
    ];
    let (rows, column, window) = shown_rows(&samples, 160);
    let mut ends = Vec::new();
    for (row, sample) in rows.iter().zip(&samples) {
        let imp = row.imp();
        assert!(!imp.time_label.is_visible());
        assert!(imp.preview_line.is_visible());
        assert!(!imp.preview_label.is_visible());
        if sample.has(Mark::Unread) {
            ends.push(right_edge(&imp.badge_label.get(), &column));
        } else {
            ends.push(right_edge(&imp.muted_icon.get(), &column));
        }
    }
    for end in &ends {
        assert!((end - ends[0]).abs() < 0.5, "marks end at {ends:?}");
    }
    window.destroy();
    set_row_stage(RowStage::Rows);
}

#[test]
fn icons_stage_shows_only_corner_badge() {
    skip_without_gtk!();
    set_row_stage(RowStage::Icons);
    let room = sample_room(Sample(&[Mark::Unread, Mark::Muted]));
    let row = RoomRow::default();
    row.bind(&room);
    let imp = row.imp();
    assert!(imp.avatar_badge.is_visible());
    assert!(!imp.badge_label.is_visible());
    assert!(!imp.muted_icon.is_visible());
    assert!(!imp.preview_line.is_visible());
    set_row_stage(RowStage::Rows);
}

#[test]
fn resting_muted_row_one_line() {
    skip_without_gtk!();
    set_row_stage(RowStage::Rows);
    let room = sample_room(Sample(&[Mark::Muted]));
    room.set_is_favourite(false);
    let row = RoomRow::default();
    row.bind(&room);
    let imp = row.imp();
    assert!(row.has_css_class("resting"));
    assert!(!imp.preview_line.is_visible());
    assert!(imp.muted_icon.is_visible());
    assert!(imp
        .muted_icon
        .is_ancestor(&imp.time_label.parent().expect("line 1")));
    // It wakes on an unread, and the mark moves to the second line.
    room.set_has_unread(true);
    assert!(imp.preview_line.is_visible());
    assert!(imp.muted_icon.is_ancestor(&imp.preview_line.get()));
}
