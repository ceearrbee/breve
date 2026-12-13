//! Tests for opening rooms and threads.
//! A test application is never registered, so `windows()` is empty. Each test passes its own list.

use super::*;
use crate::chat_window::Raise;
use crate::settings::TabGrouping;

const LAYOUTS: [Placement; 4] = [
    Placement::Docked,
    Placement::Windows(TabGrouping::Floating),
    Placement::Windows(TabGrouping::BySpace),
    Placement::Windows(TabGrouping::Single),
];

fn application() -> (MatrixClientApplication, Vec<gtk::Window>) {
    let app = MatrixClientApplication::new(
        "io.github.ceearrbee.Breve.Test",
        gio::ApplicationFlags::NON_UNIQUE,
    );
    let main = MatrixClientWindow::new(&app);
    (app, vec![main.upcast()])
}

fn room(id: &str, space: &str) -> RoomObject {
    glib::Object::builder()
        .property("room-id", id)
        .property("display-name", id)
        .property("parent-space-id", space)
        .build()
}

fn root() -> matrix_sdk::ruma::OwnedEventId {
    matrix_sdk::ruma::owned_event_id!("$root:example.org")
}

fn open(
    app: &MatrixClientApplication,
    windows: &mut Vec<gtk::Window>,
    room: &RoomObject,
    placement: Placement,
) -> gtk::Window {
    let window = app
        .place_room(windows, room, Raise::Now, placement)
        .expect("the room has a window");
    if !windows.contains(&window) {
        windows.push(window.clone());
    }
    window
}

fn tabs(windows: &[gtk::Window], room_id: &str) -> Vec<crate::room_tab::RoomTab> {
    windows
        .iter()
        .flat_map(crate::chat_window::room_tabs_of)
        .filter(|tab| tab.room_id() == room_id)
        .collect()
}

fn thread_window(app: &MatrixClientApplication, room: &RoomObject) -> gtk::Window {
    let window = ChatWindow::new(app);
    crate::chat_window::open_thread_in(&window.imp().tab_view, room, root(), Raise::Now);
    window.upcast()
}

#[test]
fn room_opened_twice_one_tab() {
    skip_without_gtk!();
    for placement in LAYOUTS {
        let (app, mut windows) = application();
        let a = room("!a:example.org", "!space:example.org");
        let first = open(&app, &mut windows, &a, placement);
        let second = open(&app, &mut windows, &a, placement);
        assert_eq!(first, second, "{placement:?}");
        assert_eq!(tabs(&windows, "!a:example.org").len(), 1, "{placement:?}");
    }
}

#[test]
fn thread_tab_elsewhere_no_duplicate() {
    skip_without_gtk!();
    for placement in LAYOUTS {
        let (app, mut windows) = application();
        let a = room("!a:example.org", "");
        windows.push(thread_window(&app, &a));
        open(&app, &mut windows, &a, placement);
        open(&app, &mut windows, &a, placement);
        let held = tabs(&windows, "!a:example.org");
        assert_eq!(held.len(), 2, "{placement:?}");
        assert_eq!(
            held.iter().filter(|tab| tab.is_room_view()).count(),
            1,
            "{placement:?}"
        );

        app.place_thread(&windows, &a, root(), Raise::Now, placement);
        assert_eq!(tabs(&windows, "!a:example.org").len(), 2, "{placement:?}");
    }
}

#[test]
fn thread_room_tab_reused() {
    skip_without_gtk!();
    for placement in LAYOUTS {
        let (app, mut windows) = application();
        let a = room("!a:example.org", "");
        open(&app, &mut windows, &a, placement);
        tabs(&windows, "!a:example.org")[0].show_thread_as_main(root());
        open(&app, &mut windows, &a, placement);
        assert_eq!(tabs(&windows, "!a:example.org").len(), 1, "{placement:?}");
    }
}

