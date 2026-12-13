//! Forward Message dialog. Conversations that failed stay selected so the user can retry. Open it
//! with [`present`].

mod choice;
mod crop_row;
mod parts;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use matrix_sdk::Client;

use crate::dialogs::choice_set::ChoiceSet;
use crate::support::dialog::Form;
use choice::Target;

/// Adds a Crop row when `picture` is true, meaning the message is a still image.
pub(crate) fn present(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    source_room_id: String,
    event_id: String,
    is_still_image: bool,
) {
    let ui = Ui::new(
        parent.as_ref(),
        client,
        source_room_id,
        event_id,
        is_still_image,
    );
    ui.connect_signals();
    let held = RefCell::new(Some(Rc::clone(&ui)));
    ui.form.dialog.connect_closed(move |_| {
        if let Some(ui) = held.take() {
            ui.closed.set(true);
        }
    });
    ui.form.dialog.present(Some(parent));
    ui.search.grab_focus();
    ui.load();
}

// Handlers hold it weakly. The dialog holds it while shown, and a running forward holds it until
// it ends. Closing the dialog doesn't stop a forward that has started.
struct Ui {
    form: Form,
    page: adw::PreferencesPage,
    chips: gtk::FlowBox,
    search: gtk::SearchEntry,
    list: gtk::ListBox,
    note: gtk::Label,
    statement: gtk::Label,
    client: Client,
    source_room_id: String,
    event_id: String,
    parent: glib::WeakRef<gtk::Widget>,
    closed: Cell<bool>,
    /// Holds every conversation, and stays empty until loading finishes.
    targets: RefCell<Vec<Target>>,
    loaded: Cell<bool>,
    selection: RefCell<ChoiceSet<Target>>,
    send_ids: RefCell<choice::SendIds>,
    checks: RefCell<HashMap<String, gtk::CheckButton>>,
    sending: Cell<bool>,
    crop: Option<Rc<RefCell<Option<crop_row::Crop>>>>,
    /// A different content needs new transaction IDs. With the old IDs, the homeserver returns the
    /// earlier event.
    sent_with: RefCell<choice::LastContent>,
}

