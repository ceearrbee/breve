//! Widget tests of Join a Room, without a homeserver. The state is set by hand.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::details::{PeekState, Section};
use super::RoomDirectoryDialog;
use crate::domain::directory::filter::Filters;
use crate::domain::directory::peek_lines::PeekLine;
use crate::domain::directory::PublicRoom;
use crate::matrix::room_preview::{Peek, Preview};
use crate::models::directory_room::DirectoryRoom;
use crate::support::list_state::Phase;

fn room(id: &str, name: &str) -> PublicRoom {
    let mut room = PublicRoom::bare(id.try_into().expect("an ID"));
    room.display_name = name.to_owned();
    room.world_readable = true;
    room.members = 12;
    room.topic = "Talk about it".to_owned();
    room
}

fn dialog() -> RoomDirectoryDialog {
    let dialog = RoomDirectoryDialog::default();
    {
        let mut state = dialog.imp().state.borrow_mut();
        state.term = "a".to_owned();
        state.servers = vec!["hs.org".to_owned()];
        state.rows = vec![
            room("!a:example.org", "Alpha"),
            room("!b:example.org", "Beta"),
        ];
        state.total = Some(40);
        state.phase = Phase::Loaded;
    }
    dialog.refill();
    dialog
}

fn rows(dialog: &RoomDirectoryDialog) -> Vec<DirectoryRoom> {
    dialog
        .store()
        .iter::<DirectoryRoom>()
        .filter_map(Result::ok)
        .collect()
}

#[test]
fn list_shows_rooms_and_count() {
    skip_without_gtk!();
    let dialog = dialog();
    assert_eq!(rows(&dialog).len(), 2);
    assert_eq!(dialog.imp().count_label.label(), "2 of about 40 rooms");
    assert_eq!(
        dialog.imp().stack.visible_child_name().as_deref(),
        Some("list")
    );
}

#[test]
fn row_label_has_facts() {
    skip_without_gtk!();
    let dialog = dialog();
    let label = super::controls::row_label(&rows(&dialog)[0]);
    assert_eq!(label, "Alpha, 12 members, Talk about it");
}

#[test]
fn filter_dot_and_local_note() {
    skip_without_gtk!();
    let dialog = dialog();
    assert!(!dialog.imp().filters_dot.get_visible());
    dialog.imp().state.borrow_mut().filters = Filters {
        guests: true,
        ..Filters::default()
    };
    dialog.refill();
    assert!(dialog.imp().filters_dot.get_visible());
    assert_eq!(
        dialog.imp().stack.visible_child_name().as_deref(),
        Some("nomatch")
    );
    assert!(dialog
        .imp()
        .count_label
        .label()
        .ends_with("Filters and sorting apply only to rooms that Breve has received."));
}

#[test]
fn address_is_one_row() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.imp().state.borrow_mut().typed_room = Some(super::list::TypedRoom {
        room: room("!x:example.org", "There"),
        target: "#x:example.org".try_into().expect("an alias"),
        via: Vec::new(),
    });
    dialog.refill();
    let rows = rows(&dialog);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].is_lookup_result());
    assert_eq!(dialog.imp().count_label.label(), "Exact address match");
}

#[test]
fn history_covered_on_new_selection() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(0);
    let generation = dialog.current_details();
    assert!(matches!(
        dialog.data().expect("a selection").peek,
        PeekState::Covered
    ));
    let shown = Preview::Read(Peek {
        lines: vec![PeekLine {
            sender: "@alice:example.org".to_owned(),
            text: "hello".to_owned(),
            time_ms: None,
            stands_in: false,
        }],
        bridges: Vec::new(),
    });
    assert!(dialog.update(generation, |data| data.peek = PeekState::Shown(shown)));
    dialog.selection().set_selected(1);
    let data = dialog.data().expect("a selection");
    assert_eq!(data.room.display_name, "Beta");
    assert!(matches!(data.peek, PeekState::Covered));
    dialog.selection().set_selected(0);
    assert!(matches!(
        dialog.data().expect("a selection").peek,
        PeekState::Covered
    ));
    assert!(!dialog.update(generation, |_| {}), "old answer ignored");
}

#[test]
fn flagged_room_confirms_reports_failure() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(0);
    let generation = dialog.current_details();
    dialog.update(generation, |data| {
        data.hits = vec![crate::domain::invite_risk::ListHit {
            list: "Bans".to_owned(),
            entity: "!a:example.org".to_owned(),
            kind: crate::domain::invite_risk::RuleMatch::Exact,
            reason: None,
        }];
        data.failure = Some("No room has that address.".to_owned());
    });
    let (_, plan) = dialog.plan().expect("a plan");
    assert!(plan.confirm_first);
    dialog.render_all();
    let header = dialog.slots().expect("slots").get(Section::Header).clone();
    let mut child = header.first_child();
    let mut found = false;
    while let Some(widget) = child {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            found |= label.label() == "No room has that address." && label.has_css_class("error");
        }
        child = widget.next_sibling();
    }
    assert!(found, "reason under button");
}