#[test]
fn second_view_adds_second_tab() {
    skip_without_gtk!();
    for placement in LAYOUTS {
        let (app, mut windows) = application();
        let a = room("!a:example.org", "!space:example.org");
        let home = open(&app, &mut windows, &a, placement);
        let view = app
            .place_view(&windows, &a, None, 1, Raise::Now, placement)
            .expect("the view has a window");
        assert_eq!(view, home, "view beside room: {placement:?}");
        assert_eq!(tabs(&windows, "!a:example.org").len(), 2, "{placement:?}");

        app.place_view(&windows, &a, None, 1, Raise::Now, placement);
        open(&app, &mut windows, &a, placement);
        assert_eq!(tabs(&windows, "!a:example.org").len(), 2, "{placement:?}");
    }
}

#[test]
fn views_take_next_number() {
    skip_without_gtk!();
    for placement in LAYOUTS {
        let (app, mut windows) = application();
        let a = room("!a:example.org", "!space:example.org");
        open(&app, &mut windows, &a, placement);
        for expected in [1, 2] {
            let view = crate::chat_window::free_view(&windows, "!a:example.org");
            assert_eq!(view, expected, "{placement:?}");
            app.place_view(&windows, &a, None, view, Raise::Now, placement);
            assert_eq!(
                tabs(&windows, "!a:example.org").len(),
                usize::try_from(view).unwrap_or(0) + 1,
                "{placement:?}"
            );
        }

        app.place_view(&windows, &a, Some(root()), 1, Raise::Now, placement);
        app.place_view(&windows, &a, Some(root()), 1, Raise::Now, placement);
        let entries: Vec<String> = tabs(&windows, "!a:example.org")
            .iter()
            .map(crate::chat_window::record_entry)
            .collect();
        let thread_view = encode_tab("!a:example.org", Some("$root:example.org"), 1);
        assert_eq!(entries.len(), 4, "{placement:?}: {entries:?}");
        assert_eq!(
            entries
                .iter()
                .filter(|entry| **entry == thread_view)
                .count(),
            1,
            "{placement:?}: {entries:?}"
        );
    }
}

#[test]
fn retry_stops_when_done() {
    let calls = std::rc::Rc::new(std::cell::Cell::new(0_u8));
    let ended = std::rc::Rc::new(std::cell::Cell::new(None));
    let (seen, last) = (calls.clone(), ended.clone());
    retry_until(
        std::time::Duration::from_millis(1),
        5,
        move || {
            seen.set(seen.get() + 1);
            if seen.get() == 3 {
                Attempt::Done
            } else {
                Attempt::Missing
            }
        },
        move |answer| last.set(Some(answer)),
    );
    assert!(crate::test_support::pump_until(|| calls.get() == 3));
    std::thread::sleep(std::time::Duration::from_millis(30));
    crate::test_support::pump();
    assert_eq!(calls.get(), 3, "timer stops at Done");
    assert_eq!(ended.get(), None, "end handler idle");
}

#[test]
fn exhausted_retry_calls_end_handler() {
    for answer in [Attempt::Pending, Attempt::Missing] {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0_u8));
        let ends = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (seen, heard) = (calls.clone(), ends.clone());
        retry_until(
            std::time::Duration::from_millis(1),
            3,
            move || {
                seen.set(seen.get() + 1);
                answer
            },
            move |last| heard.borrow_mut().push(last),
        );
        assert!(crate::test_support::pump_until(|| !ends
            .borrow()
            .is_empty()));
        std::thread::sleep(std::time::Duration::from_millis(30));
        crate::test_support::pump();
        assert_eq!(calls.get(), 3, "{answer:?}");
        assert_eq!(*ends.borrow(), vec![answer]);
    }
}

#[test]
fn by_space_reuses_space_window() {
    skip_without_gtk!();
    let (app, mut windows) = application();
    let placement = Placement::Windows(TabGrouping::BySpace);
    let work = open(
        &app,
        &mut windows,
        &room("!a:example.org", "!work:example.org"),
        placement,
    );
    let again = open(
        &app,
        &mut windows,
        &room("!b:example.org", "!work:example.org"),
        placement,
    );
    let other = open(
        &app,
        &mut windows,
        &room("!c:example.org", "!home:example.org"),
        placement,
    );
    assert_eq!(work, again);
    assert_ne!(work, other);
}