impl Ui {
    fn new(
        parent: &gtk::Widget,
        client: Client,
        source_room_id: String,
        event_id: String,
        is_still_image: bool,
    ) -> Rc<Self> {
        let chips = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(6)
            .row_spacing(6)
            .max_children_per_line(4)
            .visible(false)
            .build();
        chips.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Selected conversations",
        ))]);
        let search = gtk::SearchEntry::builder()
            .placeholder_text(gettextrs::gettext("Search conversations"))
            .build();
        search.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Search conversations",
        ))]);
        let statement = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .selectable(true)
            .visible(false)
            .css_classes(["error"])
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .visible(false)
            .build();
        list.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Conversations",
        ))]);
        let note = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .visible(false)
            .css_classes(["dimmed", "caption"])
            .build();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();
        for part in [
            statement.upcast_ref::<gtk::Widget>(),
            chips.upcast_ref(),
            search.upcast_ref(),
            list.upcast_ref(),
            note.upcast_ref(),
        ] {
            column.append(part);
        }
        let group = adw::PreferencesGroup::new();
        let crop = is_still_image.then(|| {
            let (row, held) =
                crop_row::row(client.clone(), source_room_id.clone(), event_id.clone());
            let rows = crate::support::widgets::boxed_list();
            rows.append(&row);
            column.prepend(&rows);
            held
        });
        group.add(&column);
        let page = adw::PreferencesPage::new();
        page.add(&group);

        let form = crate::new_conversation::action_form(
            &gettextrs::gettext("Forward Message"),
            &choice::forward_label(0),
            &page,
        );
        form.dialog.set_content_height(560);
        // Crop opens as a page inside this dialog.
        form.host_pages();
        Rc::new(Self {
            form,
            page,
            chips,
            search,
            list,
            note,
            statement,
            client,
            source_room_id,
            event_id,
            parent: parent.downgrade(),
            closed: Cell::new(false),
            targets: RefCell::new(Vec::new()),
            loaded: Cell::new(false),
            selection: RefCell::new(ChoiceSet::default()),
            send_ids: RefCell::new(choice::SendIds::default()),
            checks: RefCell::new(HashMap::new()),
            sending: Cell::new(false),
            crop,
            sent_with: RefCell::new(choice::LastContent::Nothing),
        })
    }

    // The form handles Cancel, Escape and Ctrl+W.
    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.form.action.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, Ui::send)
        ));
        self.search.connect_activate(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, |ui| {
                if ui.form.action.is_sensitive() {
                    ui.send();
                }
            })
        ));
        // The search field handles Escape itself, so close the dialog here.
        self.search.connect_stop_search(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, |ui| {
                ui.form.dialog.close();
            })
        ));
        self.search.connect_search_changed(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, Ui::render)
        ));
    }

    fn load(self: &Rc<Self>) {
        let client = self.client.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let rooms = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::forward_targets(&client).await
            })
            .await
            .unwrap_or_default();
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut targets: Vec<Target> = rooms
                .iter()
                .map(|room| {
                    Target::with_main_handle(&room.id, &room.name, &room.main_handle)
                        .with_aliases(&room.aliases)
                })
                .collect();
            choice::mark_shared_names(&mut targets);
            ui.targets.replace(targets);
            ui.loaded.set(true);
            ui.render();
        });
    }

    fn render(self: &Rc<Self>) {
        if !self.loaded.get() {
            return;
        }
        let query = self.search.text();
        let (rows, more, total) = {
            let targets = self.targets.borrow();
            let (rows, more) = choice::shown(&targets, &query, choice::ROWS);
            let rows: Vec<Target> = rows.into_iter().cloned().collect();
            (rows, more, targets.len())
        };
        parts::clear(&self.list);
        self.checks.borrow_mut().clear();
        self.list.set_visible(!rows.is_empty());
        let note = choice::note(total, rows.len(), more);
        self.note.set_label(note.as_deref().unwrap_or_default());
        self.note.set_visible(note.is_some());
        for target in rows {
            let selected = self.selection.borrow().contains(&target.room_id);
            let (row, check) = parts::target_row(&target, selected);
            self.checks
                .borrow_mut()
                .insert(target.room_id.clone(), check.clone());
            let weak = Rc::downgrade(self);
            check.connect_toggled(move |check| {
                with(&weak, |ui| ui.toggle(check, &target));
            });
            self.list.append(&row);
        }
    }

    fn toggle(self: &Rc<Self>, check: &gtk::CheckButton, target: &Target) {
        if check.is_active() {
            self.selection.borrow_mut().add(target.clone());
        } else {
            self.selection.borrow_mut().remove(&target.room_id);
        }
        self.show_selection();
    }

    fn unselect(self: &Rc<Self>, room_id: &str) {
        self.selection.borrow_mut().remove(room_id);
        let check = self.checks.borrow().get(room_id).cloned();
        // The check button's toggle handler finds the conversation already removed, and it
        // redraws the chips.
        match check {
            Some(check) if check.is_active() => check.set_active(false),
            _ => self.show_selection(),
        }
        self.search.grab_focus();
    }

    fn show_selection(self: &Rc<Self>) {
        self.chips.remove_all();
        let targets = self.selection.borrow().items().to_vec();
        for target in &targets {
            let (chip, remove) = parts::chip(target);
            let weak = Rc::downgrade(self);
            let room_id = target.room_id.clone();
            remove.connect_clicked(move |_| with(&weak, |ui| ui.unselect(&room_id)));
            self.chips.append(&chip);
        }
        self.chips.set_visible(!targets.is_empty());
        let action = &self.form.action;
        action.set_label(&choice::forward_label(targets.len()));
        action.update_property(&[gtk::accessible::Property::Label(
            &choice::forward_description(targets.len()),
        )]);
        parts::end_progress(action);
        action.set_sensitive(choice::action_enabled(targets.len(), self.sending.get()));
    }

    fn send(self: &Rc<Self>) {
        let targets = self.selection.borrow().items().to_vec();
        if !choice::may_start(targets.len(), &self.sending) {
            return;
        }
        self.page.set_sensitive(false);
        self.form.action.set_sensitive(false);
        parts::show_progress(&self.form.action);
        self.statement.set_visible(false);
        let crop = self.crop.as_ref().and_then(|held| held.borrow().clone());
        let content = crop.as_ref().map(|crop| crop.path.clone());
        if choice::content_changed(&self.sent_with.borrow(), content.as_ref()) {
            self.send_ids.replace(choice::SendIds::default());
        }
        self.sent_with
            .replace(choice::LastContent::Content(content));
        let sends = self.send_ids.borrow_mut().of(&targets);
        let (client, source, event_id) = (
            self.client.clone(),
            self.source_room_id.clone(),
            self.event_id.clone(),
        );
        let ui = Rc::clone(self);
        glib::spawn_future_local(async move {
            let worked = crate::support::runtime::spawn_tokio(async move {
                match crop {
                    Some(crop) => Ok(crate::matrix::forward_cropped(
                        &client,
                        &crop.path,
                        &crop.mime,
                        crop.caption.as_deref(),
                        crop.caption_html.as_deref(),
                        &sends,
                    )
                    .await),
                    None => {
                        crate::matrix::forward_message(&client, &source, &event_id, &sends).await
                    }
                }
            })
            .await;
            ui.finish(
                &targets,
                choice::forward_outcome(worked, targets.len()).as_deref(),
            );
        });
    }

    // If nothing failed, closes the dialog and toasts who got the message. `None` means the
    // message couldn't be read, so nothing was sent and the selection stays.
    fn finish(self: &Rc<Self>, targets: &[Target], worked: Option<&[bool]>) {
        self.sending.set(false);
        self.page.set_sensitive(true);
        let Some(worked) = worked else {
            self.report_result(&choice::unreadable_statement(self.closed.get()), false);
            return;
        };
        let sent = choice::split(targets, worked);
        let statement = choice::statement_of(&sent);
        self.send_ids.borrow_mut().settle(&sent);
        choice::keep_failed(&mut self.selection.borrow_mut(), &sent);
        self.report_result(&statement, sent.failed.is_empty());
    }

    // When `done`, or when the dialog is already closed, closes the dialog and shows the statement
    // in a toast. Otherwise shows it in the dialog.
    fn report_result(self: &Rc<Self>, statement: &str, done: bool) {
        if done || self.closed.get() {
            self.form.dialog.close();
            // A forward continues after the dialog closes. If its widget is gone or off screen
            // (such as in an unselected tab), show the result in the active window.
            match self.parent.upgrade().filter(parts::on_screen) {
                Some(parent) => crate::support::widgets::toast_near(&parent, statement),
                None => crate::support::widgets::toast_in_active_window(statement),
            }
            return;
        }
        self.statement.set_label(statement);
        self.statement.set_visible(true);
        self.show_selection();
        self.render();
    }
}

fn with(weak: &Weak<Ui>, then: impl FnOnce(&Rc<Ui>)) {
    if let Some(ui) = weak.upgrade() {
        then(&ui);
    }
}
