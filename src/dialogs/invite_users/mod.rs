//! Invite People form dialog. Invitees whose invites failed stay selected for a retry. Every entry
//! point that invites someone to a room opens it through [`present`].

mod choice;
mod parts;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::OwnedUserId;

use crate::domain::invite_state::InviteState;
use choice::{InviteCandidate, Link, Selection};
use parts::Results;

pub(crate) fn present(parent: &impl IsA<gtk::Widget>, room: matrix_sdk::Room) {
    let ui = Ui::new(parent.as_ref(), room);
    ui.connect_signals();
    let held = RefCell::new(Some(Rc::clone(&ui)));
    ui.dialog.connect_closed(move |_| {
        if let Some(ui) = held.take() {
            ui.closed.set(true);
        }
    });
    ui.dialog.present(Some(parent));
    ui.search.grab_focus();
}

// Handlers hold it weakly. The dialog holds it while it is open, and a running invite holds it
// until it finishes.
struct Ui {
    dialog: adw::Dialog,
    page: adw::PreferencesPage,
    invite: gtk::Button,
    chips: gtk::FlowBox,
    search: gtk::SearchEntry,
    results: Results,
    statement: gtk::Label,
    copy: Option<gtk::Button>,
    link: Option<String>,
    room: matrix_sdk::Room,
    own: Option<String>,
    parent: glib::WeakRef<gtk::Widget>,
    closed: Cell<bool>,
    selection: RefCell<Selection>,
    checks: RefCell<HashMap<String, gtk::CheckButton>>,
    /// Only the answer to the newest search fills the list.
    generation: crate::support::generation::Generation,
    /// The running search, which a new keystroke cancels along with its requests.
    search_task: RefCell<Option<tokio::task::AbortHandle>>,
    sending: Cell<bool>,
}

