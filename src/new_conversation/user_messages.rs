//! One user's messages in one room, newest first. "Get Older Messages" asks the homeserver for more
//! ([`crate::matrix::load_user_messages`]) beyond what this device holds.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use crate::matrix::{SearchError, SearchHit, UserEvents};

use super::search::more_row;
use super::{form_window, set_page};

/// A selected row calls `on_open(hit)` and closes the dialog. A reply's hit names its thread.
pub(crate) fn present_user_messages(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    user: OwnedUserId,
    name: &str,
    on_open: OnOpen,
) {
    let (window, loader) = build(room, user, name, on_open);
    window.present(Some(parent));
    loader.load_more();
}

pub(crate) type OnOpen = Rc<dyn Fn(&SearchHit)>;

// Widget handlers hold the loader weakly. The loader holds the rows.
fn build(room: Room, user: OwnedUserId, name: &str, on_open: OnOpen) -> (adw::Dialog, Rc<Loader>) {
    let window = form_window(&title(name));
    let page = adw::PreferencesPage::new();
    let filter_group = adw::PreferencesGroup::new();
    let entry = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Filter loaded messages"))
        .build();
    filter_group.add(&entry);
    let results = adw::PreferencesGroup::builder()
        .description(gettextrs::gettext(
            "This person's messages in this room, newest first.",
        ))
        .build();
    page.add(&filter_group);
    page.add(&results);
    set_page(&window, &page);

    let loader = Rc::new(Loader {
        room,
        user,
        name: name.to_owned(),
        window: window.downgrade(),
        results,
        on_open,
        hits: RefCell::default(),
        read: RefCell::default(),
        rows: RefCell::default(),
        notes: RefCell::default(),
        next: RefCell::default(),
        error: RefCell::default(),
        filter: RefCell::default(),
        loading: Cell::new(false),
        started: Cell::new(false),
    });
    entry.connect_search_changed(weak!(loader, move |entry| {
        loader.filter.replace(entry.text().trim().to_owned());
        loader.show();
    }));
    crate::support::hold::hold_until_closed(&window, Rc::clone(&loader));
    (window, loader)
}

struct Loader {
    room: Room,
    user: OwnedUserId,
    name: String,
    window: glib::WeakRef<adw::Dialog>,
    results: adw::PreferencesGroup,
    on_open: OnOpen,
    hits: RefCell<Vec<SearchHit>>,
    read: RefCell<UserEvents>,
    rows: RefCell<Vec<(String, adw::ActionRow)>>,
    notes: RefCell<Vec<gtk::Widget>>,
    next: RefCell<Option<String>>,
    error: RefCell<Option<SearchError>>,
    filter: RefCell<String>,
    loading: Cell<bool>,
    started: Cell<bool>,
}

impl Loader {
    fn load_more(self: &Rc<Self>) {
        if self.loading.replace(true) {
            return;
        }
        self.error.replace(None);
        self.show();
        let (room, user, from, read) = (
            self.room.clone(),
            self.user.clone(),
            self.next.borrow().clone(),
            self.read.borrow().clone(),
        );
        let loader = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::load_user_messages(&room, &user, from, read).await
            })
            .await;
            // Closing the dialog frees the loader, so the reply has nowhere to go.
            let Some(loader) = loader.upgrade() else {
                return;
            };
            loader.loading.set(false);
            match answer {
                Ok(page) => {
                    loader.take(page);
                }
                Err(error) => {
                    loader.error.replace(Some(error));
                }
            }
            loader.show();
        });
    }

    // A later request can change or remove a row, so every row after the first change is rebuilt.
    fn take(&self, page: crate::matrix::UserMessagePage) {
        let keep = unchanged_prefix(&self.hits.borrow(), &page.hits);
        let stale = {
            let mut rows = self.rows.borrow_mut();
            let at = keep.min(rows.len());
            rows.split_off(at)
        };
        for (_, row) in stale {
            self.results.remove(&row);
        }
        self.hits.replace(page.hits);
        self.read.replace(page.read);
        // `None` means the end of the history, but it is also the state before the first load.
        // `started` tells them apart.
        self.next.replace(page.next);
        self.started.set(true);
    }

    fn show(self: &Rc<Self>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        for note in self.notes.take() {
            self.results.remove(&note);
        }
        {
            let hits = self.hits.borrow();
            let mut rows = self.rows.borrow_mut();
            for hit in hits.iter().skip(rows.len()) {
                let row = message_row(&window, &self.on_open, hit, &self.name);
                self.results.add(&row);
                rows.push((hit.body.clone(), row));
            }
        }
        let key = crate::support::casefold::key(self.filter.borrow().as_str());
        let mut shown = 0;
        for (body, row) in self.rows.borrow().iter() {
            let pass = crate::support::casefold::contains(body, &key);
            row.set_visible(pass);
            shown += usize::from(pass);
        }
        let error = self.error.borrow().clone();
        let more = self.next.borrow().is_some();
        let count = self.hits.borrow().len();
        let view = View {
            loaded: count,
            shown,
            more,
            started: self.started.get(),
            phase: if self.loading.get() {
                Phase::Loading
            } else if error.is_some() {
                Phase::Failed
            } else {
                Phase::Idle
            },
        };
        let mut notes = Vec::new();
        if let Some(note) = note(&view) {
            notes.push(
                crate::support::widgets::note_row(&note_words(&note, &self.name, error.as_ref()))
                    .upcast(),
            );
        }
        if let Some((title, subtitle)) = more_offer(&view, error.as_ref()) {
            let loader = Rc::downgrade(self);
            let go = move || {
                if let Some(loader) = loader.upgrade() {
                    loader.load_more();
                }
            };
            notes.push(more_row(&title, &subtitle, go).upcast());
        }
        for note in &notes {
            self.results.add(note);
        }
        self.notes.replace(notes);
    }
}

