// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Reviewed mark for the open string (Ctrl+M). Setting the mark moves to the next shown string
//! that isn't reviewed.

use std::rc::Rc;

use crate::window::Ui;

pub fn toggle(ui: &Rc<Ui>) {
    let Some(index) = ui.current() else {
        ui.status.note("Select a string first", false);
        return;
    };
    match ui.state.toggle_reviewed(index) {
        Ok(true) => {
            // Found before the refilter, which can hide the open string.
            let next = ui.next_shown(|i| !ui.state.is_reviewed(i));
            ui.changed(index);
            ui.refilter();
            match next {
                Some(next) => {
                    ui.reveal(next);
                    ui.focus_field();
                }
                None => ui.status.note("All shown strings are reviewed", false),
            }
        }
        Ok(false) => {
            ui.changed(index);
            ui.refilter();
        }
        Err(error) => ui.fail(&format!("Couldn't save the mark: {error}")),
    }
}

pub fn label(reviewed: bool) -> &'static str {
    if reviewed {
        "Reviewed"
    } else {
        "Mark Reviewed"
    }
}