#[test]
fn window_bucket_follows_policy() {
    assert_eq!(window_bucket(TabGrouping::Single, ""), Some(String::new()));
    assert_eq!(
        window_bucket(TabGrouping::Single, "!work:example.org"),
        Some(String::new())
    );
    assert_eq!(
        window_bucket(TabGrouping::BySpace, "!work:example.org"),
        Some("!work:example.org".to_owned())
    );
    assert_eq!(window_bucket(TabGrouping::BySpace, ""), Some(String::new()));
    assert_eq!(
        window_bucket(TabGrouping::Floating, "!work:example.org"),
        None
    );
}

#[test]
fn jump_shows_room_once() {
    skip_without_gtk!();
    let (app, mut windows) = application();
    let a = room("!a:example.org", "");
    open(&app, &mut windows, &a, Placement::Docked);
    let tab = tabs(&windows, "!a:example.org").remove(0);
    tab.show_thread_as_main(root());

    let mut jump = JumpTries::new("!a:example.org", "$event:example.org");
    jump.show_room_once(&windows);
    assert_eq!(tab.thread_root(), None, "first attempt shows room");

    tab.show_thread_as_main(root());
    jump.show_room_once(&windows);
    jump.show_room_once(&windows);
    assert_eq!(
        tab.thread_root().as_deref(),
        Some("$root:example.org"),
        "thread stays open"
    );
}

#[test]
fn jump_waits_for_tab() {
    skip_without_gtk!();
    let (app, mut windows) = application();
    let mut jump = JumpTries::new("!a:example.org", "$event:example.org");
    jump.show_room_once(&windows);
    assert!(!jump.shown, "nothing shown");

    let a = room("!a:example.org", "");
    open(&app, &mut windows, &a, Placement::Docked);
    tabs(&windows, "!a:example.org")[0].show_thread_as_main(root());
    jump.show_room_once(&windows);
    assert!(jump.shown);
    assert_eq!(tabs(&windows, "!a:example.org")[0].thread_root(), None);
}

#[test]
fn thread_hit_opens_panel() {
    skip_without_gtk!();
    let (app, mut windows) = application();
    let a = room("!a:example.org", "");
    open(&app, &mut windows, &a, Placement::Docked);
    let tab = tabs(&windows, "!a:example.org").remove(0);

    let thread =
        |room: &str, root: &str| crate::chat_window::thread_in_room_tab(&windows, room, root);
    assert_eq!(
        thread("!b:example.org", "$root:example.org"),
        Attempt::Missing
    );
    assert_eq!(thread("!a:example.org", "not an event id"), Attempt::Done);
    assert!(tab.imp().panel_thread_root.borrow().is_none());

    assert_eq!(thread("!a:example.org", "$root:example.org"), Attempt::Done);
    assert_eq!(tab.imp().panel_thread_root.borrow().clone(), Some(root()));
    assert_eq!(tab.thread_root(), None, "main chat stays room");
}

#[test]
fn jump_attempts_outlast_type_wait() {
    assert!(JUMP_TICK * u32::from(JUMP_TRIES) > ROOM_TYPE_WAIT);
    assert!(QUOTE_TICK * u32::from(QUOTE_TRIES) > ROOM_TYPE_WAIT);
}

#[test]
fn open_without_session_no_tab() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let id = matrix_sdk::ruma::room_id!("!a:example.org");
    let stamp = crate::support::generation::latest_open();
    assert_eq!(app.open_room_by_id(id, stamp), Opening::Elsewhere);
}

fn joined_room() -> (
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    matrix_sdk::Room,
) {
    glib::MainContext::new().block_on(crate::test_support::on_runtime(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!open:localhost"),
        )
        .await;
        (server, room)
    }))
}

fn signed_in(room: &matrix_sdk::Room) -> MatrixClientApplication {
    let (app, _windows) = application();
    app.imp().session.replace(Some(room.client()));
    app
}

#[test]
fn open_now_cancels_lookup_unless_refused() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let before = crate::support::generation::start_open();
    assert_eq!(
        app.open_room_now(matrix_sdk::ruma::room_id!("!a:example.org")),
        Opening::Elsewhere
    );
    assert!(
        crate::support::generation::is_latest_open(before),
        "refusal cancels lookup"
    );

    let (_server, room) = joined_room();
    let app = signed_in(&room);
    assert_eq!(app.open_room_now(room.room_id()), Opening::Chat);
    assert!(!crate::support::generation::is_latest_open(before));
}

