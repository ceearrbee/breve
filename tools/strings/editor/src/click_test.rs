// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Clicking a row in the list opens that string's page.

use adw::prelude::*;
use gtk::glib;

use crate::state::State;
use crate::window::Ui;

const REVIEW: &str = r#"msgid ""
msgstr ""
"Content-Type: text/plain; charset=UTF-8\n"

#: src/a.blp:1
msgid "First Text"
msgstr "First Text"

#: src/b.blp:2
msgid "Second Text"
msgstr "Second Text"
"#;

fn spin() {
    let context = glib::MainContext::default();
    for _ in 0..50 {
        while context.iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn row_click_opens_page() {
    if adw::init().is_err() {
        eprintln!("no display: skipped");
        return;
    }
    let root = std::env::temp_dir().join(format!("breve-strings-click-{}", std::process::id()));
    std::fs::create_dir_all(root.join("po")).unwrap();
    std::fs::write(root.join("po/review.po"), REVIEW).unwrap();
    let app = adw::Application::builder()
        .application_id("io.github.ceearrbee.BreveStringsTest")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    let ui = Ui::build(&app, State::load(&root).unwrap());
    ui.window.present();
    spin();
    assert!(ui.click_row(1), "no row to click");
    // The page opens after one or more main loop iterations; a loaded machine needs more.
    for _ in 0..20 {
        spin();
        if ui.shown_title() == "Second Text" {
            break;
        }
    }
    assert_eq!(ui.shown_title(), "Second Text");
    ui.activate_row(0);
    for _ in 0..20 {
        spin();
        if ui.shown_title() == "First Text" {
            break;
        }
    }
    assert_eq!(ui.shown_title(), "First Text");
    ui.search("Second");
    for _ in 0..20 {
        spin();
        if ui.shown_title() == "Second Text" {
            break;
        }
    }
    assert_eq!(ui.shown_title(), "Second Text");
    assert_eq!(ui.apply_label(), "Apply");
    assert!(!ui.apply_sensitive());
    assert_eq!(ui.page_apply_label().as_deref(), Some("Apply"));
    assert_eq!(ui.page_apply_sensitive(), Some(false));
    // A refresh holds and frees the actions; with no edits the button stays off.
    let apply = ui
        .window
        .lookup_action("apply")
        .and_downcast::<gtk::gio::SimpleAction>()
        .unwrap();
    apply.set_enabled(false);
    apply.set_enabled(true);
    spin();
    assert!(!ui.apply_sensitive());
    assert_eq!(ui.page_apply_sensitive(), Some(false));
    ui.state.draft.borrow_mut().set(0, 0, "Updated First Text");
    ui.changed(0);
    assert_eq!(ui.apply_label(), "Apply (1)");
    assert!(ui.apply_sensitive());
    assert_eq!(ui.page_apply_label().as_deref(), Some("Apply (1)"));
    assert_eq!(ui.page_apply_sensitive(), Some(true));
    ui.set_applying(true);
    assert!(!ui.apply_sensitive());
    assert_eq!(ui.page_apply_sensitive(), Some(false));
    ui.set_applying(false);
    assert!(ui.apply_sensitive());
    assert_eq!(ui.page_apply_sensitive(), Some(true));
    ui.state.draft.borrow_mut().set(1, 0, "Updated Second Text");
    ui.changed(1);
    assert_eq!(ui.apply_label(), "Apply (2)");
    assert!(ui.apply_sensitive());
    ui.window.destroy();
    let _ = std::fs::remove_dir_all(&root);
}

// Handlers hold the `Ui` weakly; the window must own it or it goes dead after startup.
#[test]
fn window_releases_ui_at_close() {
    if adw::init().is_err() {
        eprintln!("no display: skipped");
        return;
    }
    let root = std::env::temp_dir().join(format!("breve-strings-keep-{}", std::process::id()));
    std::fs::create_dir_all(root.join("po")).unwrap();
    std::fs::write(root.join("po/review.po"), REVIEW).unwrap();
    let app = adw::Application::builder()
        .application_id("io.github.ceearrbee.BreveStringsKeep")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.register(None::<&gtk::gio::Cancellable>).unwrap();
    let ui = Ui::build(&app, State::load(&root).unwrap());
    ui.window.present();
    let weak = std::rc::Rc::downgrade(&ui);
    let window = ui.window.clone();
    drop(ui);
    spin();
    let ui = weak.upgrade().expect("the window keeps its Ui");
    assert!(ui.click_row(1), "no row to click");
    drop(ui);
    for _ in 0..20 {
        spin();
        if weak
            .upgrade()
            .is_some_and(|ui| ui.shown_title() == "Second Text")
        {
            break;
        }
    }
    assert_eq!(
        weak.upgrade().map(|ui| ui.shown_title()).as_deref(),
        Some("Second Text")
    );
    window.destroy();
    spin();
    assert!(weak.upgrade().is_none(), "a closed window lets its Ui go");
    let _ = std::fs::remove_dir_all(&root);
}
