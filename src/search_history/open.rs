//! Opens a result in the room tab's timeline. The room actions `search.next-result` and
//! `search.previous-result` step through the last list.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;
use matrix_sdk::Room;

use super::found::Found;
use crate::room_tab::RoomTab;

/// The room of the dialog, and the widget that opened it.
#[derive(Clone)]
pub(super) struct Target {
    anchor: glib::WeakRef<gtk::Widget>,
    pub(super) room: Room,
}

impl Target {
    pub(super) fn new(anchor: Option<&gtk::Widget>, room: &Room) -> Self {
        let weak = glib::WeakRef::new();
        weak.set(anchor);
        Self {
            anchor: weak,
            room: room.clone(),
        }
    }

    /// The tab that holds the anchor, else the room's tab in any window.
    pub(super) fn tab(&self) -> Option<RoomTab> {
        let room_id = self.room.room_id().as_str();
        let near = self
            .anchor
            .upgrade()
            .and_then(|anchor| anchor.ancestor(RoomTab::static_type()))
            .and_downcast::<RoomTab>()
            .filter(|tab| tab.room_id() == room_id);
        near.or_else(|| {
            let windows = gio::Application::default()
                .and_downcast::<gtk::Application>()
                .map(|app| app.windows())
                .unwrap_or_default();
            crate::chat_window::room_tab_anywhere(&windows, room_id, None).map(|(_, tab)| tab)
        })
    }

    /// A row of the earlier room opens that room. A reply in a thread opens its thread. A lone edit
    /// looks up its thread first, in the cache only if this room's row came from this device.
    pub(super) fn open(&self, found: &Found) {
        if found.earlier_room.is_some() {
            if let Some(app) = crate::application::instance() {
                app.open_hit(&hit_of(found, self.room.room_id().as_str()));
            }
            return;
        }
        let Some(tab) = self.tab() else {
            crate::support::widgets::toast_in_active_window(&gettextrs::gettext(
                "Open the conversation, then try again",
            ));
            return;
        };
        if found.kind == crate::domain::message_kind::Kind::RoomEvent {
            crate::support::generation::start_open();
            tab.jump_to_event(&found.event_id);
        } else if found.from_device {
            tab.open_archive_entry(&entry_of(found));
        } else {
            tab.open_hit(&hit_of(found, self.room.room_id().as_str()));
        }
    }

    /// Opens `found`, then replies from the timeline's composer. A thread reply goes to its thread.
    pub(super) fn reply(&self, found: &Found) {
        self.open(found);
        if found.thread_root.is_some() {
            return;
        }
        let (Some(tab), Ok(id)) = (
            self.tab(),
            matrix_sdk::ruma::OwnedEventId::try_from(found.event_id.as_str()),
        ) else {
            return;
        };
        tab.chat_view().enter_reply(id);
    }

    pub(super) fn quote(&self, found: &Found) {
        if let Some(tab) = self.tab() {
            let name = found.name();
            tab.quote(&name, &found.line(&name));
        }
    }

    /// `shown` names the moment in a notice.
    pub(super) fn go_to(&self, ts_ms: u64, shown: String) {
        if let Some(tab) = self.tab() {
            tab.chat_view().jump_to_moment(ts_ms, shown);
        }
    }
}

// Opening reads only the event, its thread and whether it is a lone edit.
fn entry_of(found: &Found) -> crate::matrix::ArchiveEntry {
    crate::matrix::ArchiveEntry {
        event_id: found.event_id.clone(),
        sender: found.sender.clone(),
        body: found.body.clone(),
        timestamp_ms: found.timestamp_ms,
        edited_ms: None,
        body_state: found.body_state,
        redaction: None,
        edit_of: None,
        group_size: found.group_size,
        action: found.action,
        thread_root: found.thread_root.clone(),
        lone_edit: found.lone_edit,
        kind: found.kind,
    }
}

fn hit_of(found: &Found, own: &str) -> crate::matrix::SearchHit {
    crate::matrix::SearchHit {
        room_id: found.earlier_room.as_deref().unwrap_or(own).to_owned(),
        event_id: found.event_id.clone(),
        sender: found.sender.clone(),
        body: found.body.clone(),
        timestamp_ms: found.timestamp_ms,
        sender_name: found.sender_name.clone(),
        action: found.action,
        thread_root: found.thread_root.clone(),
        lone_edit: found.lone_edit,
        kind: found.kind,
        ..crate::matrix::SearchHit::default()
    }
}

pub(super) fn copy_link(room: &Room, found: &Found, near: &gtk::Widget) {
    if let Some(room) = crate::matrix::room_of_row(room, found.earlier_room.as_deref()) {
        copy_event_link(&room, &found.event_id, near);
    }
}

/// Shared with the Pins tab.
pub(crate) fn copy_event_link(room: &Room, event_id: &str, near: &gtk::Widget) {
    let Ok(event_id) = matrix_sdk::ruma::OwnedEventId::try_from(event_id) else {
        return;
    };
    let room = room.clone();
    crate::support::widgets::on_tokio_ok(
        near,
        async move {
            match room.matrix_to_event_permalink(event_id.clone()).await {
                Ok(link) => link.to_string(),
                Err(error) => {
                    tracing::warn!(%error, "no route to room; link has no server");
                    room.room_id().matrix_to_event_uri(event_id).to_string()
                }
            }
        },
        |near, link| {
            near.clipboard().set_text(&link);
            crate::support::widgets::toast_near(near, &gettextrs::gettext("Link copied"));
        },
    );
}

