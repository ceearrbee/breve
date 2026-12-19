//! Message search dialog and its load-more rows. The homeserver searches readable messages a page
//! at a time, and the device also searches the encrypted ones it holds.

use crate::support::generation::Generation;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Client;

use crate::matrix::{SearchError, SearchHit, SearchOrder};

use super::search_rows;

use super::{clear_action_rows, form_window, set_page};

const SEARCH_DEBOUNCE_MS: u64 = 400;

/// Searches every room and calls `on_hit` when the user selects a hit or a command in its menu.
pub(crate) fn present_search(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    on_hit: search_rows::OnHit,
) {
    let (window, _) = build(client, on_hit, "");
    window.present(Some(parent));
}

/// [`present_search`] across all rooms, with `query` already searching.
pub(crate) fn present_search_for(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    query: &str,
    on_hit: search_rows::OnHit,
) {
    let (window, _) = build(client, on_hit, query);
    window.present(Some(parent));
}

// Widget handlers hold the search weakly. The search holds the widgets.
fn build(client: Client, on_hit: search_rows::OnHit, query: &str) -> (adw::Dialog, Rc<Search>) {
    let window = form_window(&gettextrs::gettext("Search All Rooms"));
    let page = adw::PreferencesPage::new();
    let entry = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search all rooms"))
        .build();
    let search_row = adw::PreferencesGroup::new();
    search_row.add(&entry);
    let (controls, order, senders) = controls();
    let results = adw::PreferencesGroup::new();
    page.add(&search_row);
    page.add(&controls);
    page.add(&results);
    set_page(&window, &page);

    let search = Rc::new(Search {
        client,
        window: window.downgrade(),
        page,
        controls,
        senders,
        days: RefCell::default(),
        rows: RefCell::default(),
        results,
        on_hit,
        term: RefCell::default(),
        round: Generation::default(),
        work: RefCell::default(),
        hits: RefCell::default(),
        next_batch: RefCell::default(),
        server_error: RefCell::default(),
        order: Cell::new(SearchOrder::Newest),
        sender_ids: RefCell::default(),
        server_seen: Cell::new(0),
    });
    order.connect_active_name_notify(weak!(search, move |toggles| search
        .reorder(order_of(toggles.active_name().as_deref()))));
    search
        .senders
        .connect_selected_notify(weak!(search, move |_| search.show()));
    let run = crate::support::debounce::coalesce(
        SEARCH_DEBOUNCE_MS,
        glib::clone!(
            #[weak]
            search,
            #[weak]
            entry,
            move || search.start(entry.text().to_string())
        ),
    );
    entry.connect_search_changed(weak!(search, move |entry| {
        if entry.text().chars().count() < 2 {
            search.round.bump();
            if let Some(work) = search.work.take() {
                work.abort();
            }
            search.clear_days();
            clear_action_rows(&search.results);
            search.controls.set_visible(false);
            return;
        }
        run();
    }));
    crate::support::hold::hold_until_closed(&window, Rc::clone(&search));
    // Set the text after connecting the handler, which starts the query's search.
    entry.set_text(query);
    (window, search)
}

struct Search {
    client: Client,
    window: glib::WeakRef<adw::Dialog>,
    page: adw::PreferencesPage,
    controls: adw::PreferencesGroup,
    senders: gtk::DropDown,
    days: RefCell<Vec<(adw::PreferencesGroup, Vec<adw::ActionRow>)>>,
    // Reused across pages and filters. Only new hits and hits with changed text get new rows.
    rows: RefCell<std::collections::HashMap<(String, String), (SearchHit, adw::ActionRow)>>,
    results: adw::PreferencesGroup,
    on_hit: search_rows::OnHit,
    term: RefCell<String>,
    // Only the newest round writes to the list. Search is the slowest endpoint and rounds overlap.
    round: Generation,
    // Task of the newest round. A new round aborts it. A device search reads the cache of every
    // encrypted room.
    work: RefCell<Option<tokio::task::AbortHandle>>,
    hits: RefCell<Vec<SearchHit>>,
    next_batch: RefCell<Option<String>>,
    server_error: RefCell<Option<SearchError>>,
    order: Cell<SearchOrder>,
    sender_ids: RefCell<Vec<String>>,
    // Homeserver hits so far. Best matches of a later page sort after those of earlier pages.
    server_seen: Cell<u32>,
}