impl Ui {
    fn new(parent: &gtk::Widget, room: matrix_sdk::Room) -> Rc<Self> {
        let room_name = crate::matrix::room_label(&room);
        let form = crate::support::dialog::Form::new(
            &gettextrs::gettext("Invite People"),
            &room_name,
            &choice::invite_label(0),
        );

        let chips = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(6)
            .row_spacing(6)
            .max_children_per_line(4)
            .visible(false)
            .build();
        chips.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Selected people",
        ))]);
        let search = gtk::SearchEntry::builder()
            .placeholder_text(gettextrs::gettext("Search by name or user ID"))
            .input_hints(crate::support::widgets::IDENTIFIER)
            .build();
        search.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Search by name or user ID",
        ))]);
        let statement = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .selectable(true)
            .visible(false)
            .css_classes(["error"])
            .build();
        let results = Results::new();
        let top = adw::PreferencesGroup::new();
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .build();
        column.append(&statement);
        column.append(&chips);
        column.append(&search);
        column.append(&results.stack);
        top.add(&column);

        let alias = room.canonical_alias();
        let address_link = crate::shell::room_copy::room_link(&room, alias.as_deref());
        let link = choice::link_of(room.is_dm(), alias.is_some(), &address_link);
        let (link_group, copy) = parts::link_group(&link);
        let page = adw::PreferencesPage::new();
        page.add(&top);
        page.add(&link_group);

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&page));
        form.set_body(&toasts);
        form.dialog.set_content_height(560);
        let own = room.client().user_id().map(ToString::to_string);
        Rc::new(Self {
            dialog: form.dialog,
            page,
            invite: form.action,
            chips,
            search,
            results,
            statement,
            copy,
            link: match link {
                Link::Shown(link) => Some(link),
                Link::Missing(_) => None,
            },
            room,
            own,
            parent: parent.downgrade(),
            closed: Cell::new(false),
            selection: RefCell::new(Selection::default()),
            checks: RefCell::new(HashMap::new()),
            generation: crate::support::generation::Generation::default(),
            search_task: RefCell::new(None),
            sending: Cell::new(false),
        })
    }

    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.invite.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, Ui::send)
        ));
        self.search.connect_activate(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, |ui| {
                if ui.invite.is_sensitive() {
                    ui.send();
                }
            })
        ));
        // The search field takes Escape, so close the dialog here.
        self.search.connect_stop_search(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, |ui| {
                ui.dialog.close();
            })
        ));
        self.search.connect_search_changed(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, Ui::run_search)
        ));
        self.results.try_again.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, Ui::run_search)
        ));
        if let (Some(copy), Some(link)) = (&self.copy, self.link.clone()) {
            copy.connect_clicked(move |button| {
                button.clipboard().set_text(&link);
                crate::support::widgets::toast_near(button, &gettextrs::gettext("Link copied"));
            });
        }
    }

    // A full user ID counts as a result even if the directory has no match.
    fn run_search(self: &Rc<Self>) {
        let term = self.search.text().trim().to_owned();
        let current = self.generation.bump();
        if let Some(task) = self.search_task.take() {
            task.abort();
        }
        if term.chars().count() < 2 {
            self.results.clear();
            self.checks.borrow_mut().clear();
            self.results.stack.set_visible_child_name(parts::HINT);
            return;
        }
        self.results.stack.set_visible_child_name(parts::SEARCHING);
        let room = self.room.clone();
        let weak = Rc::downgrade(self);
        let (send, answer) = tokio::sync::oneshot::channel();
        self.search_task
            .replace(Some(crate::support::runtime::spawn_abortable(async move {
                let found = crate::matrix::find_users(&room.client(), &term).await;
                let ids: Vec<String> = found
                    .found_users
                    .iter()
                    .map(|p| p.user_id.clone())
                    .collect();
                let states = crate::matrix::member_states(&room, &ids).await;
                send.send((found, states)).ok();
            })));
        glib::spawn_future_local(async move {
            // A cancelled search sends nothing.
            let Ok((found, states)) = answer.await else {
                return;
            };
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if !ui.generation.is_current(current) {
                return;
            }
            if found.found_users.is_empty() && found.directory_failed {
                ui.results.failure.set_description(Some(&gettextrs::gettext(
                    "Try again, or enter the full user ID, such as @name:example.org.",
                )));
                ui.results.stack.set_visible_child_name(parts::FAILED);
                return;
            }
            ui.fill(found, &states);
        });
    }

    fn fill(
        self: &Rc<Self>,
        found: crate::matrix::UsersFound,
        states: &HashMap<String, MembershipState>,
    ) {
        self.results.clear();
        self.checks.borrow_mut().clear();
        let note = if found.found_users.is_empty() {
            Some(gettextrs::gettext(
                "Nobody found. Enter the full user ID, such as @name:example.org.",
            ))
        } else if found.directory_failed {
            Some(gettextrs::gettext(
                "The homeserver didn't answer the search. Only the user ID shows.",
            ))
        } else {
            None
        };
        for user in found.found_users {
            let person = InviteCandidate::new(&user.user_id, &user.display_name);
            let state = InviteState::of(states.get(&person.user_id));
            let refusal = choice::standing(&person.user_id, self.own.as_deref(), state);
            let selected = self.selection.borrow().contains(&person.user_id);
            let (row, check) = parts::user_row(&person, refusal, selected);
            if refusal.is_none() {
                let weak = Rc::downgrade(self);
                check.connect_toggled(move |check| {
                    with(&weak, |ui| ui.toggle(check, &person, state));
                });
                self.checks.borrow_mut().insert(user.user_id.clone(), check);
            }
            self.results.list.append(&row);
        }
        self.results.show_rows(note.as_deref());
    }

    fn toggle(
        self: &Rc<Self>,
        check: &gtk::CheckButton,
        person: &InviteCandidate,
        state: InviteState,
    ) {
        let refused = if check.is_active() {
            let added = self
                .selection
                .borrow_mut()
                .add(person.clone(), self.own.as_deref(), state);
            !matches!(added, Ok(()) | Err(choice::Refusal::Duplicate))
        } else {
            self.selection.borrow_mut().remove(&person.user_id);
            false
        };
        if refused {
            check.set_active(false);
        }
        self.show_selection();
    }

    fn unselect(self: &Rc<Self>, user_id: &str) {
        self.selection.borrow_mut().remove(user_id);
        let check = self.checks.borrow().get(user_id).cloned();
        // The check box handler has already seen that the user is gone.
        if let Some(check) = check {
            check.set_active(false);
        }
        self.show_selection();
        self.search.grab_focus();
    }

    fn show_selection(self: &Rc<Self>) {
        self.chips.remove_all();
        let people = self.selection.borrow().invite_candidates().to_vec();
        for person in &people {
            let (chip, remove) = parts::chip(person);
            let weak = Rc::downgrade(self);
            let user_id = person.user_id.clone();
            remove.connect_clicked(move |_| with(&weak, |ui| ui.unselect(&user_id)));
            self.chips.append(&chip);
        }
        self.chips.set_visible(!people.is_empty());
        self.invite.set_label(&choice::invite_label(people.len()));
        self.invite
            .update_property(&[gtk::accessible::Property::Label(
                &choice::invite_description(people.len()),
            )]);
        self.invite
            .set_sensitive(!people.is_empty() && !self.sending.get());
    }

    fn send(self: &Rc<Self>) {
        let people = self.selection.borrow().invite_candidates().to_vec();
        if people.is_empty() || self.sending.replace(true) {
            return;
        }
        self.page.set_sensitive(false);
        self.invite.set_sensitive(false);
        self.statement.set_visible(false);
        let to_invite: Vec<(String, OwnedUserId)> = people
            .iter()
            .filter_map(|p| {
                Some((
                    p.user_id.clone(),
                    OwnedUserId::try_from(p.user_id.as_str()).ok()?,
                ))
            })
            .collect();
        let room = self.room.clone();
        let ui = Rc::clone(self);
        glib::spawn_future_local(async move {
            let (invited, failed) = crate::support::runtime::spawn_tokio(async move {
                crate::chat::invitees::send_invites(
                    &room,
                    to_invite,
                    crate::matrix::bulk::PACING,
                    |error| {
                        tracing::warn!(%error, "failed to send invite");
                        crate::domain::error_text::reason_of(&error)
                    },
                )
                .await
            })
            .await
            // Which invites went out is unknown, so each counts as failed and stays selected.
            .unwrap_or_else(|_| {
                let why = std::iter::repeat(gettextrs::gettext(
                    "Action stopped due to an error. See the log for details.",
                ));
                let asked = people.iter().filter(|p| OwnedUserId::try_from(p.user_id.as_str()).is_ok());
                (Vec::new(), asked.map(|p| p.user_id.clone()).zip(why).collect())
            });
            ui.finish(&people, &invited, &failed);
        });
    }

    // If no invite failed, the dialog closes and a toast on the window says who was invited.
    fn finish(
        self: &Rc<Self>,
        people: &[InviteCandidate],
        invited: &[String],
        failed: &[(String, String)],
    ) {
        self.sending.set(false);
        self.page.set_sensitive(true);
        let name_of = |id: &str| {
            people
                .iter()
                .find(|p| p.user_id == id)
                .map_or_else(|| id.to_owned(), |p| p.label().to_owned())
        };
        let invited_names: Vec<String> = invited.iter().map(|id| name_of(id)).collect();
        let failed_named: Vec<(String, String)> = failed
            .iter()
            .map(|(id, why)| (name_of(id), why.clone()))
            .collect();
        let statement = choice::result_statement(&invited_names, &failed_named);
        let failed_ids: Vec<String> = failed.iter().map(|(id, _)| id.clone()).collect();
        self.selection.borrow_mut().keep_failed(&failed_ids);
        // If the dialog is already closed, show the result on its parent window.
        if failed.is_empty() || self.closed.get() {
            self.dialog.close();
            // If the tab is closed or out of sight, the active window shows the toast.
            crate::support::toast::toast_near_or_active(self.parent.upgrade(), &statement);
            return;
        }
        self.statement.set_label(&statement);
        self.statement.set_visible(true);
        self.show_selection();
        // Refresh the rows so they show who is invited now.
        self.run_search();
    }
}

fn with(weak: &Weak<Ui>, then: impl FnOnce(&Rc<Ui>)) {
    if let Some(ui) = weak.upgrade() {
        then(&ui);
    }
}