/// Held by the tab's actions. A new dialog installs new actions, dropping the old list.
pub(super) struct Stepper {
    rows: RefCell<Vec<Found>>,
    at: Cell<Option<usize>>,
    target: Target,
    actions: glib::WeakRef<gio::SimpleActionGroup>,
}

impl Stepper {
    pub(super) fn install(target: &Target) -> Rc<Self> {
        let actions = gio::SimpleActionGroup::new();
        let stepper = Rc::new(Self {
            rows: RefCell::default(),
            at: Cell::new(None),
            target: target.clone(),
            actions: actions.downgrade(),
        });
        for (name, forward) in [("next-result", true), ("previous-result", false)] {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(false);
            let held = Rc::clone(&stepper);
            action.connect_activate(move |_, _| held.step(forward));
            actions.add_action(&action);
        }
        if let Some(tab) = target.tab() {
            tab.insert_action_group("search", Some(&actions));
        }
        stepper
    }

    pub(super) fn set(&self, rows: Vec<Found>) {
        let any = rows.iter().any(|row| row.earlier_room.is_none());
        self.rows.replace(rows);
        self.at.set(None);
        let Some(actions) = self.actions.upgrade() else {
            return;
        };
        for name in ["next-result", "previous-result"] {
            if let Some(action) = crate::support::actions::simple_action(&actions, name) {
                action.set_enabled(any);
            }
        }
    }

    /// The user opened `found`, and the next step starts from it.
    pub(super) fn opened(&self, found: &Found) {
        let at = self
            .rows
            .borrow()
            .iter()
            .position(|row| row.key() == found.key());
        self.at.set(at);
    }

    fn step(&self, forward: bool) {
        let rows = self.rows.borrow().clone();
        // Passes over rows of the earlier room: its tab has no step actions to go on with.
        let next = |at| step_index(at, rows.len(), forward);
        let own = std::iter::successors(next(self.at.get()), |at| next(Some(*at)))
            .find(|at| rows[*at].earlier_room.is_none());
        let Some(at) = own else {
            crate::support::widgets::toast_in_active_window(&if forward {
                gettextrs::gettext("This is the last result")
            } else {
                gettextrs::gettext("This is the first result")
            });
            return;
        };
        self.at.set(Some(at));
        self.target.open(&rows[at]);
    }
}

/// No position yet: forward gives the first result, back the last. Past an end gives `None`.
pub(super) fn step_index(at: Option<usize>, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match (at, forward) {
        (None, true) => Some(0),
        (None, false) => Some(len - 1),
        (Some(at), true) => (at + 1 < len).then_some(at + 1),
        (Some(at), false) => at.checked_sub(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn earlier() -> Found {
        Found {
            event_id: "$a:example.org".to_owned(),
            earlier_room: Some("!old:example.org".to_owned()),
            ..Found::default()
        }
    }

    #[test]
    fn hit_keeps_its_room() {
        let own = "!new:example.org";
        assert_eq!(hit_of(&earlier(), own).room_id, "!old:example.org");
        assert_eq!(hit_of(&Found::default(), own).room_id, own);
    }

    // The room has no tab here, so only a row that opens another room starts an open.
    #[test]
    fn earlier_row_opens_through_app() {
        skip_without_gtk!();
        let app = crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        app.set_default();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let target = Target::new(None, &room);
        let before = crate::support::generation::start_open();
        target.open(&Found::default());
        assert!(crate::support::generation::is_latest_open(before));
        target.open(&earlier());
        assert!(!crate::support::generation::is_latest_open(before));
    }

    #[test]
    fn step_passes_earlier_rows() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let stepper = Stepper::install(&Target::new(None, &room));
        let own = |id: &str| Found {
            event_id: id.to_owned(),
            ..Found::default()
        };
        stepper.set(vec![own("$1"), earlier(), own("$2")]);
        let before = crate::support::generation::start_open();
        for (opened, forward, reached) in [
            (own("$1"), true, 2),
            (own("$2"), false, 0),
            (earlier(), true, 2),
            (earlier(), false, 0),
        ] {
            stepper.opened(&opened);
            stepper.step(forward);
            assert_eq!(stepper.at.get(), Some(reached));
        }
        assert!(crate::support::generation::is_latest_open(before));
        stepper.set(vec![own("$1"), earlier()]);
        stepper.opened(&own("$1"));
        stepper.step(true);
        assert_eq!(stepper.at.get(), Some(0), "no own row follows");
    }

    #[test]
    fn step_stops_at_list_ends() {
        assert_eq!(step_index(None, 3, true), Some(0));
        assert_eq!(step_index(None, 3, false), Some(2));
        assert_eq!(step_index(Some(0), 3, true), Some(1));
        assert_eq!(step_index(Some(2), 3, true), None);
        assert_eq!(step_index(Some(0), 3, false), None);
        assert_eq!(step_index(Some(2), 3, false), Some(1));
    }

    #[test]
    fn empty_list_has_no_step() {
        assert_eq!(step_index(None, 0, true), None);
        assert_eq!(step_index(Some(4), 0, false), None);
    }
}
