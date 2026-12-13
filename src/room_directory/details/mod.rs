//! Details pane of Join a Room. Each section has a slot that an answer rebuilds. A new selection
//! starts over with history covered and contact closed. Sections build from domain values only.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName};

use super::RoomDirectoryDialog;
use crate::domain::directory::contact::{PowerUser, SupportContact};
use crate::domain::directory::join_action::{self, JoinFacts, JoinPlan};
use crate::domain::directory::{Context, PublicRoom};
use crate::domain::invite_risk::ListHit;
use crate::matrix::room_preview::{Peek, Preview, PreviewState};
use crate::matrix::{HierarchyPage, RoomSummary};
use crate::models::directory_room::DirectoryRoom;

mod about;
mod contact;
mod header;
mod joining;
mod lives;
mod messages;
mod space;

#[derive(Debug, Clone, Default)]
pub(crate) enum PeekState {
    #[default]
    Covered,
    Loading,
    Shown(Preview<Peek>),
}

#[derive(Debug, Clone)]
pub(crate) struct ContactUser {
    pub power_user: PowerUser,
    pub status: Option<String>,
    pub local_time: Option<String>,
}

/// Contact sends no request before it opens.
#[derive(Debug, Clone, Default)]
pub(crate) enum ContactState {
    #[default]
    Closed,
    /// Open, waiting for the room state, which names the users.
    Waiting,
    Loading,
    Open {
        contact_users: Vec<ContactUser>,
        support: Option<SupportContact>,
    },
}

#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts, not a state"
)]
pub(crate) struct Data {
    pub room: PublicRoom,
    pub context: Context,
    pub target: OwnedRoomOrAliasId,
    pub via: Vec<OwnedServerName>,
    /// The server whose directory listed the room. Empty for a typed alias or ID.
    pub listed_by: String,
    /// `None` while it loads, `Some(None)` if the homeserver gave none.
    #[expect(clippy::option_option, reason = "loading and no answer differ")]
    pub summary: Option<Option<RoomSummary>>,
    pub state: Option<Preview<PreviewState>>,
    pub peek: PeekState,
    /// `None` while it loads, and for a room that isn't a space.
    pub space: Option<Result<HierarchyPage, ()>>,
    pub space_all: bool,
    pub contact: ContactState,
    pub hits: Vec<ListHit>,
    /// Networks of the room's bridges, once the search has answered.
    pub bridges: Option<Vec<String>>,
    /// The user asked to join in this dialog.
    pub knocked: bool,
    pub about_open: bool,
    pub contact_shown: bool,
    pub failure: Option<String>,
    pub busy: bool,
}

impl Data {
    pub(crate) fn read_state(&self) -> Option<&PreviewState> {
        match &self.state {
            Some(Preview::Read(state)) => Some(state),
            _ => None,
        }
    }

    pub(crate) fn summary(&self) -> Option<&RoomSummary> {
        self.summary.as_ref().and_then(Option::as_ref)
    }

    pub(crate) fn join_facts(&self, joined_rooms: &std::collections::HashSet<String>) -> JoinFacts {
        let summary = self.summary();
        JoinFacts {
            join_rule: summary.map_or(self.room.join_rule, |s| s.join_rule),
            membership: summary.and_then(|s| s.membership),
            joined: self.context.joined,
            flagged: !self.hits.is_empty(),
            replacement: self
                .read_state()
                .and_then(|state| state.replacement.clone()),
            is_space: self.room.is_space,
            allowed_rooms: summary
                .map(|s| s.allowed_room_ids.clone())
                .unwrap_or_default(),
            joined_rooms: joined_rooms.clone(),
            knocked: self.knocked,
        }
    }
}

/// One box per [`Section`], in `Section::ALL` order.
#[derive(Debug, Clone)]
pub(crate) struct Slots([gtk::Box; 8]);

impl Slots {
    fn new() -> Self {
        Self(std::array::from_fn(|_| {
            gtk::Box::new(gtk::Orientation::Vertical, 6)
        }))
    }

