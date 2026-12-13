// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The list of strings: the Show choices, the filter test and the row widget.

use gtk::glib;
use gtk::prelude::*;

use breve_strings::po::Entry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    All,
    NotReviewed,
    Edited,
    Unsaved,
    Errors,
    Warnings,
    Blueprint,
    Rust,
    Metadata,
    Site,
    App,
}

pub const SHOWS: [(Show, &str); 11] = [
    (Show::All, "All strings"),
    (Show::NotReviewed, "Not reviewed"),
    (Show::Edited, "Edited"),
    (Show::Unsaved, "Not saved"),
    (Show::Errors, "With errors"),
    (Show::Warnings, "With warnings"),
    (Show::Blueprint, "In Blueprint files"),
    (Show::Rust, "In Rust files"),
    (Show::Metadata, "In the metadata"),
    (Show::Site, "On the web site"),
    (Show::App, "In the app"),
];

impl Show {
    pub fn of(position: u32) -> Self {
        SHOWS
            .get(position as usize)
            .map_or(Self::All, |&(show, _)| show)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Marks {
    pub edited: bool,
    pub unsaved: bool,
    pub error: bool,
    pub warning: bool,
    pub reviewed: bool,
}

pub fn shows(entry: &Entry, texts: &[String], marks: Marks, show: Show, query: &str) -> bool {
    let in_files = |test: fn(&str) -> bool| entry.references.iter().any(|r| test(&r.file));
    let wanted = match show {
        Show::All => true,
        Show::NotReviewed => !marks.reviewed,
        Show::Edited => marks.edited,
        Show::Unsaved => marks.unsaved,
        Show::Errors => marks.error,
        Show::Warnings => marks.warning,
        Show::Blueprint => in_files(|file| file.ends_with(".blp")),
        Show::Rust => in_files(|file| file.ends_with(".rs")),
        Show::Metadata => in_files(|file| file.starts_with("data/")),
        Show::Site => breve_strings::site::is_site(entry),
        Show::App => !breve_strings::site::is_site(entry),
    };
    if !wanted {
        return false;
    }
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let holds = |text: &str| text.to_lowercase().contains(&query);
    holds(&entry.id)
        || texts.iter().any(|text| holds(text))
        || entry
            .references
            .iter()
            .any(|r| holds(&format!("{}:{}", r.file, r.line)))
        || entry.notes.iter().any(|note| holds(note))
}

#[derive(Clone)]
pub struct Row {
    pub icon: gtk::Image,
    pub title: gtk::Label,
    pub place: gtk::Label,
}

pub fn row_widget() -> gtk::Box {
    let row = gtk::Box::builder()
        .spacing(10)
        .margin_top(4)
        .margin_bottom(4)
        .build();
    let icon = gtk::Image::builder()
        .pixel_size(16)
        .width_request(16)
        .build();
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();
    let title = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    let place = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .css_classes(["caption", "dim-label"])
        .build();
    text.append(&title);
    text.append(&place);
    row.append(&icon);
    row.append(&text);
    row
}

/// Yields each of `0..len` once, starting after `from` (before it for a negative `delta`) and
/// wrapping around. With no `from`, starts at the beginning (the end for a negative `delta`).
pub fn cycle(len: usize, from: Option<usize>, delta: i32) -> impl Iterator<Item = usize> {
    let back = delta < 0;
    let first = match (from, back) {
        _ if len == 0 => 0,
        (Some(at), false) => (at + 1) % len,
        (Some(at), true) => (at + len - 1) % len,
        (None, false) => 0,
        (None, true) => len - 1,
    };
    (0..len).map(move |offset| {
        if back {
            (first + len - offset) % len
        } else {
            (first + offset) % len
        }
    })
}

/// The row `delta` from `selected` in a list of `count`, or `None` at an end. With no selection,
/// the first or the last row.
pub fn step_position(selected: u32, count: u32, delta: i32) -> Option<u32> {
    if count == 0 {
        return None;
    }
    if selected == gtk::INVALID_LIST_POSITION || selected >= count {
        return Some(if delta >= 0 { 0 } else { count - 1 });
    }
    let next = i64::from(selected) + i64::from(delta);
    (0..i64::from(count))
        .contains(&next)
        .then(|| u32::try_from(next).unwrap_or(0))
}

pub fn bound(item: &glib::Object) -> Option<(usize, Row)> {
    let item = item.downcast_ref::<gtk::ListItem>()?;
    let index = index_of(&item.item()?)?;
    let row = item.child()?.downcast::<gtk::Box>().ok()?;
    let icon = row.first_child()?.downcast::<gtk::Image>().ok()?;
    let text = icon.next_sibling()?;
    let title = text.first_child()?.downcast::<gtk::Label>().ok()?;
    let place = title.next_sibling()?.downcast::<gtk::Label>().ok()?;
    Some((index, Row { icon, title, place }))
}

pub fn index_of(item: &glib::Object) -> Option<usize> {
    item.downcast_ref::<gtk::StringObject>()?
        .string()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::cycle;

    #[test]
    fn cycle_wraps_both_ways() {
        assert_eq!(cycle(4, Some(1), 1).collect::<Vec<_>>(), vec![2, 3, 0, 1]);
        assert_eq!(cycle(4, Some(1), -1).collect::<Vec<_>>(), vec![0, 3, 2, 1]);
        assert_eq!(cycle(3, None, 1).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(cycle(3, None, -1).collect::<Vec<_>>(), vec![2, 1, 0]);
        assert_eq!(cycle(0, Some(5), 1).count(), 0);
    }
}
