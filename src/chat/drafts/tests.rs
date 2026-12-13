use std::collections::{HashMap, HashSet};

use super::{adopt, epoch, forget, get, has_draft, key, move_room_draft, prune, set, split};

fn rooms(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

fn drafts(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries
        .iter()
        .map(|(id, text)| ((*id).to_owned(), (*text).to_owned()))
        .collect()
}

#[test]
fn room_draft_counts_thread_text() {
    assert!(!has_draft("!mark:example.org"));
    set(&key("!mark:example.org", Some("$root")), "in a thread");
    assert!(has_draft("!mark:example.org"), "a thread draft counts");
    assert!(!has_draft("!mark"), "prefix is another room");
    set(&key("!mark:example.org", Some("$root")), "");
    assert!(!has_draft("!mark:example.org"), "emptied draft");
    set(&key("!mark:example.org", None), "in the room");
    assert!(has_draft("!mark:example.org"));
    set(&key("!mark:example.org", None), "");
}

#[test]
fn blank_text_is_no_draft() {
    let room = "!blank:example.org";
    for blank in [" ", "   ", "\n", " \n\t "] {
        set(room, blank);
        assert!(!has_draft(room), "{blank:?} counts as a draft");
        assert_eq!(get(room), "");
    }
    set(room, "words");
    set(room, "  ");
    assert!(!has_draft(room), "blank clears");
    set(room, " kept ");
    assert_eq!(get(room), " kept ", "stored whole");
    set(room, "");
}

#[test]
fn thread_draft_has_own_key() {
    let main = key("!a:example.org", None);
    let thread = key("!a:example.org", Some("$root1"));
    assert_eq!(main, "!a:example.org", "room key is ID");
    assert_eq!(thread, "!a:example.org|$root1");
    assert_eq!(split(&thread), ("!a:example.org", Some("$root1")));
    assert_eq!(split(&main), ("!a:example.org", None));
    assert_ne!(thread, key("!a:example.org", Some("$root2")));
    set(&main, "for the room");
    set(&thread, "for the thread");
    assert_eq!(get(&main), "for the room");
    assert_eq!(get(&thread), "for the thread");
    assert_eq!(get(&key("!a:example.org", Some("$root2"))), "");
    set(&thread, "");
    assert_eq!(get(&thread), "");
    assert_eq!(get(&main), "for the room", "thread keeps room");
    set(&main, "");
}

#[test]
fn leaving_room_drops_drafts() {
    let stored = drafts(&[
        ("!stay:example.org", "room"),
        ("!stay:example.org|$root", "thread"),
        ("!left:example.org", "room"),
        ("!left:example.org|$root", "thread"),
        ("!empty:example.org", ""),
    ]);
    let kept = prune(stored, &rooms(&["!stay:example.org", "!empty:example.org"]));
    assert_eq!(
        kept,
        drafts(&[
            ("!stay:example.org", "room"),
            ("!stay:example.org|$root", "thread")
        ])
    );
}

#[test]
fn typed_text_beats_late_load() {
    forget();
    set("!typed:example.org", "typed now");
    let stored = drafts(&[
        ("!typed:example.org", "from the store"),
        ("!both:example.org", "store"),
    ]);
    let known = rooms(&["!typed:example.org", "!both:example.org"]);
    assert!(adopt(epoch(), stored, &known));
    assert_eq!(get("!typed:example.org"), "typed now");
    assert_eq!(get("!both:example.org"), "store");
    let again = adopt(epoch(), drafts(&[("!both:example.org", "store")]), &known);
    assert!(!again, "nothing new, no signal");
    forget();
}

#[test]
fn earlier_session_load_dropped() {
    let before = epoch();
    set("!a:example.org", "typed by the last account");
    forget();
    let added = adopt(
        before,
        drafts(&[("!a:example.org", "old account")]),
        &rooms(&["!a:example.org"]),
    );
    assert!(!added);
    assert_eq!(get("!a:example.org"), "");
    assert!(super::DIRTY.with(|dirty| dirty.borrow().is_empty()));
}

#[test]
fn change_without_client_waits() {
    forget();
    let before = super::SCHEDULED.with(std::cell::Cell::get);
    set("!wait:example.org", "early");
    assert_eq!(super::SCHEDULED.with(std::cell::Cell::get), before + 1);
    assert!(super::take_dirty().is_none(), "no client, no write");
    assert!(super::DIRTY.with(|dirty| dirty.borrow().contains("!wait:example.org")));
    forget();
}

#[test]
fn cache_answers_get_after_set() {
    set("!a:example.org", "half a sentence");
    assert_eq!(get("!a:example.org"), "half a sentence");
    set("!a:example.org", "");
    assert_eq!(get("!a:example.org"), "");
    assert_eq!(get("!b:example.org"), "");
}

#[test]
fn draft_round_trips_through_store() {
    let found = crate::support::runtime::block_on_worker(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!store:localhost"))
            .await;
        let thread = super::key("!store:localhost", Some("$root:localhost"));
        let first = super::store::send(
            client.clone(),
            vec![
                ("!store:localhost".to_owned(), "older".to_owned()),
                (thread.clone(), "in the thread".to_owned()),
                ("!gone:localhost".to_owned(), "no room".to_owned()),
            ],
        );
        let second = super::store::send(
            client.clone(),
            vec![("!store:localhost".to_owned(), "newer".to_owned())],
        );
        assert!(first.await.expect("an answer").is_empty());
        assert!(second.await.expect("an answer").is_empty());
        let rooms = ["!store:localhost".to_owned(), "!gone:localhost".to_owned()];
        let main = super::store::read_rooms(&client, &rooms).await;
        let in_thread =
            super::store::read_thread(&client, "!store:localhost", "$root:localhost").await;
        let cleared = super::store::send(client.clone(), vec![(thread, String::new())]);
        assert!(cleared.await.expect("an answer").is_empty());
        let after = super::store::read_thread(&client, "!store:localhost", "$root:localhost").await;
        (main, in_thread, after)
    });
    assert_eq!(found.0, drafts(&[("!store:localhost", "newer")]));
    assert_eq!(found.1.as_deref(), Some("in the thread"));
    assert_eq!(found.2, None, "empty clears");
}

