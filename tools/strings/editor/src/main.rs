// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The string editor of Breve (`just strings-edit`): lists the strings of `po/review.po`, checks edits like the
//! prose gate, previews them in Breve and applies them with a commit. `po/review.po` stays the one working file.

mod apply;
#[cfg(test)]
mod click_test;
mod help_page;
mod help_pane;
mod keys;
mod list;
mod listen;
mod page;
mod preview;
mod replace_dialog;
mod review_mark;
mod run;
mod shot;
mod similar_group;
mod state;
mod status;
mod surfaces;
mod surfaces_pane;
mod terms_group;
mod watch;
mod window;

use std::path::{Path, PathBuf};

use adw::prelude::*;
use gtk::{gio, glib};

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    // `--surfaces` and `--surface <id>` ask the Preview Breve, with no window.
    if let Some(code) = surfaces::from_args(&args) {
        return if code == std::process::ExitCode::SUCCESS {
            glib::ExitCode::SUCCESS
        } else {
            glib::ExitCode::FAILURE
        };
    }
    let shot = std::cell::Cell::new(shot::Shot::from_args(&args));
    let Some(root) = repository_root() else {
        eprintln!("Start the editor in the Breve repository: just strings-edit");
        return glib::ExitCode::FAILURE;
    };
    // The prose checks read `docs/ste/canonical.txt` relative to the working directory.
    if let Err(error) = std::env::set_current_dir(&root) {
        eprintln!("Can't enter {}: {error}", root.display());
        return glib::ExitCode::FAILURE;
    }
    if !root.join(state::REVIEW).exists() {
        println!("{} is missing. Running 'just strings'…", state::REVIEW);
        let made = std::process::Command::new("just")
            .arg("strings")
            .current_dir(&root)
            .status();
        if !made.is_ok_and(|status| status.success()) {
            return glib::ExitCode::FAILURE;
        }
    }
    let app = adw::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let icons = root.join("src/icons/scalable/actions");
    app.connect_startup(move |_| {
        sourceview::init();
        // Add Breve's bundled icons; a host theme can lack one.
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_search_path(&icons);
        }
    });
    // The window holds its `Ui` (`window::Ui::build`); nothing here keeps one.
    app.connect_activate(move |app| match state::State::load(&root) {
        Ok(state) => {
            let ui = window::Ui::build(app, state);
            listen::listen(&ui);
            ui.window.present();
            match shot.take() {
                Some(shot) => shot.take(&ui),
                None => ui.refresh(),
            }
        }
        Err(error) => {
            eprintln!("{error}");
            failed_window(app, &error);
        }
    });
    app.run_with_args::<&str>(&[])
}

// Shows why the editor didn't start, for desktop launches where no terminal shows the error.
fn failed_window(app: &adw::Application, error: &str) {
    let status = adw::StatusPage::builder()
        .icon_name("dialog-error-symbolic")
        .title("Couldn't Load the Strings")
        .description(error)
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&status));
    adw::ApplicationWindow::builder()
        .application(app)
        .title("Breve Strings")
        .default_width(560)
        .default_height(400)
        .content(&view)
        .build()
        .present();
}

fn repository_root() -> Option<PathBuf> {
    let here = std::env::current_dir().ok()?;
    here.ancestors()
        .find(|dir| is_root(dir))
        .map(Path::to_owned)
}

fn is_root(dir: &Path) -> bool {
    dir.join("justfile").is_file() && dir.join("po").is_dir() && dir.join("src").is_dir()
}
