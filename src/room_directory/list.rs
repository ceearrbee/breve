//! The list in Join a Room. A directory page adds its rows without copying a room.
//! An answer to an older request shows nothing.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName};

use super::{Known, RoomDirectoryDialog};
use crate::domain::directory::filter::{self, Filters};
use crate::domain::directory::sort::{self, Sort};
use crate::domain::directory::{Context, Kind, PublicRoom};
use crate::models::directory_room::{self, DirectoryRoom, Item};
use crate::support::list_state::Phase;

#[derive(Debug, Clone)]
pub(crate) struct TypedRoom {
    pub room: PublicRoom,
    pub target: OwnedRoomOrAliasId,
    pub via: Vec<OwnedServerName>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ListState {
    pub term: String,
    pub kind: Kind,
    pub filters: Filters,
    pub sort: Sort,
    /// `None` is the directory of the user's homeserver.
    pub server: Option<OwnedServerName>,
    /// A bridged network of the user's homeserver, by `instance_id`, where `None` is Matrix.
    pub network: Option<String>,
    /// The servers the menu offers, the first of which is the user's homeserver.
    pub servers: Vec<String>,
    /// The servers the menu offers without the recent list.
    pub fixed_servers: Vec<String>,
    /// In the homeserver's order.
    pub rows: Vec<PublicRoom>,
    pub next_batch: Option<String>,
    pub total: Option<u64>,
    pub phase: Phase,
    pub loading_more: bool,
    pub typed_room: Option<TypedRoom>,
    /// A line that replaces the count, for example for a link to a user.
    pub note: Option<String>,
    /// Sections shown while the field is empty.
    pub spaces: Vec<PublicRoom>,
    pub looked: Vec<PublicRoom>,
    /// Servers that a join of a room from a section goes through, by room ID.
    pub routes: std::collections::HashMap<String, Vec<OwnedServerName>>,
}

impl ListState {
    pub(crate) fn server_name(&self) -> String {
        self.server
            .as_ref()
            .map(ToString::to_string)
            .or_else(|| self.servers.first().cloned())
            .unwrap_or_default()
    }
}

/// Each row comes with what Breve knows of it, plus how many came from the directory, for the count
/// line.
pub(crate) fn compose(state: &ListState, known: &Known) -> (Vec<(Item, Context)>, usize) {
    if let Some(typed) = &state.typed_room {
        let context = known.context(&typed.room);
        let row = Item::Room {
            room: typed.room.clone(),
            from_typed_room: true,
        };
        return (vec![(row, context)], 0);
    }
    if state.note.is_some() {
        return (Vec::new(), 0);
    }
    let mut out = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut section =
        |heading: Option<String>, rooms: &[PublicRoom], out: &mut Vec<(Item, Context)>| {
            let rows: Vec<(PublicRoom, Context)> = rooms
                .iter()
                .filter(|room| seen.insert(room.room_id.to_string()))
                .map(|room| (room.clone(), known.context(room)))
                .collect();
            let mut kept = filter::apply(state.kind, state.filters, &rows);
            sort::order(state.sort, &rows, &mut kept);
            if kept.is_empty() {
                return;
            }
            if let Some(heading) = heading {
                out.push((Item::Heading(heading), Context::default()));
            }
            out.extend(kept.into_iter().map(|at| {
                let (room, context) = rows[at].clone();
                (
                    Item::Room {
                        room,
                        from_typed_room: false,
                    },
                    context,
                )
            }));
        };
    if state.term.trim().is_empty() {
        section(
            Some(gettextrs::gettext("From Your Spaces")),
            &state.spaces,
            &mut out,
        );
        section(
            Some(gettextrs::gettext("Recently Viewed")),
            &state.looked,
            &mut out,
        );
        let heading = gettextrs::gettext("Most Members on {server}")
            .replace("{server}", &state.server_name());
        section(Some(heading), &state.rows, &mut out);
    } else {
        section(None, &state.rows, &mut out);
    }
    (out, directory_count(state, known))
}

// A room from another section counts too.
fn directory_count(state: &ListState, known: &Known) -> usize {
    let rows: Vec<(PublicRoom, Context)> = state
        .rows
        .iter()
        .map(|room| (room.clone(), known.context(room)))
        .collect();
    filter::apply(state.kind, state.filters, &rows).len()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Enter {
    /// Runs the main button of the row that shows the typed alias or ID.
    Act,
    /// Look up the typed alias or ID, then run its main button.
    LookUp,
    Search,
    FocusFirst,
}

/// The field waits after each key, so the list can show an older text.
pub(crate) fn enter(text: &str, state: &ListState) -> Enter {
    use crate::domain::directory::query_kind::{read, QueryKind};
    match read(text) {
        QueryKind::Room { target, .. } => {
            if state
                .typed_room
                .as_ref()
                .is_some_and(|row| row.target == target)
            {
                Enter::Act
            } else {
                Enter::LookUp
            }
        }
        QueryKind::NotARoom => Enter::FocusFirst,
        QueryKind::Search => {
            if state.typed_room.is_some() || state.note.is_some() || text.trim() != state.term {
                Enter::Search
            } else {
                Enter::FocusFirst
            }
        }
    }
}

pub(crate) fn count_line(state: &ListState, shown: usize) -> String {
    if let Some(note) = &state.note {
        return note.clone();
    }
    if state.typed_room.is_some() {
        return gettextrs::gettext("Exact address match");
    }
    let count = match state.total {
        Some(total) if total >= shown as u64 => {
            let template = gettextrs::ngettext(
                "{n} of about {m} room",
                "{n} of about {m} rooms",
                u32::try_from(total).unwrap_or(u32::MAX),
            );
            crate::support::i18n::fill(
                &template,
                &[("{n}", &shown.to_string()), ("{m}", &total.to_string())],
            )
        }
        _ => crate::support::i18n::ngettext("{n} room", "{n} rooms", shown),
    };
    if filter::is_local(state.filters, state.sort) {
        format!(
            "{count}. {}",
            gettextrs::gettext("Filters and sorting apply only to rooms that Breve has received.")
        )
    } else {
        count
    }
}

impl RoomDirectoryDialog {
    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(super) fn setup_list(&self) {
        let imp = self.imp();
        let store = gtk::gio::ListStore::new::<DirectoryRoom>();
        let selection = gtk::SingleSelection::builder()
            .model(&store)
            .autoselect(false)
            .can_unselect(true)
            .build();
        imp.list.set_model(Some(&selection));
        imp.list
            .set_factory(Some(&super::controls::row_factory(self)));
        selection.connect_selected_item_notify(weak!(self as dialog, move |selection| {
            let room = selection.selected_item().and_downcast::<DirectoryRoom>();
            dialog.room_selected(room.as_ref());
        }));
        imp.list
            .connect_activate(weak!(self as dialog, move |_, at| dialog.row_activated(at)));
        imp.scroller
            .connect_edge_reached(weak!(self as dialog, move |_, edge| {
                if edge == gtk::PositionType::Bottom {
                    dialog.load_more();
                }
            }));
        imp.split
            .connect_collapsed_notify(weak!(self as dialog, move |split| dialog
                .imp()
                .list
                .set_single_click_activate(split.is_collapsed())));
        imp.retry_button
            .connect_clicked(weak!(self as dialog, move |_| dialog.new_search()));
        imp.store.set(store).expect("the store is made once");
        imp.selection
            .set(selection)
            .expect("the selection is made once");
    }

    /// Runs the field as a room alias or ID, a link to a user, or a search.
    pub(crate) fn run_field(&self) {
        use crate::domain::directory::query_kind::{read, QueryKind};
        let text = self.imp().field.text().to_string();
        match read(&text) {
            QueryKind::Room { target, via } => self.lookup_room_or_alias(target, via),
            QueryKind::NotARoom => {
                self.imp().pending_enter.replace(None);
                self.next_generation();
                let mut state = self.imp().state.borrow_mut();
                state.typed_room = None;
                state.note = Some(gettextrs::gettext(
                    "That's a user ID, not a room. Use New Direct Message instead.",
                ));
                state.phase = Phase::Loaded;
                drop(state);
                self.refill();
            }
            QueryKind::Search => {
                self.imp().pending_enter.replace(None);
                {
                    let mut state = self.imp().state.borrow_mut();
                    state.typed_room = None;
                    state.note = None;
                    text.trim().clone_into(&mut state.term);
                }
                self.new_search();
            }
        }
    }

    pub(crate) fn new_search(&self) {
        {
            let mut state = self.imp().state.borrow_mut();
            state.rows.clear();
            state.next_batch = None;
            state.total = None;
            state.phase = Phase::Loading;
            state.loading_more = false;
        }
        self.refill();
        self.fetch_page(false);
        if self.imp().state.borrow().term.is_empty() {
            self.load_sections();
        }
    }

    /// Loads the next page if there is one and no page is loading.
    pub(crate) fn load_more(&self) {
        let state = self.imp().state.borrow();
        if state.next_batch.is_none()
            || state.loading_more
            || state.typed_room.is_some()
            || state.phase != Phase::Loaded
        {
            return;
        }
        drop(state);
        self.imp().state.borrow_mut().loading_more = true;
        self.fetch_page(true);
    }

    // `more` continues from the token.
    fn fetch_page(&self, more: bool) {
        let Some(client) = self.client() else {
            return;
        };
        let query = {
            let state = self.imp().state.borrow();
            crate::matrix::DirectoryQuery {
                term: state.term.clone(),
                kind: state.kind,
                since: more.then(|| state.next_batch.clone()).flatten(),
                server: state.server.clone(),
                // A network belongs to the user's own homeserver only.
                network: state
                    .server
                    .is_none()
                    .then(|| state.network.clone())
                    .flatten(),
            }
        };
        let generation = self.next_generation();
        crate::support::widgets::on_tokio_try(
            self,
            async move { crate::matrix::search_public_rooms(&client, &query).await },
            move |dialog, result| {
                if !dialog.is_current(generation) {
                    return;
                }
                dialog.page_arrived(result);
            },
        );
    }

    fn page_arrived(
        &self,
        result: Result<crate::matrix::PublicRoomsPage, crate::matrix::DirectoryError>,
    ) {
        let mut state = self.imp().state.borrow_mut();
        state.loading_more = false;
        match result {
            Ok(page) => {
                for room in page.rooms {
                    if !state.rows.iter().any(|seen| seen.room_id == room.room_id) {
                        state.rows.push(room);
                    }
                }
                state.next_batch = page.next_batch;
                state.total = page.total_estimate.or(state.total);
                state.phase = Phase::Loaded;
            }
            Err(error) if !state.rows.is_empty() => {
                tracing::warn!(%error, "next page of public rooms failed");
                drop(state);
                let toast = adw::Toast::builder()
                    .title(gettextrs::gettext("Breve couldn't load more rooms."))
                    .button_label(gettextrs::gettext("Try Again"))
                    .use_markup(false)
                    .build();
                toast.connect_button_clicked(weak!(self as dialog, move |_| dialog.load_more()));
                self.imp().toasts.add_toast(toast);
                return;
            }
            Err(error) => {
                tracing::warn!(%error, "public room search failed");
                state.phase = Phase::Failed;
                let text = match &state.server {
                    Some(server) => gettextrs::gettext(
                        "Couldn't get rooms from {server}. Its directory may be private.",
                    )
                    .replace("{server}", server.as_str()),
                    None => gettextrs::gettext("Check your connection and try again."),
                };
                drop(state);
                self.imp().failed_page.set_description(Some(&text));
                self.refill();
                return;
            }
        }
        drop(state);
        self.refill();
        let shown = self.imp().count_label.label();
        self.announce(&shown);
    }

    // Shows the room the field names as the one row.
    fn lookup_room_or_alias(&self, target: OwnedRoomOrAliasId, via: Vec<OwnedServerName>) {
        let Some(client) = self.client() else {
            return;
        };
        let generation = self.next_generation();
        {
            let mut state = self.imp().state.borrow_mut();
            state.note = None;
            state.typed_room = None;
            state.phase = Phase::Loading;
        }
        self.refill();
        let (asked, routes) = (target.clone(), via.clone());
        crate::support::widgets::on_tokio(
            self,
            async move { super::sections::room_at(&client, &asked, routes).await },
            move |dialog, room| {
                if !dialog.is_current(generation) {
                    return;
                }
                let mut state = dialog.imp().state.borrow_mut();
                state.phase = Phase::Loaded;
                match room {
                    Ok(Some(room)) => {
                        state.typed_room = Some(TypedRoom { room, target, via });
                    }
                    Ok(None) => state.note = Some(gettextrs::gettext("No room has that address.")),
                    // A stopped lookup says nothing about whether the room exists.
                    Err(_) => state.phase = Phase::Failed,
                }
                drop(state);
                dialog.refill();
                // Enter acts only if the field still holds the text it was pressed on.
                let wanted = dialog.imp().pending_enter.take();
                let act = wanted.as_deref() == Some(dialog.imp().field.text().as_str());
                if dialog.imp().state.borrow().typed_room.is_some() {
                    dialog.selection().set_selected(0);
                    if act {
                        dialog.run_primary();
                    }
                }
            },
        );
    }

    /// With the space's routes. The field takes the ID quietly and asks for nothing more.
    pub(crate) fn open_space_room(&self, room: PublicRoom, via: Vec<OwnedServerName>) {
        let id = room.room_id.to_string();
        self.imp().quiet_text.replace(Some(id.clone()));
        self.imp().field.set_text(&id);
        self.next_generation();
        {
            let mut state = self.imp().state.borrow_mut();
            state.note = None;
            state.phase = Phase::Loaded;
            state.typed_room = Some(TypedRoom {
                target: room.room_id.clone().into(),
                room,
                via,
            });
        }
        self.refill();
        self.selection().set_selected(0);
    }

    /// Puts the rows of [`compose`] in the store, keeps the selected room, and shows the page and
    /// the count line.
    pub(crate) fn refill(&self) {
        let imp = self.imp();
        let (items, shown) = compose(&imp.state.borrow(), &imp.known.borrow());
        let selected_id = self
            .selection()
            .selected_item()
            .and_downcast::<DirectoryRoom>()
            .and_then(|row| row.room().map(|room| room.room_id.to_string()));
        let objects = directory_room::reuse(self.store(), items);
        let at = selected_id.and_then(|id| {
            objects
                .iter()
                .position(|row| row.room().is_some_and(|room| room.room_id.as_str() == id))
        });
        self.store().splice(0, self.store().n_items(), &objects);
        match at.and_then(|at| u32::try_from(at).ok()) {
            Some(at) => self.selection().set_selected(at),
            None => self.selection().set_selected(gtk::INVALID_LIST_POSITION),
        }
        let state = imp.state.borrow();
        imp.count_label.set_label(&count_line(&state, shown));
        let searching = !state.term.is_empty() || state.filters.any() || state.kind != Kind::All;
        let phase = if state.note.is_some() {
            Phase::Loaded
        } else {
            state.phase
        };
        drop(state);
        crate::support::list_state::show(
            &imp.stack,
            phase,
            u32::try_from(objects.len()).unwrap_or(u32::MAX),
            searching,
        );
        self.update_dots();
    }

    fn row_activated(&self, at: u32) {
        let Some(row) = self.store().item(at).and_downcast::<DirectoryRoom>() else {
            return;
        };
        if row.room().is_none() {
            return;
        }
        if self.selection().selected() != at {
            self.selection().set_selected(at);
        }
        // At the narrow width a row opens its details page and the join is a button there.
        if self.imp().split.is_collapsed() {
            self.imp().split.set_show_content(true);
        } else {
            self.run_primary();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{compose, count_line, enter, Enter, ListState, TypedRoom};
    use crate::domain::directory::filter::Filters;
    use crate::domain::directory::sort::Sort;
    use crate::domain::directory::{Kind, PublicRoom};
    use crate::models::directory_room::Item;
    use crate::room_directory::Known;

    fn room(id: &str, name: &str) -> PublicRoom {
        let mut room = PublicRoom::bare(id.try_into().expect("an ID"));
        room.display_name = name.to_owned();
        room
    }

    fn names(items: &[(Item, crate::domain::directory::Context)]) -> Vec<String> {
        items
            .iter()
            .map(|(item, _)| match item {
                Item::Heading(text) => format!("# {text}"),
                Item::Room { room, .. } => room.display_name.clone(),
            })
            .collect()
    }

    fn state() -> ListState {
        ListState {
            servers: vec!["hs.org".to_owned()],
            rows: vec![
                room("!a:example.org", "Alpha"),
                room("!b:example.org", "Beta"),
            ],
            spaces: vec![
                room("!s:example.org", "Space room"),
                room("!a:example.org", "Alpha"),
            ],
            looked: vec![room("!l:example.org", "Looked")],
            ..ListState::default()
        }
    }

    #[test]
    fn empty_field_has_three_sections() {
        let (items, directory) = compose(&state(), &Known::default());
        assert_eq!(directory, 2, "other section still counts");
        assert_eq!(
            names(&items),
            [
                "# From Your Spaces",
                "Space room",
                "Alpha",
                "# Recently Viewed",
                "Looked",
                "# Most Members on hs.org",
                "Beta"
            ]
        );
    }

    #[test]
    fn empty_section_has_no_heading() {
        let mut state = state();
        state.spaces.clear();
        state.looked.clear();
        assert_eq!(
            names(&compose(&state, &Known::default()).0)[0],
            "# Most Members on hs.org"
        );
    }

    #[test]
    fn search_rows_filtered_and_sorted() {
        let mut state = state();
        state.term = "a".to_owned();
        state.sort = Sort::Name;
        state.rows = vec![
            room("!b:example.org", "beta"),
            room("!a:example.org", "Alpha"),
        ];
        assert_eq!(
            names(&compose(&state, &Known::default()).0),
            ["Alpha", "beta"]
        );
        state.kind = Kind::Spaces;
        assert!(compose(&state, &Known::default()).0.is_empty());
    }

    #[test]
    fn url_shows_row_or_note() {
        let mut state = state();
        state.typed_room = Some(TypedRoom {
            room: room("!x:example.org", "There"),
            target: "#x:example.org".try_into().expect("an alias"),
            via: Vec::new(),
        });
        let (items, _) = compose(&state, &Known::default());
        assert_eq!(names(&items), ["There"]);
        assert!(matches!(
            items[0].0,
            Item::Room {
                from_typed_room: true,
                ..
            }
        ));
        state.typed_room = None;
        state.note = Some("A person".to_owned());
        assert!(compose(&state, &Known::default()).0.is_empty());
        assert_eq!(count_line(&state, 0), "A person");
    }

    #[test]
    fn count_line_states_estimate_filters() {
        let mut state = ListState {
            total: Some(1200),
            ..ListState::default()
        };
        assert_eq!(count_line(&state, 50), "50 of about 1200 rooms");
        state.total = None;
        assert_eq!(count_line(&state, 1), "1 room");
        state.total = Some(3);
        assert_eq!(
            count_line(&state, 10),
            "10 rooms",
            "low estimate not stated"
        );
        state.filters = Filters {
            readable: true,
            ..Filters::default()
        };
        assert!(count_line(&state, 2)
            .ends_with("Filters and sorting apply only to rooms that Breve has received."));
    }

    #[test]
    fn enter_acts_only_shown_url() {
        let mut state = ListState {
            term: "rust".to_owned(),
            ..ListState::default()
        };
        assert_eq!(enter("rust", &state), Enter::FocusFirst);
        assert_eq!(enter("rust lang", &state), Enter::Search, "wait not over");
        assert_eq!(enter("#b:example.org", &state), Enter::LookUp);
        state.typed_room = Some(TypedRoom {
            room: room("!a:example.org", "A"),
            target: "#a:example.org".try_into().expect("an alias"),
            via: Vec::new(),
        });
        assert_eq!(enter("#a:example.org", &state), Enter::Act);
        assert_eq!(
            enter("#b:example.org", &state),
            Enter::LookUp,
            "new address looked up"
        );
        assert_eq!(enter("rust", &state), Enter::Search);
        assert_eq!(enter("@alice:example.org", &state), Enter::FocusFirst);
    }
}