impl Drop for Search {
    fn drop(&mut self) {
        if let Some(work) = self.work.take() {
            work.abort();
        }
    }
}

type SearchBatch = (
    Result<crate::matrix::SearchPage, SearchError>,
    Vec<SearchHit>,
);

impl Search {
    fn start(self: &Rc<Self>, term: String) {
        if term.chars().count() < 2 {
            return;
        }
        self.term.replace(term.clone());
        self.hits.borrow_mut().clear();
        self.next_batch.replace(None);
        // A failure for the previous term says nothing about the new one.
        self.server_error.replace(None);
        self.server_seen.set(0);
        self.clear_days();
        self.rows.borrow_mut().clear();
        if let Some(text) = search_state_text(&SearchOutcome::Working) {
            fill_search_state(&self.results, &text);
        }
        let (client, order) = (self.client.clone(), self.order.get());
        self.ask(async move {
            // The two futures together are large, so they are boxed.
            both(
                Box::pin(crate::matrix::search_messages(
                    &client,
                    &term,
                    &[],
                    None,
                    order,
                )),
                Box::pin(crate::matrix::search_device(&client, &term, None)),
            )
            .await
        });
    }

    fn more(self: &Rc<Self>) {
        let Some(from) = self.next_batch.borrow().clone() else {
            return;
        };
        let (client, term, order) = (
            self.client.clone(),
            self.term.borrow().clone(),
            self.order.get(),
        );
        self.ask(async move {
            let server =
                crate::matrix::search_messages(&client, &term, &[], Some(from), order).await;
            (server, Vec::new())
        });
    }

