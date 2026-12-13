use super::SortMode;
use super::*;

#[test]
fn room_threads_emit_one_change() {
    skip_without_gtk!();
    let roster = Roster::new();
    let threads: Vec<ThreadObject> = (0..5).map(|_| glib::Object::new()).collect();
    roster.set_room_threads("!r:example.org", &threads[..2]);
    let store = roster.thread_stores().borrow()["!r:example.org"].clone();
    let changes = Rc::new(std::cell::Cell::new(0));
    let seen = changes.clone();
    store.connect_items_changed(move |_, _, _, _| seen.set(seen.get() + 1));
    roster.set_room_threads("!r:example.org", &threads);
    assert_eq!(changes.get(), 1);
    assert_eq!(store.n_items(), 5);
}
#[test]
fn activity_sorter_needs_items_changed() {
    use super::RoomObject;
    use gtk::prelude::*;

    skip_without_gtk!();
    let store = gio::ListStore::new::<RoomObject>();
    let older: RoomObject = glib::Object::new();
    let newer: RoomObject = glib::Object::new();
    older.set_room_id("!older:example.org");
    older.set_last_ts(100_u64);
    newer.set_room_id("!newer:example.org");
    newer.set_last_ts(200_u64);
    store.append(&older);
    store.append(&newer);

    let sorted = gtk::SortListModel::new(
        Some(store.clone()),
        Some(super::sorter_for(SortMode::Activity)),
    );
    let ids = |model: &gtk::SortListModel| {
        crate::support::list_model::items::<RoomObject>(model)
            .map(|room| room.room_id())
            .collect::<Vec<String>>()
    };
    assert_eq!(ids(&sorted), ["!newer:example.org", "!older:example.org"]);

    older.set_last_ts(300_u64);
    assert_eq!(
        ids(&sorted),
        ["!newer:example.org", "!older:example.org"],
        "no re-sort on property"
    );

    store.items_changed(0, 1, 1);
    assert_eq!(ids(&sorted), ["!older:example.org", "!newer:example.org"]);
}

#[test]
fn own_window_room_marked_apart() {
    skip_without_gtk!();
    let roster = Roster::new();
    let docked: RoomObject = glib::Object::new();
    docked.set_room_id("!docked:example.org");
    let apart: RoomObject = glib::Object::new();
    apart.set_room_id("!apart:example.org");
    roster.store.append(&docked);
    roster.store.append(&apart);
    let ids = |ids: &[&str]| {
        ids.iter()
            .map(|id| (*id).to_owned())
            .collect::<HashSet<_>>()
    };

    roster.set_open_state(
        &ids(&["!docked:example.org", "!apart:example.org"]),
        &ids(&["!apart:example.org"]),
        Some("!docked:example.org"),
    );
    assert!(!docked.is_open_apart());
    assert!(apart.is_open_apart());
    assert!(apart.is_open());

    roster.set_open_state(
        &ids(&["!docked:example.org"]),
        &ids(&[]),
        Some("!docked:example.org"),
    );
    assert!(!apart.is_open_apart(), "mark cleared");
}

#[test]
fn server_notices_stay_in_section() {
    use gtk::prelude::*;

    skip_without_gtk!();
    let roster = Roster::new();
    let notices: RoomObject = glib::Object::new();
    notices.set_room_id("!notices:example.org");
    notices.set_is_favourite(true);
    let plain: RoomObject = glib::Object::new();
    plain.set_room_id("!plain:example.org");
    roster.insert_synthetic(&notices);
    roster.insert_synthetic(&plain);
    let counts = |roster: &Roster| {
        (
            roster.server_notices.n_items(),
            roster.favourites.n_items(),
            roster.low_priority.n_items(),
            roster.rooms.n_items(),
        )
    };
    assert_eq!(counts(&roster), (0, 1, 0, 1), "tag unresolved");

    notices.set_is_server_notice(true);
    assert_eq!(counts(&roster), (1, 0, 0, 1), "favorite notices room");

    notices.set_is_favourite(false);
    notices.set_is_low_priority(true);
    assert_eq!(counts(&roster), (1, 0, 0, 1));

    notices.set_is_server_notice(false);
    assert_eq!(counts(&roster), (0, 0, 1, 1), "the tag is gone");
}

#[test]
fn home_ignores_space_view_search() {
    use gtk::prelude::*;

    skip_without_gtk!();
    let roster = Roster::new();
    let room: RoomObject = glib::Object::new();
    room.set_room_id("!room:example.org");
    room.set_display_name("Canada");
    room.set_has_unread(true);
    roster.store.append(&room);

    let counts = |roster: &Roster| {
        (
            roster.rooms.n_items(),
            roster.home_rooms.n_items(),
            roster.home_unread.n_items(),
        )
    };
    assert_eq!(counts(&roster), (1, 1, 1), "unfiltered, the two agree");

    roster.set_space(Some(HashSet::from(["!elsewhere:example.org".to_owned()])));
    assert_eq!(counts(&roster), (0, 1, 1), "a space must not empty Home");

    roster.set_space(None);
    roster.set_view(ViewMode::Favourites);
    assert_eq!(counts(&roster), (0, 1, 1), "nor a category tile");

    roster.set_view(ViewMode::All);
    roster.set_search("nothing matches this");
    assert_eq!(counts(&roster), (0, 1, 1), "nor a search term");
}

#[test]
fn sort_mode_maps_dropdown_positions() {
    assert_eq!(SortMode::from_position(0), SortMode::Activity);
    assert_eq!(SortMode::from_position(1), SortMode::Name);
    assert_eq!(SortMode::from_position(2), SortMode::Activity);
    assert_eq!(SortMode::from_position(99), SortMode::Activity);
}

#[test]
fn sort_mode_round_trips_key() {
    for mode in [SortMode::Activity, SortMode::Name] {
        assert_eq!(SortMode::from_key(mode.as_key()), mode);
        assert_eq!(SortMode::from_position(mode.position()), mode);
    }
    assert_eq!(SortMode::from_key(""), SortMode::Activity);
    assert_eq!(SortMode::from_key("unread"), SortMode::Activity);
}

#[test]
fn mute_alone_recounts_lists() {
    use gtk::prelude::*;

    skip_without_gtk!();
    let roster = Roster::new();
    let room: RoomObject = glib::Object::new();
    room.set_room_id("!mute:example.org");
    roster.insert_synthetic(&room);
    let changes = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = changes.clone();
    roster
        .store
        .connect_items_changed(move |_, _, _, _| seen.set(seen.get() + 1));
    room.set_is_muted(true);
    assert_eq!(changes.get(), 1, "mute notifies once");
    room.set_is_muted(true);
    assert_eq!(changes.get(), 1, "same value, no change");
    room.set_is_muted(false);
    assert_eq!(changes.get(), 2);
}