// Counts the rows at the start of `old` that are still correct in `new`. Every later row is stale.
fn unchanged_prefix(old: &[SearchHit], new: &[SearchHit]) -> usize {
    old.iter().zip(new).take_while(|(a, b)| a == b).count()
}

struct View {
    loaded: usize,
    shown: usize,
    more: bool,
    started: bool,
    phase: Phase,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Loading,
    Failed,
}

#[derive(Debug, PartialEq, Eq)]
enum Note {
    Loading,
    Failed,
    NoMessages,
    NoMatch,
    EndOfHistory,
}

fn note(view: &View) -> Option<Note> {
    match view.phase {
        Phase::Loading => return Some(Note::Loading),
        Phase::Failed => return Some(Note::Failed),
        Phase::Idle => {}
    }
    if !view.started {
        return None;
    }
    if view.loaded == 0 && !view.more {
        return Some(Note::NoMessages);
    }
    if view.loaded > 0 && view.shown == 0 {
        return Some(Note::NoMatch);
    }
    if view.loaded > 0 && !view.more {
        return Some(Note::EndOfHistory);
    }
    None
}

fn more_offer(view: &View, error: Option<&SearchError>) -> Option<(String, String)> {
    if view.phase == Phase::Loading {
        return None;
    }
    if let Some(error) = error {
        return Some((gettextrs::gettext("Try again"), failure_words(error)));
    }
    view.more.then(|| {
        (
            gettextrs::gettext("Get Older Messages"),
            gettextrs::gettext("Get more history from the homeserver"),
        )
    })
}

fn note_words(note: &Note, name: &str, error: Option<&SearchError>) -> String {
    match note {
        Note::Loading => gettextrs::gettext("Getting messages…"),
        Note::Failed => error.map_or_else(String::new, failure_words),
        Note::NoMessages => {
            gettextrs::gettext("The homeserver has no messages from {name} in this room.")
                .replace("{name}", name)
        }
        Note::NoMatch => gettextrs::gettext("No loaded messages match the filter."),
        Note::EndOfHistory => gettextrs::gettext("This is all the history the homeserver has."),
    }
}

fn failure_words(error: &SearchError) -> String {
    if error.no_answer {
        return gettextrs::gettext("The homeserver didn't answer. Try again.");
    }
    match error.code.as_deref() {
        Some(code) => gettextrs::gettext("The homeserver refused the request ({code}).")
            .replace("{code}", code),
        None => gettextrs::gettext("The request failed."),
    }
}

fn title(name: &str) -> String {
    gettextrs::gettext("Messages from {name}").replace("{name}", name)
}