    pub(crate) fn get(&self, section: Section) -> &gtk::Box {
        &self.0[section as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Section {
    Header,
    Banners,
    About,
    Joining,
    Messages,
    Space,
    Lives,
    Contact,
}

impl Section {
    pub(crate) const ALL: [Self; 8] = [
        Self::Header,
        Self::Banners,
        Self::About,
        Self::Joining,
        Self::Messages,
        Self::Space,
        Self::Lives,
        Self::Contact,
    ];

    pub(crate) fn after(what: Cause) -> &'static [Self] {
        match what {
            Cause::Summary => &[Self::Header, Self::Banners, Self::Joining, Self::Lives],
            Cause::State => &[
                Self::Header,
                Self::Banners,
                Self::About,
                Self::Joining,
                Self::Lives,
                Self::Contact,
            ],
            Cause::Messages => &[Self::Messages, Self::Lives],
            Cause::Space => &[Self::Space],
            Cause::Contact => &[Self::Contact],
            Cause::Join | Cause::Context => &[Self::Header, Self::Banners],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    Summary,
    State,
    Messages,
    Space,
    Contact,
    Join,
    Context,
}

#[derive(Debug, Clone)]
pub(crate) struct Selected {
    pub data: Data,
    pub slots: Slots,
}

pub(crate) use crate::support::widgets::empty_box as clear;

/// A heading above `content`, with a hairline above it.
pub(crate) fn section(slot: &gtk::Box, title: &str) -> gtk::Box {
    clear(slot);
    slot.add_css_class("directory-section");
    let heading = crate::support::widgets::heading_label(title, 2);
    heading.add_css_class("heading");
    heading.set_xalign(0.0);
    slot.append(&heading);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    slot.append(&content);
    content
}

pub(crate) fn fact_row(title: &str, value: &str) -> gtk::Box {
    let row = gtk::Box::builder().spacing(12).build();
    row.add_css_class("directory-fact");
    let title = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .valign(gtk::Align::Start)
        .width_chars(14)
        .max_width_chars(14)
        .wrap(true)
        .css_classes(["dimmed"])
        .build();
    let value = gtk::Label::builder()
        .label(value)
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .build();
    row.append(&title);
    row.append(&value);
    row
}

pub(crate) fn note(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dimmed"])
        .build()
}

// How long a selection must stay before the pane asks the homeserver. Keys that pass over rows
// send nothing.
const SETTLE_MS: u64 = 300;

impl RoomDirectoryDialog {
    pub(super) fn room_selected(&self, row: Option<&DirectoryRoom>) {
        let imp = self.imp();
        let Some((room, context)) = row.and_then(|row| Some((row.room()?, row.context()))) else {
            imp.selected.replace(None);
            imp.details_stack.set_visible_child_name("none");
            return;
        };
        let same = imp
            .selected
            .borrow()
            .as_ref()
            .is_some_and(|selected| selected.data.room.room_id == room.room_id);
        if same {
            self.refresh_selected_context();
            return;
        }
        let generation = imp.details_generation.bump();
        let address = row.is_some_and(DirectoryRoom::is_lookup_result);
        let data = self.new_data(room, context, address);
        let slots = Slots::new();
        clear(&imp.details_box);
        for slot in &slots.0 {
            imp.details_box.append(slot);
        }
        imp.details_page.set_title(&data.room.display_name);
        imp.details_stack.set_visible_child_name("room");
        imp.details_scroller.vadjustment().set_value(0.0);
        self.announce(&data.room.display_name);
        imp.selected.replace(Some(Selected { data, slots }));
        self.render_all();
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(SETTLE_MS),
            weak!(self as dialog, move || {
                if dialog.current_details() != generation {
                    return;
                }
                if let Some(data) = dialog.data() {
                    crate::settings::remember_directory_room(
                        &crate::domain::directory::looked_at::Looked {
                            room_id: data.room.room_id.to_string(),
                            alias: data.room.alias.as_ref().map(ToString::to_string),
                            via: data.via.iter().map(ToString::to_string).collect(),
                        },
                    );
                }
                dialog.start_loads(generation);
            }),
        );
    }

    // Builds the data with the join target and the ban list hits.
    fn new_data(&self, room: PublicRoom, context: Context, address: bool) -> Data {
        let state = self.imp().state.borrow();
        let (target, via, listed_by) = if let (Some(row), true) = (&state.typed_room, address) {
            (row.target.clone(), row.via.clone(), String::new())
        } else {
            // A search service lists the room but isn't in it, and gives no route.
            let browsed = state
                .server
                .as_deref()
                .filter(|server| crate::domain::directory_servers::routes_joins(server.as_str()));
            // A room from a section goes through the routes of its space or entry first. A cut of
            // the list keeps them.
            let mut via: Vec<matrix_sdk::ruma::OwnedServerName> = state
                .routes
                .get(room.room_id.as_str())
                .cloned()
                .unwrap_or_default();
            for server in crate::domain::directory_servers::join_via(&room.room_id, browsed) {
                if !via.contains(&server) {
                    via.push(server);
                }
            }
            let target = room
                .alias
                .clone()
                .map_or_else(|| room.room_id.clone().into(), Into::into);
            (target, via, state.server_name())
        };
        drop(state);
        let hits = self.imp().known.borrow().hits(&room, &[]);
        Data {
            room,
            context,
            target,
            via,
            listed_by,
            summary: None,
            state: None,
            peek: PeekState::Covered,
            space: None,
            space_all: false,
            contact: ContactState::Closed,
            hits,
            bridges: None,
            knocked: false,
            about_open: false,
            contact_shown: false,
            failure: None,
            busy: false,
        }
    }

    /// A copy. No borrow is held while GTK runs.
    pub(crate) fn data(&self) -> Option<Data> {
        self.imp()
            .selected
            .borrow()
            .as_ref()
            .map(|s| s.data.clone())
    }

    pub(crate) fn slots(&self) -> Option<Slots> {
        self.imp()
            .selected
            .borrow()
            .as_ref()
            .map(|s| s.slots.clone())
    }

    /// Applies only if `generation` is still the newest.
    pub(crate) fn update(&self, generation: u64, change: impl FnOnce(&mut Data)) -> bool {
        if !self.imp().details_generation.is_current(generation) {
            return false;
        }
        let mut selected = self.imp().selected.borrow_mut();
        let Some(selected) = selected.as_mut() else {
            return false;
        };
        change(&mut selected.data);
        true
    }

    pub(crate) fn current_details(&self) -> u64 {
        self.imp().details_generation.current()
    }

    pub(crate) fn render_all(&self) {
        self.rerender(&Section::ALL);
    }

    /// A section that held the focus gives it to its first control. An answer then doesn't drop
    /// keyboard focus.
    pub(crate) fn rerender(&self, sections: &[Section]) {
        let (Some(data), Some(slots)) = (self.data(), self.slots()) else {
            return;
        };
        let joined = self.imp().known.borrow().joined.clone();
        let plan = join_action::plan(&data.join_facts(&joined));
        for section in sections {
            let slot = slots.get(*section);
            let had_focus = GtkWindowExt::focus(self).is_some_and(|focus| {
                focus.is_ancestor(slot) || focus == *slot.upcast_ref::<gtk::Widget>()
            });
            match section {
                Section::Header => self.render_header(slot, &data, &plan),
                Section::Banners => header::render_banners(slot, &data),
                Section::About => self.render_about(slot, &data),
                Section::Joining => self.render_joining(slot, &data, &joined),
                Section::Messages => self.render_messages(slot, &data),
                Section::Space => self.render_space(slot, &data),
                Section::Lives => lives::render_lives(slot, &data),
                Section::Contact => self.render_contact(slot, &data),
            }
            if had_focus {
                let moved =
                    first_button(slot.upcast_ref()).is_some_and(|button| button.grab_focus());
                if !moved {
                    slot.child_focus(gtk::DirectionType::TabForward);
                }
            }
        }
    }

    pub(crate) fn plan(&self) -> Option<(Data, JoinPlan)> {
        let data = self.data()?;
        let joined = self.imp().known.borrow().joined.clone();
        let plan = join_action::plan(&data.join_facts(&joined));
        Some((data, plan))
    }

    /// Takes the new context after the ban lists or the joined rooms changed.
    pub(crate) fn refresh_selected_context(&self) {
        let Some(data) = self.data() else {
            return;
        };
        let other_aliases = data
            .read_state()
            .map(|state| state.alt_aliases.clone())
            .unwrap_or_default();
        let (context, hits) = {
            let known = self.imp().known.borrow();
            (
                known.context(&data.room),
                known.hits(&data.room, &other_aliases),
            )
        };
        // A list that names only another alias flags the row too.
        let flag_row = !hits.is_empty() && !context.flagged;
        let generation = self.current_details();
        if self.update(generation, |data| {
            data.context = context;
            data.context.flagged |= flag_row;
            data.hits = hits;
        }) {
            self.rerender(Section::after(Cause::Context));
        }
        if flag_row
            && self
                .imp()
                .known
                .borrow_mut()
                .flagged
                .insert(data.room.room_id.to_string())
        {
            self.refill();
        }
    }

    fn start_loads(&self, generation: u64) {
        let (Some(client), Some(data)) = (self.client(), self.data()) else {
            return;
        };
        let (summary_client, target, via) = (client.clone(), data.target.clone(), data.via.clone());
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::room_summary(&summary_client, &target, via).await },
            move |dialog, answer| {
                let summary = match answer {
                    crate::matrix::SummaryResult::Summary(summary) => Some(*summary),
                    _ => None,
                };
                if dialog.update(generation, |data| data.summary = Some(summary)) {
                    dialog.rerender(Section::after(Cause::Summary));
                }
            },
        );
        let (state_client, room_id, readable) = (
            client.clone(),
            data.room.room_id.clone(),
            data.room.world_readable,
        );
        let asked = room_id.to_string();
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                crate::matrix::room_preview::room_state(&state_client, room_id)
                    .await
                    .for_readable(readable)
            },
            move |dialog, state| dialog.state_arrived(generation, &asked, state),
        );
        if data.room.is_space {
            self.load_space(generation, None);
        }
        if readable && crate::settings::DIRECTORY_FIND_BRIDGES.get() {
            let room_id = data.room.room_id;
            crate::support::widgets::on_tokio_ok(
                self,
                async move { crate::matrix::room_preview::bridges(&client, room_id).await },
                move |dialog, answer| {
                    let names = match answer {
                        Preview::Read(names) => names,
                        _ => Vec::new(),
                    };
                    if dialog.update(generation, |data| data.bridges = Some(names)) {
                        dialog.rerender(&[Section::Lives]);
                    }
                },
            );
        }
    }

    /// A replacement marks that room, even if the selection moved on.
    pub(crate) fn state_arrived(&self, generation: u64, asked: &str, state: Preview<PreviewState>) {
        let replaced = matches!(&state, Preview::Read(read) if read.replacement.is_some());
        if replaced
            && self
                .imp()
                .known
                .borrow_mut()
                .replaced
                .insert(asked.to_owned())
        {
            self.refill();
        }
        let mut wait_over = false;
        if !self.update(generation, |data| {
            data.state = Some(state);
            if matches!(data.contact, ContactState::Waiting) {
                data.contact = ContactState::Loading;
                wait_over = true;
            }
        }) {
            return;
        }
        self.refresh_selected_context();
        self.rerender(Section::after(Cause::State));
        if wait_over {
            self.load_contact(generation);
        }
    }
}

fn first_button(widget: &gtk::Widget) -> Option<gtk::Widget> {
    let mut child = widget.first_child();
    while let Some(current) = child {
        if current.is::<gtk::Button>() && current.is_sensitive() && current.is_visible() {
            return Some(current);
        }
        if let Some(found) = first_button(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::Section;

    // Each section's box index is its place in `ALL`, which is also the display order.
    #[test]
    fn section_index_matches_display_order() {
        for (index, section) in Section::ALL.iter().enumerate() {
            assert_eq!(*section as usize, index);
        }
    }
}