#[test]
fn pending_clear_blocks_old_text() {
    forget();
    set("!sent:example.org", "");
    let added = adopt(
        epoch(),
        drafts(&[("!sent:example.org", "the old text")]),
        &rooms(&["!sent:example.org"]),
    );
    assert!(!added);
    assert_eq!(get("!sent:example.org"), "");
    forget();
}

#[test]
fn failed_write_is_tried_again() {
    forget();
    super::again(epoch(), vec!["!fail:example.org".to_owned()]);
    assert!(super::pending("!fail:example.org"));
    for _ in 0..super::MAX_FAILS {
        super::again(epoch(), vec!["!fail:example.org".to_owned()]);
    }
    super::DIRTY.with(|dirty| dirty.borrow_mut().clear());
    super::again(epoch(), vec!["!fail:example.org".to_owned()]);
    assert!(!super::pending("!fail:example.org"), "retry capped");
    set("!fail:example.org", "new");
    super::DIRTY.with(|dirty| dirty.borrow_mut().clear());
    super::again(epoch(), vec!["!fail:example.org".to_owned()]);
    assert!(super::pending("!fail:example.org"));
    forget();
    let old = epoch();
    forget();
    super::again(old, vec!["!fail:example.org".to_owned()]);
    assert!(!super::pending("!fail:example.org"));
}

fn store_client() -> (
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    matrix_sdk::Client,
) {
    crate::support::runtime::block_on_worker(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!store:localhost"))
            .await;
        (server, client)
    })
}

#[test]
fn change_after_sign_out_dropped() {
    super::forget_for_sign_out();
    set("!after:example.org", "the text before the edit");
    assert_eq!(get("!after:example.org"), "");
    assert!(!super::pending("!after:example.org"), "no pending key");
    forget();
}

#[test]
fn sign_out_load_takes_changes() {
    let ctx = glib::MainContext::default();
    let _owner = ctx.acquire().expect("own the main context");
    let (_server, client) = store_client();
    super::forget_for_sign_out();
    super::load(client, rooms(&["!store:localhost"]));
    set("!store:localhost", "new words");
    assert_eq!(get("!store:localhost"), "new words");
    forget();
}

// A link can open a conversation before the rooms load.
#[test]
fn new_session_takes_early_changes() {
    let (_server, client) = store_client();
    super::forget_for_sign_out();
    super::begin_session(&client);
    set("!early:example.org", "words");
    assert_eq!(get("!early:example.org"), "words");
    forget();
}