    fn ask(self: &Rc<Self>, work: impl std::future::Future<Output = SearchBatch> + Send + 'static) {
        let mine = self.round.bump();
        let (tx, rx) = tokio::sync::oneshot::channel();
        let handle = crate::support::runtime::spawn_abortable(async move {
            let _ = tx.send(work.await);
        });
        if let Some(older) = self.work.replace(Some(handle)) {
            older.abort();
        }
        // Hold the search weakly, so closing the dialog frees it and stops the task.
        let search = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = rx.await;
            let Some(search) = search.upgrade() else {
                return;
            };
            if !search.round.is_current(mine) {
                return;
            }
            // No answer from the current round means the work panicked. End the search with an
            // error instead of Working.
            let (server, device) = answer.unwrap_or_else(|_| stopped_batch());
            let mut found = std::mem::take(&mut *search.hits.borrow_mut());
            let order = search.order.get();
            match server {
                Ok(mut page) => {
                    let seen = search.server_seen.get();
                    for hit in &mut page.hits {
                        hit.match_order = hit.match_order.saturating_add(seen);
                    }
                    let count = u32::try_from(page.hits.len()).unwrap_or(u32::MAX);
                    search.server_seen.set(seen.saturating_add(count));
                    found = crate::matrix::merge_hits(found, page.hits, order);
                    search.next_batch.replace(page.next_batch);
                }
                Err(error) => {
                    search.server_error.replace(Some(error));
                    search.next_batch.replace(None);
                }
            }
            search
                .hits
                .replace(crate::matrix::merge_hits(found, device, order));
            search.show();
        });
    }

    // Applies a new order: switching to or from Best Match asks the homeserver to rank again,
    // and switching between Newest and Oldest reverses the list.
    fn reorder(self: &Rc<Self>, order: SearchOrder) {
        let before = self.order.replace(order);
        if before == order {
            return;
        }
        if before.ranked() != order.ranked() {
            let term = self.term.borrow().clone();
            self.start(term);
            return;
        }
        order.sort(&mut self.hits.borrow_mut(), |hit| {
            (hit.match_order, hit.timestamp_ms)
        });
        self.clear_days();
        self.rows.borrow_mut().clear();
        self.show();
    }

    fn clear_days(&self) {
        for (group, rows) in self.days.take() {
            for row in &rows {
                group.remove(row);
            }
            self.page.remove(&group);
        }
    }

    fn shown_hits(&self) -> Vec<SearchHit> {
        let hits = self.hits.borrow();
        let ids = search_rows::distinct_senders(&hits);
        if *self.sender_ids.borrow() != ids {
            let selected = self.selected_sender();
            let names = ids.iter().map(|id| {
                hits.iter()
                    .find(|hit| hit.sender == *id)
                    .map_or_else(|| id.clone(), search_rows::sender_name)
            });
            self.sender_ids.replace(ids.clone());
            crate::support::widgets::fill_senders(&self.senders, &ids, names, selected);
        }
        search_rows::of_sender(&hits, self.selected_sender().as_deref())
    }

    fn selected_sender(&self) -> Option<String> {
        crate::support::widgets::chosen_sender(&self.senders, &self.sender_ids.borrow())
    }

    fn show(self: &Rc<Self>) {
        let all = self.hits.borrow().clone();
        self.controls.set_visible(!all.is_empty());
        let live: std::collections::HashSet<(String, String)> =
            all.iter().map(SearchHit::key).collect();
        self.rows.borrow_mut().retain(|key, _| live.contains(key));
        let hits = self.shown_hits();
        let error = self.server_error.borrow().clone();
        self.clear_days();
        if hits.is_empty() {
            let outcome = error.map_or(SearchOutcome::Done(Vec::new()), SearchOutcome::Failed);
            if let Some(text) = search_state_text(&outcome) {
                fill_search_state(&self.results, &text);
            }
            self.add_more_rows();
            return;
        }
        let Some(window) = self.window.upgrade() else {
            return;
        };
        clear_action_rows(&self.results);
        self.fill_days(&window, &hits);
        // Only the device answered, so the list is incomplete. Say so under the list.
        if let Some(text) = error.and_then(|error| search_state_text(&SearchOutcome::Failed(error)))
        {
            let row = crate::support::widgets::note_row(&text);
            self.results.add(&row);
        }
        self.add_more_rows();
    }

    fn fill_days(self: &Rc<Self>, window: &adw::Dialog, hits: &[SearchHit]) {
        let order = self.order.get();
        let mut days = Vec::new();
        for (heading, members) in search_rows::groups(hits, order) {
            let group = adw::PreferencesGroup::new();
            if let Some(heading) = heading {
                group.set_title(&glib::markup_escape_text(&heading));
            }
            let mut held = Vec::with_capacity(members.len());
            for hit in &members {
                let row = self.row_for(window, hit, order);
                group.add(&row);
                held.push(row);
            }
            days.push((group, held));
        }
        self.page.remove(&self.results);
        for (group, _) in &days {
            self.page.add(group);
        }
        self.page.add(&self.results);
        self.days.replace(days);
        if order == SearchOrder::Oldest && self.next_batch.borrow().is_some() {
            let row = crate::support::widgets::note_row(&gettextrs::gettext(
                "Results are oldest first among those loaded so far.",
            ));
            self.results.add(&row);
        }
    }

    // Reuses the earlier row if `hit` is unchanged, else builds a new one. Two senders of one
    // event ID each get a row.
    fn row_for(&self, window: &adw::Dialog, hit: &SearchHit, order: SearchOrder) -> adw::ActionRow {
        let mut rows = self.rows.borrow_mut();
        let key = hit.key();
        if let Some((built, row)) = rows.get(&key) {
            if search_rows::same_row(built, hit) {
                return row.clone();
            }
        }
        let row = search_rows::row(window, hit, order, &self.on_hit);
        rows.insert(key, (hit.clone(), row.clone()));
        row
    }

    fn add_more_rows(self: &Rc<Self>) {
        if self.next_batch.borrow().is_some() {
            let search = Rc::downgrade(self);
            self.results.add(&more_row(
                &gettextrs::gettext("Show more results"),
                &gettextrs::gettext("The homeserver has more results"),
                move || {
                    if let Some(search) = search.upgrade() {
                        search.more();
                    }
                },
            ));
        }
    }
}

