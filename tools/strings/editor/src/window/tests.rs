// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

use super::*;
use breve_strings::po::Entry;
use breve_strings::po::Reference;

fn entry() -> Entry {
    Entry {
        id: "Open the Room".to_owned(),
        references: vec![Reference {
            file: "src/chat.blp".to_owned(),
            line: 72,
        }],
        notes: vec!["Blueprint: the title of Adw.StatusPage.".to_owned()],
        ..Entry::default()
    }
}

fn texts() -> Vec<String> {
    vec!["Show the Room".to_owned()]
}

#[test]
fn search_covers_texts_place_notes() {
    let marks = Marks::default();
    for query in ["open the", "SHOW", "chat.blp:72", "statuspage", ""] {
        assert!(
            shows(&entry(), &texts(), marks, Show::All, query),
            "{query}"
        );
    }
    assert!(!shows(&entry(), &texts(), marks, Show::All, "absent"));
}

#[test]
fn show_choice_filters_marks_files() {
    let edited = Marks {
        edited: true,
        ..Marks::default()
    };
    assert!(shows(&entry(), &texts(), edited, Show::Edited, ""));
    assert!(!shows(&entry(), &texts(), edited, Show::Unsaved, ""));
    assert!(!shows(&entry(), &texts(), edited, Show::Errors, ""));
    assert!(shows(&entry(), &texts(), edited, Show::Blueprint, ""));
    assert!(!shows(&entry(), &texts(), edited, Show::Rust, ""));
    assert!(!shows(&entry(), &texts(), edited, Show::Metadata, ""));
    assert!(shows(&entry(), &texts(), edited, Show::NotReviewed, ""));
    let reviewed = Marks {
        reviewed: true,
        ..Marks::default()
    };
    assert!(!shows(&entry(), &texts(), reviewed, Show::NotReviewed, ""));
    assert_eq!(Show::of(1), Show::NotReviewed);
    assert_eq!(SHOWS.len(), 11);
}

#[test]
fn step_stops_at_ends() {
    let none = gtk::INVALID_LIST_POSITION;
    assert_eq!(step_position(none, 5, 1), Some(0));
    assert_eq!(step_position(none, 5, -1), Some(4));
    assert_eq!(step_position(2, 5, 1), Some(3));
    assert_eq!(step_position(4, 5, 1), None);
    assert_eq!(step_position(0, 5, -1), None);
    assert_eq!(step_position(0, 0, 1), None);
}

#[test]
fn warnings_choice_shows_warning() {
    let warned = Marks {
        warning: true,
        ..Marks::default()
    };
    assert!(shows(&entry(), &texts(), warned, Show::Warnings, ""));
    assert!(!shows(
        &entry(),
        &texts(),
        Marks::default(),
        Show::Warnings,
        ""
    ));
}

fn site_entry() -> Entry {
    Entry {
        id: "Get Breve".to_owned(),
        context: Some(breve_strings::site::CONTEXT.to_owned()),
        references: vec![Reference {
            file: "site/index.html".to_owned(),
            line: 31,
        }],
        ..Entry::default()
    }
}

#[test]
fn site_and_app_shown_apart() {
    let marks = Marks::default();
    assert!(shows(&site_entry(), &texts(), marks, Show::Site, ""));
    assert!(!shows(&site_entry(), &texts(), marks, Show::App, ""));
    assert!(!shows(&entry(), &texts(), marks, Show::Site, ""));
    assert!(shows(&entry(), &texts(), marks, Show::App, ""));
    assert!(shows(
        &site_entry(),
        &texts(),
        marks,
        Show::Site,
        "index.html"
    ));
}

#[test]
fn show_choice_has_label() {
    assert_eq!(Show::of(SHOWS.len() as u32 - 1), Show::App);
    assert_eq!(Show::of(99), Show::All);
}