// A thread reply opens its thread. The room's timeline doesn't hold the reply.
fn message_row(
    window: &adw::Dialog,
    on_open: &OnOpen,
    hit: &SearchHit,
    name: &str,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(
            &crate::support::time::format_full(hit.timestamp_ms),
        ))
        .subtitle(glib::markup_escape_text(&hit.line(name)))
        .subtitle_lines(4)
        .activatable(true)
        .build();
    let hit = hit.clone();
    row.connect_activated(glib::clone!(
        #[weak]
        window,
        #[strong]
        on_open,
        #[strong]
        hit,
        move |_| {
            on_open(&hit);
            window.close();
        }
    ));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: &str) -> SearchHit {
        SearchHit {
            event_id: id.to_owned(),
            ..SearchHit::default()
        }
    }

    fn hit_with(id: &str, body: &str) -> SearchHit {
        SearchHit {
            body: body.to_owned(),
            ..hit(id)
        }
    }

    #[test]
    fn older_messages_keep_existing_rows() {
        let old = [hit("$a"), hit("$b")];
        let new = [hit("$a"), hit("$b"), hit("$c")];
        assert_eq!(unchanged_prefix(&old, &new), 2);
        assert_eq!(unchanged_prefix(&[], &new), 0);
        assert_eq!(unchanged_prefix(&old, &old), 2);
    }

    #[test]
    fn changed_row_rebuilds_following_rows() {
        let old = [hit("$a"), hit_with("$b", "stale"), hit("$c")];
        let edited = [hit("$a"), hit_with("$b", "fresh"), hit("$c")];
        assert_eq!(unchanged_prefix(&old, &edited), 1);
        let removed = [hit("$a"), hit("$c")];
        assert_eq!(unchanged_prefix(&old, &removed), 1);
        let moved = [hit("$a"), hit("$c"), hit_with("$b", "stale")];
        assert_eq!(unchanged_prefix(&old, &moved), 1);
    }

    fn view(loaded: usize, shown: usize, more: bool) -> View {
        View {
            loaded,
            shown,
            more,
            started: true,
            phase: Phase::Idle,
        }
    }

    #[test]
    fn no_note_before_first_reply() {
        let before = View {
            started: false,
            ..view(0, 0, false)
        };
        assert_eq!(note(&before), None);
    }

    #[test]
    fn loading_note_hides_offer() {
        let busy = View {
            phase: Phase::Loading,
            ..view(3, 3, true)
        };
        assert_eq!(note(&busy), Some(Note::Loading));
        assert_eq!(more_offer(&busy, None), None);
    }

    #[test]
    fn empty_without_history_hides_offer() {
        assert_eq!(note(&view(0, 0, false)), Some(Note::NoMessages));
        assert_eq!(more_offer(&view(0, 0, false), None), None);
    }

    #[test]
    fn empty_with_history_offers_more() {
        assert_eq!(note(&view(0, 0, true)), None);
        assert!(more_offer(&view(0, 0, true), None).is_some());
    }

    #[test]
    fn filter_hiding_all_shows_note() {
        assert_eq!(note(&view(5, 0, true)), Some(Note::NoMatch));
        assert!(more_offer(&view(5, 0, true), None).is_some());
    }

    #[test]
    fn end_of_history_shows_note() {
        assert_eq!(note(&view(5, 5, false)), Some(Note::EndOfHistory));
        assert_eq!(more_offer(&view(5, 5, false), None), None);
        assert_eq!(note(&view(5, 5, true)), None);
    }

    #[test]
    fn failure_offers_retry() {
        let failed = View {
            phase: Phase::Failed,
            ..view(5, 5, true)
        };
        assert_eq!(note(&failed), Some(Note::Failed));
        let error = SearchError {
            no_answer: true,
            code: None,
        };
        let (title, subtitle) = more_offer(&failed, Some(&error)).expect("an offer");
        assert_eq!(title, "Try again");
        assert!(subtitle.contains("didn't answer"), "{subtitle}");
    }

    #[test]
    fn each_failure_has_text() {
        let refused = SearchError {
            no_answer: false,
            code: Some("M_LIMIT_EXCEEDED".to_owned()),
        };
        assert!(failure_words(&refused).contains("M_LIMIT_EXCEEDED"));
        let unknown = SearchError {
            no_answer: false,
            code: None,
        };
        assert!(!failure_words(&unknown).is_empty());
    }

    #[test]
    fn title_and_note_name_person() {
        assert_eq!(title("Ana"), "Messages from Ana");
        assert!(note_words(&Note::NoMessages, "Ana", None).contains("Ana"));
    }

    #[test]
    fn closed_dialog_frees_loader() {
        skip_without_gtk!();
        let context = glib::MainContext::new();
        let (_server, room) = context.block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!room:localhost"),
            )
            .await;
            (server, room)
        }));
        let host = adw::Window::new();
        host.present();
        let user = OwnedUserId::try_from("@who:localhost").expect("a user ID");
        let (dialog, loader) = build(room, user, "Who", Rc::new(|_: &SearchHit| {}));
        dialog.present(Some(&host));
        loader.hits.replace(vec![hit("$a")]);
        loader.next.replace(Some("older".to_owned()));
        loader.started.set(true);
        loader.show();
        assert_eq!(loader.notes.borrow().len(), 1, "older messages row");
        let weak = Rc::downgrade(&loader);
        drop(loader);
        crate::test_support::pump();
        assert!(weak.upgrade().is_some());
        dialog.force_close();
        drop(dialog);
        crate::test_support::pump_until(|| weak.upgrade().is_none());
        assert!(weak.upgrade().is_none());
        host.destroy();
    }
}
