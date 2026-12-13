// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Watches the review file for changes by another program (a new `just strings`, a manual edit)
//! and handles the Reload action.

use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

use crate::window::Ui;

#[derive(Debug, PartialEq, Eq)]
pub enum OnChange {
    /// The file is what the editor wrote.
    Nothing,
    /// Read the file; the editor holds no edit that it lacks.
    Read,
    /// Keep the edits, and say how to read the file.
    Tell,
}

pub fn on_change(matches_disk: bool, unsaved: usize) -> OnChange {
    if matches_disk {
        OnChange::Nothing
    } else if unsaved == 0 {
        OnChange::Read
    } else {
        OnChange::Tell
    }
}

pub fn follow_review(ui: &Rc<Ui>) {
    let file = gio::File::for_path(ui.state.root.join(crate::state::REVIEW));
    let Ok(monitor) = file.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) else {
        ui.fail("Changes to po/review.po from other programs aren't tracked");
        return;
    };
    let weak = Rc::downgrade(ui);
    monitor.connect_changed(move |_, _, _, event| {
        if !matches!(
            event,
            gio::FileMonitorEvent::ChangesDoneHint | gio::FileMonitorEvent::Created
        ) {
            return;
        }
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if ui.refreshing() {
            return;
        }
        let (matches, unsaved) = {
            let draft = ui.state.draft.borrow();
            (draft.matches_disk(), draft.unsaved_count())
        };
        match on_change(matches, unsaved) {
            OnChange::Nothing => {}
            OnChange::Read => read_again(&ui, "Another program changed po/review.po. It was reloaded."),
            OnChange::Tell => ui.fail(
                "Another program changed po/review.po. Ctrl+R reloads it and discards unsaved edits.",
            ),
        }
    });
    ui.window.connect_unrealize(move |_| {
        monitor.cancel();
    });
}

fn read_again(ui: &Rc<Ui>, note: &str) {
    match ui.state.reload() {
        Ok(()) => {
            ui.reload();
            ui.status.note(note, false);
        }
        Err(error) => ui.fail(&error),
    }
}

/// Reloads the review file. Unsaved edits are lost; the user confirms first.
pub fn ask_reload(ui: &Rc<Ui>) {
    // A save while the question is open would keep the edits that the question says are lost.
    if let Some(source) = ui.autosave.take() {
        source.remove();
    }
    let unsaved = ui.state.draft.borrow().unsaved_count();
    if unsaved == 0 {
        read_again(ui, "po/review.po was reloaded");
        return;
    }
    let dialog = adw::AlertDialog::new(
        Some("Reload po/review.po?"),
        Some(&format!(
            "{unsaved} edits are not saved. Reloading the file discards them."
        )),
    );
    dialog.add_responses(&[("keep", "Keep the Edits"), ("read", "Reload")]);
    dialog.set_response_appearance("read", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("keep"));
    dialog.set_close_response("keep");
    let weak = Rc::downgrade(ui);
    dialog.connect_response(Some("read"), move |_, _| {
        if let Some(ui) = weak.upgrade() {
            read_again(&ui, "po/review.po was reloaded");
        }
    });
    let weak = Rc::downgrade(ui);
    dialog.connect_response(Some("keep"), move |_, _| {
        if let Some(ui) = weak.upgrade() {
            ui.save_soon();
        }
    });
    dialog.present(Some(&ui.window));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_change_reads_or_tells() {
        assert_eq!(on_change(true, 3), OnChange::Nothing, "our own save");
        assert_eq!(on_change(false, 0), OnChange::Read);
        assert_eq!(on_change(false, 2), OnChange::Tell, "the edits stay");
    }
}