#[test]
fn plain_open_leaves_generation_latest() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let before = crate::support::generation::start_open();
    app.open_room_by_id(matrix_sdk::ruma::room_id!("!a:example.org"), before);
    assert!(crate::support::generation::is_latest_open(before));
}

#[test]
fn join_end_opens_latest_click() {
    skip_without_gtk!();
    let (_server, room) = joined_room();
    let app = signed_in(&room);
    let join = crate::support::generation::start_open();
    crate::support::generation::start_open();
    assert_eq!(
        app.open_room_after(room.room_id(), join, None),
        Opening::Elsewhere
    );

    let join = crate::support::generation::start_open();
    assert_eq!(
        app.open_room_after(room.room_id(), join, None),
        Opening::Chat
    );
    assert!(
        crate::support::generation::is_latest_open(join),
        "join end cancels click"
    );
}

#[test]
fn later_open_beats_type_wait() {
    skip_without_gtk!();
    let (_server, room) = joined_room();
    let app = signed_in(&room);
    crate::matrix::set_session_active(true);
    let generation = crate::matrix::current_session_generation();
    let stale = crate::support::generation::start_open();
    let latest = crate::support::generation::start_open();
    assert!(
        !app.open_after_type_wait(&room, false, generation, stale, None),
        "a later open won"
    );
    assert!(
        !app.open_after_type_wait(&room, false, generation.wrapping_add(1), latest, None),
        "sign-out during wait"
    );
    // Runs last: the open starts a new stamp.
    assert!(
        app.open_after_type_wait(&room, false, generation, latest, None),
        "control call opens"
    );
}

fn counted() -> (std::rc::Rc<std::cell::Cell<u32>>, AfterOpen) {
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = runs.clone();
    (runs, Box::new(move |_, _| count.set(count.get() + 1)))
}

#[test]
fn deferred_work_runs_on_open() {
    skip_without_gtk!();
    let (_server, room) = joined_room();
    let app = signed_in(&room);
    crate::matrix::set_session_active(true);
    let generation = crate::matrix::current_session_generation();

    let stale = crate::support::generation::start_open();
    let latest = crate::support::generation::start_open();
    let (runs, then) = counted();
    assert!(!app.open_after_type_wait(&room, false, generation, stale, Some(then)));
    let (signed_out, then) = counted();
    let next = generation.wrapping_add(1);
    assert!(!app.open_after_type_wait(&room, false, next, latest, Some(then)));
    let (opened, then) = counted();
    assert!(app.open_after_type_wait(&room, false, generation, latest, Some(then)));
    assert_eq!((runs.get(), signed_out.get(), opened.get()), (0, 0, 1));

    let (late, then) = counted();
    assert_eq!(
        app.open_room_after(room.room_id(), stale, Some(then)),
        Opening::Elsewhere
    );
    assert_eq!(late.get(), 0, "a later open won");
}

#[test]
fn roster_open_ends_lookup_if_opened() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let before = crate::support::generation::start_open();
    app.open_from_roster(&room("!a:example.org", ""));
    assert!(crate::support::generation::is_latest_open(before));

    let (_server, joined) = joined_room();
    let app = signed_in(&joined);
    app.open_from_roster(&RoomObject::new(&joined));
    assert!(!crate::support::generation::is_latest_open(before));
}

#[test]
fn roster_activation_opens_room() {
    skip_without_gtk!();
    let (_server, joined) = joined_room();
    let app = signed_in(&joined);
    let roster = crate::roster::RosterView::default();
    app.connect_roster_opens(&roster);
    let row = RoomObject::new(&joined);
    let model = roster.imp().roster.get().expect("roster").clone();
    model.insert_synthetic(&row);
    let open = HashSet::from([joined.room_id().to_string()]);
    model.set_open_state(&open, &HashSet::new(), None);

    let before = crate::support::generation::start_open();
    roster
        .imp()
        .open_list
        .get()
        .emit_by_name::<()>("activate", &[&0_u32]);
    assert!(!crate::support::generation::is_latest_open(before));
}

