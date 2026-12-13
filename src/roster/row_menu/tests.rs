use super::read_state::{read_state_of, show_read_state, ReadState};
use super::{row_menu, MenuFacts};
use crate::models::RoomObject;
use crate::shell::leave::LeaveKind;
use crate::shell::room_copy::Handles;
use crate::support::menu_case::rules;
use gtk::gio;
use gtk::prelude::*;

const UNREAD: ReadState = ReadState {
    has_unread: true,
    unread_count: 7,
    has_mention: true,
    marked_unread: false,
};

const FACTS: MenuFacts = MenuFacts {
    unread: true,
    favourite: false,
    low_priority: false,
    kind: LeaveKind::Room,
};

fn team() -> Handles {
    Handles {
        name: "Team".to_owned(),
        main_alias: Some("#team:example.org".to_owned()),
        user_id: None,
        room_id: "!abc:example.org".to_owned(),
        invite_link: None,
    }
}

fn menu(facts: MenuFacts) -> gio::Menu {
    row_menu(facts, &team())
}

// Action names section by section, without submenus.
fn actions(menu: &gio::Menu) -> Vec<String> {
    rules::sections(menu)
        .into_iter()
        .flatten()
        .filter_map(|item| item.action)
        .collect()
}

#[test]
fn row_menu_follows_menu_rules() {
    let read = rules::sections(&menu(FACTS));
    assert!(
        rules::faults(&read).is_empty(),
        "{:?}",
        rules::faults(&read)
    );
    let want = vec![
        vec!["Open in New Window", "Open Another View", "Mark as Read"],
        vec!["Favorite", "Low Priority", "Notifications", "Add to Space…"],
        vec!["Copy", "Room Settings"],
        vec!["Leave Room…"],
    ];
    assert_eq!(rules::plain_labels(&read), want);
    assert!(crate::support::menu_case::broken(&menu(FACTS)).is_empty());
    let settings = &read[2][1];
    assert_eq!(settings.accel.as_deref(), Some("<Alt>Return"));
    assert_eq!(read[3][0].action.as_deref(), Some("row.leave"));
}

#[test]
fn row_menu_omits_export_invite() {
    for kind in [LeaveKind::Room, LeaveKind::Direct, LeaveKind::Space] {
        let names = actions(&menu(MenuFacts { kind, ..FACTS }));
        for gone in ["row.export", "row.invite", "row.invite-elsewhere"] {
            assert!(!names.iter().any(|name| name == gone), "{gone}");
        }
    }
}

#[test]
fn favorite_low_priority_are_checks() {
    let read = rules::sections(&menu(FACTS));
    for item in &read[1][..2] {
        assert!(item.action.is_some());
    }
    let model = menu(FACTS);
    let sort = model
        .item_link(1, gio::MENU_LINK_SECTION)
        .expect("the sort section");
    for index in 0..2 {
        assert!(sort
            .item_attribute_value(index, gio::MENU_ATTRIBUTE_TARGET, None)
            .is_none());
    }
}

#[test]
fn copy_submenu_holds_room_parts() {
    let read = rules::sections(&menu(FACTS));
    let copy = read[2][0].submenu.as_ref().expect("a submenu");
    assert_eq!(
        rules::plain_labels(copy),
        [vec!["Name", "Address", "Room ID"]]
    );
    let bare = rules::sections(&row_menu(FACTS, &Handles::default()));
    assert_eq!(rules::plain_labels(&bare)[2], ["Room Settings"]);
}

#[test]
fn each_kind_names_settings_leave() {
    let space = rules::plain_labels(&rules::sections(&menu(MenuFacts {
        kind: LeaveKind::Space,
        ..FACTS
    })));
    assert_eq!(space[2].last().map(String::as_str), Some("Space Settings"));
    assert_eq!(space.last().expect("a section"), &["Leave Space…"]);
    let direct = rules::plain_labels(&rules::sections(&menu(MenuFacts {
        kind: LeaveKind::Direct,
        ..FACTS
    })));
    assert_eq!(direct.last().expect("a section"), &["Leave Conversation…"]);
}

#[test]
fn every_item_names_row_action() {
    let names = actions(&menu(FACTS));
    assert!(names.iter().all(|name| name.starts_with("row.")));
}

// A space can't go into a space from here.
#[test]
fn menu_follows_room() {
    let space = menu(MenuFacts {
        kind: LeaveKind::Space,
        ..FACTS
    });
    let names = actions(&space);
    for gone in ["row.add-to-space", "row.new-window", "row.another-view"] {
        assert!(!names.iter().any(|name| name == gone), "{gone}");
    }
}

#[test]
fn read_room_offers_mark_unread() {
    let read = rules::plain_labels(&rules::sections(&menu(MenuFacts {
        unread: false,
        ..FACTS
    })));
    assert_eq!(read[0].last().map(String::as_str), Some("Mark as Unread"));
}

#[test]
fn each_notification_mode_one_item() {
    let read = rules::sections(&menu(FACTS));
    let modes = read[1][2].submenu.as_ref().expect("a submenu");
    assert_eq!(modes[0].len(), 4);
    assert!(modes[0]
        .iter()
        .all(|item| item.action.as_deref() == Some("row.notify")));
}

#[test]
fn row_changes_moment_user_asks() {
    assert_eq!(
        UNREAD.after_the_ask(true),
        ReadState {
            has_unread: false,
            unread_count: 0,
            has_mention: false,
            marked_unread: false,
        },
        "read clears the badge"
    );

    let read = ReadState {
        has_unread: false,
        unread_count: 0,
        has_mention: false,
        marked_unread: false,
    };
    assert_eq!(
        read.after_the_ask(false),
        ReadState {
            has_unread: true,
            marked_unread: true,
            ..read
        },
        "unread shows the dot and keeps the count"
    );
}

#[test]
fn refused_read_state_is_restored() {
    skip_without_gtk!();
    let room: RoomObject = glib::Object::builder()
        .property("display-name", "Design")
        .build();
    show_read_state(&room, UNREAD);
    assert_eq!(read_state_of(&room), UNREAD);

    let held = read_state_of(&room);
    show_read_state(&room, held.after_the_ask(true));
    assert!(!room.has_unread());
    assert_eq!(room.unread_count(), 0);

    // The homeserver refused, so the badge is the user's again.
    show_read_state(&room, held);
    assert_eq!(read_state_of(&room), UNREAD);
    assert!(room.has_mention());
}
