use gtk::prelude::*;
use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_ui::eyeball_im::{Vector, VectorDiff};

use super::Roster;
use crate::models::RoomObject;

fn two_rooms() -> (matrix_sdk::Room, matrix_sdk::Room) {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    runtime.block_on(async {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let a = server
            .sync_joined_room(&client, room_id!("!a:localhost"))
            .await;
        let b = server
            .sync_joined_room(&client, room_id!("!b:localhost"))
            .await;
        (a, b)
    })
}

fn object_at(roster: &Roster, index: u32) -> RoomObject {
    roster.store.item(index).and_downcast().expect("a room")
}

#[test]
fn moved_room_reuses_object() {
    skip_without_gtk!();
    let (a, b) = two_rooms();
    let roster = Roster::new();
    roster.apply(vec![VectorDiff::Append {
        values: Vector::from(vec![a, b.clone()]),
    }]);
    let moved = object_at(&roster, 1);

    roster.apply(vec![
        VectorDiff::Remove { index: 1 },
        VectorDiff::Insert { index: 0, value: b },
    ]);
    assert_eq!(object_at(&roster, 0), moved);
    assert_eq!(roster.store.n_items(), 2);
}

#[test]
fn removed_room_stops_its_watch() {
    skip_without_gtk!();
    let (a, _) = two_rooms();
    let roster = Roster::new();
    roster.apply(vec![VectorDiff::PushBack { value: a }]);
    let watch = object_at(&roster, 0)
        .info_watch()
        .expect("a watch of the room");
    assert!(!watch.is_finished());

    roster.apply(vec![VectorDiff::Remove { index: 0 }]);
    for _ in 0..100 {
        if watch.is_finished() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the watch of a removed room is still running");
}

fn thread_ids(roster: &Roster) -> Vec<String> {
    let mut ids: Vec<String> = roster.thread_stores().borrow().keys().cloned().collect();
    ids.sort();
    ids
}

#[test]
fn removed_room_drops_thread_store() {
    skip_without_gtk!();
    let (a, b) = two_rooms();
    let roster = Roster::new();
    roster.apply(vec![VectorDiff::Append {
        values: Vector::from(vec![a, b]),
    }]);
    roster.set_room_threads("!a:localhost", &[]);
    roster.set_room_threads("!b:localhost", &[]);
    assert_eq!(thread_ids(&roster), ["!a:localhost", "!b:localhost"]);

    roster.apply(vec![VectorDiff::Remove { index: 0 }]);
    assert_eq!(thread_ids(&roster), ["!b:localhost"]);
}

#[test]
fn moved_room_thread_store_survives() {
    skip_without_gtk!();
    let (a, b) = two_rooms();
    let roster = Roster::new();
    roster.apply(vec![VectorDiff::Append {
        values: Vector::from(vec![a, b.clone()]),
    }]);
    roster.set_room_threads("!b:localhost", &[]);

    roster.apply(vec![
        VectorDiff::Remove { index: 1 },
        VectorDiff::Insert { index: 0, value: b },
    ]);
    assert_eq!(thread_ids(&roster), ["!b:localhost"]);
}

#[test]
fn reset_without_room_drops_store() {
    skip_without_gtk!();
    let (a, b) = two_rooms();
    let roster = Roster::new();
    roster.apply(vec![VectorDiff::Append {
        values: Vector::from(vec![a, b.clone()]),
    }]);
    roster.set_room_threads("!a:localhost", &[]);
    roster.set_room_threads("!b:localhost", &[]);

    roster.apply(vec![VectorDiff::Reset {
        values: Vector::from(vec![b]),
    }]);
    assert_eq!(thread_ids(&roster), ["!b:localhost"]);
}

#[test]
fn clearing_list_drops_thread_stores() {
    skip_without_gtk!();
    let (a, _) = two_rooms();
    let roster = Roster::new();
    roster.apply(vec![VectorDiff::PushBack { value: a }]);
    roster.set_room_threads("!a:localhost", &[]);

    roster.clear();
    assert!(thread_ids(&roster).is_empty());
}

#[test]
fn clear_forgets_space_parents() {
    skip_without_gtk!();
    let roster = Roster::new();
    let index = std::collections::HashMap::from([(
        "!a:localhost".to_owned(),
        ("!s:localhost".to_owned(), "Space".to_owned()),
    )]);
    roster.set_parent_index(&index);
    roster.clear();
    assert_eq!(roster.parent_of("!a:localhost"), None);
}

#[test]
#[ignore = "a timing probe; run it by name with --run-ignored only"]
fn reset_of_2000_rooms_timed() {
    skip_without_gtk!();
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let rooms: Vec<matrix_sdk::Room> = runtime.block_on(async {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                for at in 0..2000 {
                    let id = matrix_sdk::ruma::OwnedRoomId::try_from(format!("!r{at}:localhost"))
                        .expect("a room ID");
                    builder.add_joined_room(matrix_sdk_test::JoinedRoomBuilder::new(&id));
                }
            })
            .await;
        client.joined_rooms()
    });
    let _guard = runtime.enter();
    let roster = Roster::new();
    let start = std::time::Instant::now();
    roster.apply(vec![VectorDiff::Reset {
        values: Vector::from(rooms),
    }]);
    eprintln!("RESET 2000 rooms: {:?}", start.elapsed());
}