#[test]
fn new_window_open_cancels_lookup() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let before = crate::support::generation::start_open();
    app.open_in_new_window(&room("!a:example.org", ""));
    assert!(crate::support::generation::is_latest_open(before));

    let (_server, joined) = joined_room();
    let app = signed_in(&joined);
    app.open_in_new_window(&RoomObject::new(&joined));
    assert!(!crate::support::generation::is_latest_open(before));
}

// The targets that opens produced: "thread" with the root, or "timeline" with the message.
type Opened = std::rc::Rc<std::cell::RefCell<Vec<(&'static str, String)>>>;

fn keep(
    opened: &Opened,
) -> impl FnOnce(&MatrixClientApplication, crate::matrix::HitTarget<'_>) + 'static {
    let opened = std::rc::Rc::clone(opened);
    move |_, target| {
        let kept = match target {
            crate::matrix::HitTarget::Thread { root, .. } => ("thread", root.to_owned()),
            crate::matrix::HitTarget::Message { event_id, .. } => ("timeline", event_id.to_owned()),
        };
        opened.borrow_mut().push(kept);
    }
}

fn hit(event_id: &str, lone_edit: bool) -> crate::matrix::SearchHit {
    crate::matrix::SearchHit {
        room_id: "!a:example.org".to_owned(),
        event_id: event_id.to_owned(),
        lone_edit,
        ..crate::matrix::SearchHit::default()
    }
}

#[test]
fn sessionless_edit_hit_no_lookup() {
    skip_without_gtk!();
    let (app, _windows) = application();
    assert!(app.sdk_room("!a:example.org").is_none(), "no session room");
    assert!(app.sdk_room("not a room id").is_none());
    let edit = hit("$edit:example.org", true);
    assert!(edit.needs_thread_lookup());

    let opened = Opened::default();
    app.open_hit_with(&edit, keep(&opened));
    assert_eq!(
        *opened.borrow(),
        [("timeline", "$edit:example.org".to_owned())]
    );

    let before = crate::support::generation::start_open();
    app.open_hit(&edit);
    assert!(
        !crate::support::generation::is_latest_open(before),
        "hit starts new open"
    );
}

#[test]
fn lookup_opens_thread_or_message() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let opened = Opened::default();
    let stamp = crate::support::generation::start_open();
    assert!(crate::application::open_found::open_found(
        &app,
        stamp,
        "!a:example.org",
        "$edit:example.org",
        Some("$root:example.org"),
        keep(&opened)
    ));
    let stamp = crate::support::generation::start_open();
    assert!(crate::application::open_found::open_found(
        &app,
        stamp,
        "!a:example.org",
        "$edit:example.org",
        None,
        keep(&opened)
    ));
    assert_eq!(
        *opened.borrow(),
        [
            ("thread", "$root:example.org".to_owned()),
            ("timeline", "$edit:example.org".to_owned())
        ]
    );
}

#[test]
fn only_latest_lookup_result_opens() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let opened = Opened::default();
    let found = Some("$root:example.org");

    let slow = crate::support::generation::start_open();
    app.open_hit_with(&hit("$b:example.org", false), keep(&opened));
    assert!(!crate::application::open_found::open_found(
        &app,
        slow,
        "!a:example.org",
        "$a:example.org",
        found,
        keep(&opened)
    ));
    assert_eq!(
        *opened.borrow(),
        [("timeline", "$b:example.org".to_owned())]
    );

    let first = crate::support::generation::start_open();
    let second = crate::support::generation::start_open();
    assert!(!crate::application::open_found::open_found(
        &app,
        first,
        "!a:example.org",
        "$a:example.org",
        found,
        keep(&opened)
    ));
    assert!(crate::application::open_found::open_found(
        &app,
        second,
        "!a:example.org",
        "$a:example.org",
        found,
        keep(&opened)
    ));
    assert_eq!(
        *opened.borrow(),
        [
            ("timeline", "$b:example.org".to_owned()),
            ("thread", "$root:example.org".to_owned())
        ]
    );
}