fn controls() -> (adw::PreferencesGroup, adw::ToggleGroup, gtk::DropDown) {
    let order = adw::ToggleGroup::builder().homogeneous(true).build();
    for (name, label) in [
        ("newest", gettextrs::gettext("Newest")),
        ("oldest", gettextrs::gettext("Oldest")),
        ("best", gettextrs::gettext("Best Match")),
    ] {
        order.add(adw::Toggle::builder().name(name).label(label).build());
    }
    order.set_active_name(Some("newest"));
    // `adw::ToggleGroup` is a widget, but its binding doesn't implement Accessible.
    order
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Sort order",
        ))]);
    let senders = gtk::DropDown::from_strings(&[&gettextrs::gettext("Anyone")]);
    senders.set_tooltip_text(Some(&gettextrs::gettext("Show messages from one person")));
    senders.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Sender",
    ))]);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    order.set_hexpand(true);
    bar.append(&order);
    bar.append(&senders);
    let group = adw::PreferencesGroup::new();
    group.add(&bar);
    group.set_visible(false);
    (group, order, senders)
}

fn order_of(name: Option<&str>) -> SearchOrder {
    match name {
        Some("oldest") => SearchOrder::Oldest,
        Some("best") => SearchOrder::BestMatch,
        _ => SearchOrder::Newest,
    }
}

pub(super) fn more_row(title: &str, subtitle: &str, go: impl Fn() + 'static) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(title))
        .subtitle(glib::markup_escape_text(subtitle))
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-bottom-symbolic"));
    row.connect_activated(move |_| go());
    row
}

// Text for the results group with no hits. A timeout and no matches read differently.
fn search_state_text(outcome: &SearchOutcome) -> Option<String> {
    match outcome {
        SearchOutcome::Working => Some(gettextrs::gettext("Searching…")),
        SearchOutcome::Done(hits) if hits.is_empty() => {
            Some(gettextrs::gettext("No messages found."))
        }
        SearchOutcome::Done(_) => None,
        SearchOutcome::Failed(error) if error.no_answer => Some(gettextrs::gettext(
            "The homeserver didn't answer the search. Try again.",
        )),
        SearchOutcome::Failed(error) => match error.code.as_deref() {
            Some("M_UNRECOGNIZED" | "M_NOT_FOUND") => Some(gettextrs::gettext(
                "This homeserver doesn't support message search.",
            )),
            Some(code) => Some(
                gettextrs::gettext("The homeserver refused the search ({code}).")
                    .replace("{code}", code),
            ),
            None => Some(gettextrs::gettext("The search failed.")),
        },
    }
}

enum SearchOutcome {
    Working,
    Done(Vec<SearchHit>),
    Failed(SearchError),
}

fn fill_search_state(results: &adw::PreferencesGroup, text: &str) {
    clear_action_rows(results);
    results.add(&crate::support::widgets::note_row(text));
}

async fn both<S, D>(
    server: impl std::future::Future<Output = S>,
    device: impl std::future::Future<Output = D>,
) -> (S, D) {
    futures_util::future::join(server, device).await
}

fn stopped_batch() -> SearchBatch {
    (Err(crate::support::runtime::Panicked.into()), Vec::new())
}

#[cfg(test)]
mod tests;
