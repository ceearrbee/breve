// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The actions of the window, their keys, the main menu and the list of keys.

use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

use crate::window::Ui;

/// Action name, accelerators and description, as the keys list shows them.
pub const KEYS: &[(&str, &[&str], &str)] = &[
    ("find", &["<Control>f"], "Find a string"),
    ("next", &["<Alt>Down"], "Next string"),
    ("previous", &["<Alt>Up"], "Previous string"),
    (
        "next-problem",
        &["<Control>e"],
        "Next string with a problem",
    ),
    (
        "previous-problem",
        &["<Shift><Control>e"],
        "Previous string with a problem",
    ),
    (
        "review",
        &["<Control>m"],
        "Mark the string reviewed and go to the next one",
    ),
    (
        "replace",
        &["<Control>h"],
        "Find and replace in all strings",
    ),
    ("help-pages", &["<Control>k"], "Edit the help pages"),
    ("save", &["<Control>s"], "Save po/review.po"),
    ("reload", &["<Control>r"], "Reload po/review.po"),
    ("preview", &["<Control>p"], "Show the edits in Breve"),
    ("stop-preview", &[], "Stop the Preview Breve"),
    ("surfaces", &["<Control>l"], "List the surfaces of Breve"),
    (
        "next-surface",
        &["<Control>period"],
        "Open the next surface in Breve",
    ),
    ("surface-done", &["<Control>d"], "Mark the surface done"),
    ("all-strings", &[], "Show all strings again"),
    ("apply", &["<Control>Return"], "Apply the edits"),
    ("output", &["<Control>o"], "Show the output of the commands"),
    ("shortcuts", &["<Control>question"], "Show the keys"),
    ("close", &["<Control>w", "<Control>q"], "Close the editor"),
];

pub fn actions(ui: &Rc<Ui>) {
    for (name, accels, _) in KEYS {
        let action = gio::SimpleAction::new(name, None);
        let weak = Rc::downgrade(ui);
        let name = *name;
        action.connect_activate(move |_, _| {
            if let Some(ui) = weak.upgrade() {
                run(&ui, name);
            }
        });
        ui.window.add_action(&action);
        if let Some(app) = ui.window.application() {
            app.set_accels_for_action(&format!("win.{name}"), accels);
        }
    }
}

fn run(ui: &Rc<Ui>, name: &str) {
    match name {
        "find" => {
            ui.find();
        }
        "next" => ui.step(1),
        "previous" => ui.step(-1),
        "next-problem" => ui.problem(1),
        "previous-problem" => ui.problem(-1),
        "review" => crate::review_mark::toggle(ui),
        "replace" => crate::replace_dialog::present(ui, "", ""),
        "help-pages" => crate::help_pane::present(ui),
        "save" => ui.save(),
        "reload" => crate::watch::ask_reload(ui),
        "preview" => crate::preview::start(ui),
        "stop-preview" => crate::preview::stop(ui),
        "surfaces" => crate::surfaces_pane::present(ui),
        "next-surface" => crate::surfaces_pane::next(ui),
        "surface-done" => crate::surfaces_pane::toggle_done(ui),
        "all-strings" => {
            ui.keep_to(None);
        }
        "apply" => crate::apply::start(ui),
        "output" => crate::status::show_log(&ui.window, &ui.status.log_text()),
        "shortcuts" => show_keys(&ui.window),
        "close" => {
            ui.window.close();
        }
        _ => {}
    }
}

pub fn main_menu() -> gtk::MenuButton {
    let menu = gio::Menu::new();
    menu.append(Some("Surfaces of Breve"), Some("win.surfaces"));
    menu.append(Some("Next Surface"), Some("win.next-surface"));
    menu.append(Some("Find and Replace"), Some("win.replace"));
    menu.append(Some("Help Pages"), Some("win.help-pages"));
    menu.append(Some("Reload po/review.po"), Some("win.reload"));
    menu.append(Some("Output"), Some("win.output"));
    menu.append(Some("Keyboard Shortcuts"), Some("win.shortcuts"));
    gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .tooltip_text("Main Menu")
        .menu_model(&menu)
        .primary(true)
        .build()
}

pub fn accel_label(accel: &str) -> String {
    gtk::accelerator_parse(accel)
        .map(|(key, mods)| gtk::accelerator_get_label(key, mods).to_string())
        .unwrap_or_default()
}

fn show_keys(parent: &adw::ApplicationWindow) {
    let group = adw::PreferencesGroup::new();
    for (_, accels, what) in KEYS.iter().filter(|(_, accels, _)| !accels.is_empty()) {
        let keys: Vec<String> = accels.iter().map(|a| accel_label(a)).collect();
        let row = adw::ActionRow::builder().title(*what).build();
        row.add_suffix(
            &gtk::Label::builder()
                .label(keys.join(", "))
                .css_classes(["dim-label"])
                .build(),
        );
        group.add(&row);
    }
    let search = adw::ActionRow::builder()
        .title("Clear the search")
        .subtitle("In the search field")
        .build();
    search.add_suffix(
        &gtk::Label::builder()
            .label("Esc")
            .css_classes(["dim-label"])
            .build(),
    );
    group.add(&search);
    let page = adw::PreferencesPage::new();
    page.add(&group);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title("Keyboard Shortcuts")
        .content_width(460)
        .content_height(560)
        .child(&toolbar)
        .build();
    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_key_named_once() {
        let mut names: Vec<&str> = KEYS.iter().map(|(name, _, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), KEYS.len());
        let mut accels: Vec<&str> = KEYS
            .iter()
            .flat_map(|(_, a, _)| a.iter().copied())
            .collect();
        accels.sort_unstable();
        let before = accels.len();
        accels.dedup();
        assert_eq!(accels.len(), before, "a key does two things");
    }

    #[test]
    fn each_key_parses() {
        if gtk::init().is_err() {
            eprintln!("no display: skipped");
            return;
        }
        for (name, accels, _) in KEYS {
            for accel in *accels {
                assert!(gtk::accelerator_parse(*accel).is_some(), "{name}: {accel}");
            }
        }
    }
}
