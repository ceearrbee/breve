// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Find and Replace (Ctrl+H): lists each change of a word across all strings with a check box
//! and writes only the checked ones.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use breve_strings::replace::{self, Change, Options};

use crate::window::Ui;

// The list shows this many changes; Replace still writes every checked one.
const SHOWN: usize = 200;

struct Form {
    find: adw::EntryRow,
    with: adw::EntryRow,
    whole: adw::SwitchRow,
    case: adw::SwitchRow,
    list: gtk::ListBox,
    more: gtk::Label,
    button: gtk::Button,
    // Each change with its check box, or `None` past [`SHOWN`].
    changes: RefCell<Vec<(Change, Option<gtk::CheckButton>)>>,
}

pub fn present(ui: &Rc<Ui>, find: &str, with: &str) {
    let form = Rc::new(Form {
        find: adw::EntryRow::builder().title("Find").text(find).build(),
        with: adw::EntryRow::builder()
            .title("Replace With")
            .text(with)
            .build(),
        whole: adw::SwitchRow::builder()
            .title("Whole Words")
            .active(true)
            .build(),
        case: adw::SwitchRow::builder().title("Match Case").build(),
        list: gtk::ListBox::builder()
            .css_classes(["boxed-list"])
            .selection_mode(gtk::SelectionMode::None)
            .build(),
        more: gtk::Label::builder()
            .css_classes(["dim-label"])
            .visible(false)
            .build(),
        button: gtk::Button::builder()
            .label("Replace")
            .css_classes(["suggested-action"])
            .sensitive(false)
            .build(),
        changes: RefCell::default(),
    });
    let fields = adw::PreferencesGroup::new();
    fields.add(&form.find);
    fields.add(&form.with);
    fields.add(&form.whole);
    fields.add(&form.case);
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    body.append(&fields);
    body.append(&form.list);
    body.append(&form.more);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&body)
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&form.button);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&scroller));
    let dialog = adw::Dialog::builder()
        .title("Find and Replace")
        .content_width(640)
        .content_height(640)
        .child(&view)
        .build();

    let again = {
        let (ui, form) = (Rc::downgrade(ui), Rc::downgrade(&form));
        move || {
            if let (Some(ui), Some(form)) = (ui.upgrade(), form.upgrade()) {
                fill(&ui, &form);
            }
        }
    };
    for entry in [&form.find, &form.with] {
        let again = again.clone();
        entry.connect_changed(move |_| again());
    }
    for switch in [&form.whole, &form.case] {
        let again = again.clone();
        switch.connect_active_notify(move |_| again());
    }
    let (weak_ui, weak_form, weak_dialog) =
        (Rc::downgrade(ui), Rc::downgrade(&form), dialog.downgrade());
    form.button.connect_clicked(move |_| {
        let done = match (weak_ui.upgrade(), weak_form.upgrade()) {
            (Some(ui), Some(form)) => write(&ui, &form),
            _ => true,
        };
        // A refused write keeps the dialog; the typed text stays.
        if let Some(dialog) = weak_dialog.upgrade().filter(|_| done) {
            dialog.close();
        }
    });
    // The closures hold the form weakly; the dialog holds it until it closes.
    let held = RefCell::new(Some(form.clone()));
    dialog.connect_closed(move |_| {
        held.take();
    });
    fill(ui, &form);
    dialog.present(Some(&ui.window));
    form.find.grab_focus();
}

fn options(form: &Form) -> Options {
    Options {
        whole_word: form.whole.is_active(),
        match_case: form.case.is_active(),
    }
}

fn fill(ui: &Ui, form: &Form) {
    form.list.remove_all();
    let texts: Vec<Vec<String>> = {
        let draft = ui.state.draft.borrow();
        (0..draft.entries.len())
            .map(|i| draft.texts(i).to_vec())
            .collect()
    };
    let found = replace::plan(&texts, &form.find.text(), &form.with.text(), options(form));
    let mut changes = Vec::with_capacity(found.len());
    for (at, change) in found.into_iter().enumerate() {
        let check = (at < SHOWN).then(|| {
            let check = gtk::CheckButton::builder()
                .active(true)
                .valign(gtk::Align::Center)
                .build();
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&change.after)
                .subtitle(format!("Was: {}", change.before))
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            form.list.append(&row);
            check
        });
        changes.push((change, check));
    }
    let count = changes.len();
    form.list.set_visible(count > 0);
    form.more.set_visible(count > SHOWN);
    form.more.set_label(&format!(
        "{} more changes aren't shown. Replace writes them too.",
        count.saturating_sub(SHOWN)
    ));
    form.button.set_sensitive(count > 0);
    form.button.set_label(&if count > 0 {
        format!("Replace ({count})")
    } else {
        "Replace".to_owned()
    });
    *form.changes.borrow_mut() = changes;
}

// Writes the checked changes. Returns false if nothing was written because the list is reloading.
fn write(ui: &Rc<Ui>, form: &Form) -> bool {
    if ui.refreshing() {
        ui.fail("The list is reloading. Try Replace again in a moment.");
        return false;
    }
    let mut written = 0;
    let mut touched = Vec::new();
    for (change, check) in form.changes.borrow().iter() {
        if check.as_ref().is_some_and(|c| !c.is_active()) {
            continue;
        }
        let mut draft = ui.state.draft.borrow_mut();
        // Leave a text alone if it changed or vanished since the list was built.
        if change.index >= draft.entries.len()
            || draft.texts(change.index).get(change.form) != Some(&change.before)
        {
            continue;
        }
        draft.set(change.index, change.form, &change.after);
        written += 1;
        touched.push(change.index);
    }
    touched.dedup();
    ui.changed_many(&touched);
    ui.refilter();
    if touched.contains(&ui.current().unwrap_or(usize::MAX)) {
        ui.reopen();
    }
    ui.save_soon();
    ui.toast(&format!("{written} texts changed"));
    true
}
