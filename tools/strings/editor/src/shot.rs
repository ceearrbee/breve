// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `--shot <file.png> [text] [edit]`: opens the first string that holds `text`, sets its text to
//! `edit`, saves a screenshot of the window to the file and quits. Works without a screenshot tool.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{glib, gsk};

use crate::window::Ui;

pub struct Shot {
    pub path: PathBuf,
    pub find: Option<String>,
    pub edit: Option<String>,
}

impl Shot {
    pub fn from_args(args: &[String]) -> Option<Self> {
        let at = args.iter().position(|arg| arg == "--shot")?;
        Some(Self {
            // Absolute, since main enters the repository root before the shot.
            path: std::path::absolute(args.get(at + 1)?).ok()?,
            find: args.get(at + 2).cloned(),
            edit: args.get(at + 3).cloned(),
        })
    }

    pub fn take(self, ui: &Rc<Ui>) {
        if let Some(find) = &self.find {
            let index = ui
                .state
                .draft
                .borrow()
                .entries
                .iter()
                .position(|entry| entry.id.contains(find.as_str()));
            if let Some(index) = index {
                if let Some(edit) = &self.edit {
                    ui.state.draft.borrow_mut().set(index, 0, edit);
                    ui.changed(index);
                }
                ui.reveal(index);
            }
        }
        let ui = ui.clone();
        glib::timeout_add_local_once(Duration::from_secs(2), move || {
            if let Err(error) = write(&ui.window, &self.path) {
                eprintln!("{}: {error}", self.path.display());
            }
            // Discard the edit; closing would otherwise save what the draft holds.
            if let Err(error) = ui.state.reload() {
                eprintln!("{error}");
            }
            ui.window.close();
        });
    }
}

fn write(window: &adw::ApplicationWindow, path: &std::path::Path) -> Result<(), String> {
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snapshot = gtk::Snapshot::new();
    let (width, height) = (f64::from(window.width()), f64::from(window.height()));
    paintable.snapshot(&snapshot, width, height);
    let node = snapshot.to_node().ok_or("the window drew nothing")?;
    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None).map_err(|e| e.to_string())?;
    let texture = renderer.render_texture(&node, None);
    renderer.unrealize();
    texture.save_to_png(path).map_err(|e| e.to_string())
}