#[test]
fn new_account_drops_old_drafts() {
    let (_server, last) = store_client();
    super::begin_session(&last);
    set("!shared:example.org", "the last account");
    let next = crate::test_support::offline_client();
    assert_ne!(next.user_id(), last.user_id());
    super::begin_session(&next);
    assert_eq!(get("!shared:example.org"), "");
    let held = super::CLIENT.with(|held| {
        held.borrow()
            .as_ref()
            .map(|c| c.user_id().map(ToOwned::to_owned))
    });
    assert_eq!(held, Some(next.user_id().map(ToOwned::to_owned)));
    forget();
}

#[test]
fn following_upgrade_moves_room_draft() {
    set("!old-move:example.org", "half written");
    set(&key("!old-move:example.org", Some("$root")), "in a thread");
    assert!(move_room_draft(
        "!old-move:example.org",
        "!new-move:example.org"
    ));
    assert_eq!(get("!new-move:example.org"), "half written");
    assert_eq!(get("!old-move:example.org"), "", "old room empty");
    assert_eq!(
        get(&key("!old-move:example.org", Some("$root"))),
        "in a thread",
        "thread draft stays"
    );
    set("!new-move:example.org", "");
    set(&key("!old-move:example.org", Some("$root")), "");
}

#[test]
fn room_move_refused_over_new_draft() {
    set("!old-keep:example.org", "old text");
    set("!new-keep:example.org", "new text");
    assert!(!move_room_draft(
        "!old-keep:example.org",
        "!new-keep:example.org"
    ));
    assert_eq!(get("!new-keep:example.org"), "new text");
    assert_eq!(get("!old-keep:example.org"), "old text", "nothing is lost");
    assert!(!move_room_draft(
        "!empty:example.org",
        "!new-keep:example.org"
    ));
    assert!(
        !move_room_draft("!old-keep:example.org", "!old-keep:example.org"),
        "same room ignored"
    );
    set("!old-keep:example.org", "");
    set("!new-keep:example.org", "");
}

#[test]
fn draft_after_sign_out_refused() {
    super::forget_for_sign_out();
    assert!(!super::set("!out:example.org", "late"));
    assert_eq!(super::get("!out:example.org"), "");
    super::SIGNED_OUT.with(|signed_out| signed_out.set(false));
    assert!(super::set("!out:example.org", ""));
}

#[test]
fn sign_out_takes_kept_voice() {
    use crate::chat::voice::{kept, recorder::Recording};
    let dirs = crate::test_support::isolate_user_dirs();
    kept::begin_session("@me:example.org");
    let path = dirs.path().join("take.ogg");
    std::fs::write(&path, b"opus").expect("audio");
    let recording = Recording {
        path,
        length: std::time::Duration::from_secs(2),
        levels: vec![0.5],
    };
    assert!(kept::stash("!r:example.org", &recording));
    super::clear();
    assert!(!kept::has("!r:example.org"));
    kept::begin_session("@me:example.org");
    assert!(!kept::has("!r:example.org"), "kept audio gone");
}

#[test]
fn share_now_on_empty_flip() {
    use super::Share;
    assert_eq!(super::share(false, "a"), Share::Now);
    assert_eq!(super::share(true, ""), Share::Now);
    assert_eq!(super::share(true, " \n"), Share::Now);
    assert_eq!(super::share(true, "ab"), Share::Later);
    // A lone space in an empty field changes no draft. A share would clear the field.
    assert_eq!(super::share(false, ""), Share::Never);
    assert_eq!(super::share(false, " "), Share::Never);
}

// Keys between a flip share on a timer, so a key doesn't run every view's and row's listener.
#[test]
fn typing_notifies_on_flip_only() {
    skip_without_gtk!();
    let (_app, _owner, heard) = crate::chat::tests::count_draft_changes();
    let room = "!typing:example.org";
    assert!(super::set_while_typing(room, "h"));
    assert_eq!(heard.get(), 1, "first letter");
    assert!(super::set_while_typing(room, "hi"));
    assert!(super::set_while_typing(room, "hi!"));
    assert_eq!(heard.get(), 1, "timer wait");
    assert!(super::set_while_typing(room, ""));
    assert_eq!(heard.get(), 2, "emptied field");
}