#[test]
fn narrow_row_activation_opens_details() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.imp().split.set_collapsed(true);
    assert!(!dialog.imp().split.shows_content());
    dialog.imp().list.emit_by_name::<()>("activate", &[&0u32]);
    assert!(dialog.imp().split.shows_content());
    assert_eq!(
        dialog.data().expect("a selection").room.display_name,
        "Alpha"
    );
}

#[test]
fn late_state_marks_asked_room() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(0);
    let first = dialog.current_details();
    dialog.selection().set_selected(1);
    let replaced = crate::matrix::room_preview::PreviewState {
        replacement: Some("!new:example.org".to_owned()),
        ..Default::default()
    };
    dialog.state_arrived(first, "!a:example.org", Preview::Read(replaced));
    let known = dialog.imp().known.borrow();
    assert!(known.replaced.contains("!a:example.org"));
    assert!(
        !known.replaced.contains("!b:example.org"),
        "selected room unmarked"
    );
    drop(known);
    assert!(
        dialog.data().expect("a selection").state.is_none(),
        "old answer fills nothing"
    );
    let first_row = rows(&dialog)
        .into_iter()
        .find(|row| row.room_id().as_deref() == Some("!a:example.org"))
        .expect("the row of the asked room");
    assert!(first_row.context().replaced, "row tagged Replaced");
}

#[test]
fn contact_loads_after_state() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(0);
    let generation = dialog.current_details();
    dialog.open_contact();
    assert!(matches!(
        dialog.data().expect("a selection").contact,
        super::details::ContactState::Waiting
    ));
    dialog.state_arrived(generation, "!a:example.org", Preview::NotReadable);
    assert!(matches!(
        dialog.data().expect("a selection").contact,
        super::details::ContactState::Loading
    ));
}

#[test]
fn join_window_has_minimum_size() {
    skip_without_gtk!();
    let dialog = dialog();
    let window: &gtk::Window = dialog.upcast_ref();
    assert!(window.is_resizable());
    assert_eq!(
        (window.width_request(), window.height_request()),
        super::window::MIN_SIZE
    );
}

fn space_of(dialog: &RoomDirectoryDialog, rooms: usize) {
    dialog.selection().set_selected(0);
    let generation = dialog.current_details();
    let page = crate::matrix::HierarchyPage {
        rooms: (0..rooms)
            .map(|at| {
                (
                    room(&format!("!c{at}:hs.org"), &format!("Child {at}")),
                    false,
                )
            })
            .collect(),
        next_batch: None,
        routes: std::collections::HashMap::new(),
    };
    dialog.update(generation, |data| {
        data.room.is_space = true;
        data.space = Some(Ok(page));
        data.about_open = false;
    });
}

fn space_rows(dialog: &RoomDirectoryDialog) -> usize {
    let slot = dialog.slots().expect("slots").get(Section::Space).clone();
    let mut found = 0;
    let mut stack = vec![slot.upcast::<gtk::Widget>()];
    while let Some(widget) = stack.pop() {
        if widget.is::<adw::ActionRow>() {
            found += 1;
            continue;
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            child = next.next_sibling();
            stack.push(next);
        }
    }
    found
}

#[test]
fn wide_pane_lists_space_rooms() {
    skip_without_gtk!();
    let dialog = dialog();
    space_of(&dialog, 12);
    dialog.set_wide(false);
    dialog.render_all();
    assert_eq!(space_rows(&dialog), 8);
    dialog.set_wide(true);
    assert_eq!(space_rows(&dialog), 12, "wide pane folds rooms");
}

#[test]
fn wide_pane_sections_start_closed() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(0);
    dialog.set_wide(true);
    dialog.render_all();
    let data = dialog.data().expect("a selection");
    assert!(matches!(data.peek, PeekState::Covered));
    assert!(matches!(data.contact, super::details::ContactState::Closed));
    assert!(!data.contact_shown);
}

#[test]
fn refill_keeps_selected_details() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(1);
    let shown = dialog.current_details();
    dialog.refill();
    assert_eq!(dialog.current_details(), shown, "no reload");
    assert!(dialog.data().is_some());
}

#[test]
fn refill_without_selection_clears_details() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(1);
    dialog.imp().state.borrow_mut().rows.truncate(1);
    dialog.refill();
    assert!(dialog.data().is_none());
    assert_eq!(
        dialog.imp().details_stack.visible_child_name().as_deref(),
        Some("none")
    );
}

#[test]
fn scan_wait_holds_pending_join() {
    skip_without_gtk!();
    let dialog = dialog();
    dialog.selection().set_selected(0);
    assert!(!dialog.lists_scanned(super::actions::Waiting::OldRoom));
    assert_eq!(
        dialog.imp().pending_join.get(),
        Some((dialog.current_details(), super::actions::Waiting::OldRoom))
    );
}
