//! Probe of the all-tabs grid over conversations the trim parked, on the real window and a mock
//! homeserver. It prints the longest main-loop stall while the grid opens and closes.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{user_id, OwnedRoomId};
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::JoinedRoomBuilder;

use super::screenshots::{let_the_pane_fill, minutes_ago, prepare, window_with, Pane, SIZE};
use crate::appearance::figures::settle;

const ROOMS: usize = 6;
const LINES: usize = 250;

fn rooms_with_history() -> (MatrixMockServer, Vec<matrix_sdk::Room>) {
    let context = glib::MainContext::new();
    context.block_on(crate::test_support::on_runtime(async {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.mock_room_state_encryption().plain().mount().await;
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default())
            .mount()
            .await;
        let sender = user_id!("@priya:localhost");
        let start = minutes_ago(600);
        let mut ids = Vec::new();
        for room in 0..ROOMS {
            let id = OwnedRoomId::try_from(format!("!probe{room}:localhost")).expect("a room id");
            let factory = EventFactory::new().room(&id);
            let mut builder = JoinedRoomBuilder::new(&id).add_state_event(
                factory
                    .room_name(format!("Probe {room}"))
                    .sender(sender)
                    .into_raw_sync_state(),
            );
            for line in 0..LINES {
                let minutes = u64::try_from(line).unwrap_or(0);
                builder = builder.add_timeline_event(
                    factory
                        .text_msg(format!("Line {line} of the probe, with some words in it."))
                        .sender(sender)
                        .server_ts(start + minutes * 60_000),
                );
            }
            server.sync_room(&client, builder).await;
            ids.push(id);
        }
        let rooms = ids
            .iter()
            .map(|id| client.get_room(id).expect("the room is synced"))
            .collect();
        (server, rooms)
    }))
}

// The longest gap between two ticks of a 5 ms timer while the main loop runs for `span`, which is
// the longest time the loop was busy.
fn longest_stall(span: Duration) -> Duration {
    let worst = Rc::new(Cell::new(Duration::ZERO));
    let last = Rc::new(Cell::new(Instant::now()));
    let tick = glib::timeout_add_local(
        Duration::from_millis(5),
        glib::clone!(
            #[strong]
            worst,
            move || {
                let now = Instant::now();
                worst.set(worst.get().max(now - last.get()));
                last.set(now);
                glib::ControlFlow::Continue
            }
        ),
    );
    let main_loop = glib::MainLoop::new(None, false);
    let quit = main_loop.clone();
    glib::timeout_add_local_once(span, move || quit.quit());
    main_loop.run();
    tick.remove();
    worst.get()
}

// Run with `GSETTINGS_SCHEMA_DIR=_build/data cargo nextest run --all-features --run-ignored only
// --no-capture -E 'test(tab_grid_probe)'`.
#[test]
#[ignore = "a probe that prints timings"]
fn tab_grid_probe() {
    skip_without_gtk!();
    prepare();
    let (_server, rooms) = rooms_with_history();
    let window = window_with(&Pane::Rooms(&rooms), None, SIZE);
    let_the_pane_fill();
    let grid = window
        .active_pane()
        .map(|parts| parts.overview.clone())
        .expect("the grid of all tabs");
    let tabs = window.existing_tab_view().expect("the tabs");
    // The first open gives each tab an image, and a visit after it makes the image stale.
    grid.set_open(true);
    longest_stall(Duration::from_millis(500));
    grid.set_open(false);
    longest_stall(Duration::from_millis(500));
    for i in 0..tabs.n_pages() {
        tabs.set_selected_page(&tabs.nth_page(i));
        let_the_pane_fill();
    }
    tabs.set_selected_page(&tabs.nth_page(0));
    let_the_pane_fill();
    let chats: Vec<crate::chat::ChatView> = (0..tabs.n_pages())
        .filter_map(|i| {
            tabs.nth_page(i)
                .child()
                .downcast::<crate::room_tab::RoomTab>()
                .ok()
        })
        .map(|tab| tab.chat_view())
        .collect();
    // The trim parks a long timeline that stays off screen for ten minutes.
    for chat in &chats[1..] {
        chat.park();
    }
    settle();

    grid.set_open(true);
    let open = longest_stall(Duration::from_millis(1500));
    let opened = chats[1..]
        .iter()
        .filter(|chat| !chat.imp().trim.parked.get())
        .count();
    grid.set_open(false);
    let close = longest_stall(Duration::from_millis(1500));
    eprintln!(
        "tab grid probe: {ROOMS} tabs of {LINES} messages; open stall {open:?}, \
         close stall {close:?}, parked logs opened by the grid {opened} of {}",
        chats.len() - 1
    );
    window.destroy();
}