#[test]
fn late_lookup_reply_is_dropped() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let opened = Opened::default();
    let (send, lookup, ended) = crate::test_support::held_lookup();
    let slow = crate::support::generation::start_open();
    app.open_after_lookup(
        slow,
        "!a:example.org",
        "$a:example.org",
        lookup,
        keep(&opened),
    );
    app.open_hit_with(&hit("$b:example.org", false), keep(&opened));

    assert!(send.send(Some("$root:example.org".to_owned())).is_ok());
    assert!(crate::test_support::pump_until(|| ended.get()));
    assert_eq!(
        *opened.borrow(),
        [("timeline", "$b:example.org".to_owned())]
    );
}

#[test]
fn early_lookup_opens_thread() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let opened = Opened::default();
    let (send, lookup, ended) = crate::test_support::held_lookup();
    let stamp = crate::support::generation::start_open();
    app.open_after_lookup(
        stamp,
        "!a:example.org",
        "$a:example.org",
        lookup,
        keep(&opened),
    );
    assert!(opened.borrow().is_empty(), "the lookup hasn't finished");

    assert!(send.send(Some("$root:example.org".to_owned())).is_ok());
    assert!(crate::test_support::pump_until(|| ended.get()));
    assert_eq!(
        *opened.borrow(),
        [("thread", "$root:example.org".to_owned())]
    );
}

#[test]
fn tab_and_app_opens_cancel() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let room: RoomObject = glib::Object::builder()
        .property("display-name", "Test Room")
        .build();
    let tab = crate::room_tab::RoomTab::new(&room);
    let in_tab = crate::matrix::SearchHit {
        room_id: "!r:example.org".to_owned(),
        event_id: "$b:example.org".to_owned(),
        ..crate::matrix::SearchHit::default()
    };

    let of_the_application = crate::support::generation::start_open();
    tab.open_hit(&in_tab);
    assert!(!crate::support::generation::is_latest_open(
        of_the_application
    ));

    let of_the_tab = crate::support::generation::start_open();
    app.open_hit_with(&hit("$c:example.org", false), keep(&Opened::default()));
    assert!(!crate::support::generation::is_latest_open(of_the_tab));
    tab.shutdown();
}

#[test]
fn view_open_supersedes_lookup_if_opened() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let room: RoomObject = glib::Object::builder()
        .property("display-name", "Test Room")
        .build();
    let before = crate::support::generation::start_open();
    app.open_another_view(&room);
    assert!(crate::support::generation::is_latest_open(before));

    let (_server, joined) = joined_room();
    let app = signed_in(&joined);
    app.open_another_view(&RoomObject::new(&joined));
    assert!(!crate::support::generation::is_latest_open(before));
}

#[test]
fn later_open_stops_jump_attempts() {
    skip_without_gtk!();
    let (_app, windows) = application();
    crate::support::generation::start_open();
    let mut jump = JumpTries::new("!a:example.org", "$a:example.org");
    assert_eq!(jump.step(&windows), Attempt::Missing, "no tab yet");
    crate::support::generation::start_open();
    assert_eq!(jump.step(&windows), Attempt::Done);
}

#[test]
fn ended_session_invite_hidden() {
    skip_without_gtk!();
    let (_server, room) = joined_room();
    let app = signed_in(&room);
    crate::matrix::set_session_active(true);
    let session = crate::matrix::current_session_generation();
    crate::matrix::retire_session_generation();
    assert!(!app.present_invite(room.clone(), None, session));
    crate::matrix::set_session_active(false);
}

#[test]
fn sign_out_retires_pending_opens() {
    skip_without_gtk!();
    let (app, _windows) = application();
    let pending = crate::support::generation::start_open();
    let _ = app.end_session(None, crate::application::teardown::Ending::Expired);
    assert!(!crate::support::generation::is_latest_open(pending));
}

#[test]
fn stale_alias_stamp_is_ignored() {
    skip_without_gtk!();
    let (_server, room) = joined_room();
    let app = signed_in(&room);
    let stale = crate::support::generation::start_open();
    crate::support::generation::start_open();
    let alias = matrix_sdk::ruma::owned_room_alias_id!("#a:example.org");
    assert!(!app.alias_resolved(
        crate::matrix::AliasOpens::Room(room.room_id().to_owned()),
        alias,
        Vec::new(),
        crate::application::route::Asked::Link,
        stale,
    ));
}
