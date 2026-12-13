use super::*;

fn hit() -> SearchHit {
    SearchHit {
        room_id: "!room:example.org".to_owned(),
        event_id: "$event".to_owned(),
        sender: "@who:example.org".to_owned(),
        body: "hello".to_owned(),
        timestamp_ms: 0,
        ..SearchHit::default()
    }
}

#[test]
fn each_toggle_names_order() {
    assert_eq!(order_of(Some("oldest")), SearchOrder::Oldest);
    assert_eq!(order_of(Some("best")), SearchOrder::BestMatch);
    assert_eq!(order_of(Some("newest")), SearchOrder::Newest);
    assert_eq!(order_of(None), SearchOrder::Newest);
}

#[test]
fn hits_need_no_state_row() {
    assert!(search_state_text(&SearchOutcome::Done(vec![hit()])).is_none());
}

#[test]
fn empty_answer_differs_from_failure() {
    let empty = search_state_text(&SearchOutcome::Done(Vec::new()));
    let failed = search_state_text(&SearchOutcome::Failed(SearchError {
        no_answer: true,
        code: None,
    }));
    assert!(empty.is_some());
    assert!(failed.is_some());
    assert_ne!(empty, failed);
}

#[test]
fn no_answer_reports_unresponsive_homeserver() {
    let text = search_state_text(&SearchOutcome::Failed(SearchError {
        no_answer: true,
        code: None,
    }))
    .expect("a failure states itself");
    assert!(text.contains("didn't answer"), "{text}");
}

#[test]
fn homeserver_without_search_says_so() {
    let text = search_state_text(&SearchOutcome::Failed(SearchError {
        no_answer: false,
        code: Some("M_UNRECOGNIZED".to_owned()),
    }))
    .expect("a failure states itself");
    assert!(text.contains("doesn't support message search"), "{text}");
}

#[test]
fn other_code_named_in_row() {
    let text = search_state_text(&SearchOutcome::Failed(SearchError {
        no_answer: false,
        code: Some("M_LIMIT_EXCEEDED".to_owned()),
    }))
    .expect("a failure states itself");
    assert!(text.contains("M_LIMIT_EXCEEDED"), "{text}");
}

#[test]
fn search_in_flight_says_working() {
    assert!(search_state_text(&SearchOutcome::Working).is_some());
}

fn mock_client() -> (matrix_sdk::test_utils::mocks::MatrixMockServer, Client) {
    let context = glib::MainContext::new();
    context.block_on(crate::test_support::on_runtime(async {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        (server, client)
    }))
}

fn search_for_test() -> (
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    adw::Dialog,
    Rc<Search>,
) {
    let (server, client) = mock_client();
    let window = form_window("search");
    let page = adw::PreferencesPage::new();
    let (controls, _, senders) = controls();
    let results = adw::PreferencesGroup::new();
    page.add(&controls);
    page.add(&results);
    set_page(&window, &page);
    let search = Rc::new(Search {
        client,
        window: window.downgrade(),
        page,
        controls,
        senders,
        days: RefCell::default(),
        rows: RefCell::default(),
        results,
        on_hit: Rc::new(|_, _, _| {}),
        term: RefCell::default(),
        round: crate::support::generation::Generation::default(),
        work: RefCell::default(),
        hits: RefCell::default(),
        next_batch: RefCell::default(),
        server_error: RefCell::default(),
        order: Cell::new(SearchOrder::Newest),
        sender_ids: RefCell::default(),
        server_seen: Cell::new(0),
    });
    (server, window, search)
}

fn row_of(search: &Search, event_id: &str) -> adw::ActionRow {
    row_by(search, event_id, "@who:example.org")
}

fn row_by(search: &Search, event_id: &str, sender: &str) -> adw::ActionRow {
    let key = (event_id.to_owned(), sender.to_owned());
    search.rows.borrow()[&key].1.clone()
}

fn shown_rows(search: &Search) -> Vec<adw::ActionRow> {
    let days = search.days.borrow();
    days.iter().flat_map(|(_, rows)| rows.clone()).collect()
}

fn lone_edit(sender: &str, timestamp_ms: u64) -> SearchHit {
    SearchHit {
        sender: sender.to_owned(),
        body: format!("words of {sender}"),
        timestamp_ms,
        edited_ms: Some(timestamp_ms),
        lone_edit: true,
        ..hit()
    }
}

#[test]
fn two_senders_get_two_rows() {
    skip_without_gtk!();
    let (_server, _window, search) = search_for_test();
    let (alice, mallory) = ("@alice:example.org", "@mallory:example.org");
    let merged = crate::matrix::merge_hits(
        vec![lone_edit(alice, 100)],
        vec![lone_edit(mallory, 200)],
        SearchOrder::Newest,
    );
    search.hits.replace(merged);
    search.show();

    assert_eq!(search.rows.borrow().len(), 2);
    let shown = shown_rows(&search);
    assert_eq!(shown.len(), 2);
    assert_ne!(shown[0], shown[1]);
    assert_eq!(row_by(&search, "$event", mallory), shown[0]);
    assert_eq!(row_by(&search, "$event", alice), shown[1]);
    assert!(shown[1]
        .subtitle()
        .unwrap_or_default()
        .contains("words of @alice"));

    search.senders.set_selected(2);
    search.show();
    let shown = shown_rows(&search);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0], row_by(&search, "$event", alice));
    assert!(shown[0]
        .subtitle()
        .unwrap_or_default()
        .contains("words of @alice"));
}

#[test]
fn row_follows_hit_later_page() {
    const DAY: u64 = 86_400_000;
    skip_without_gtk!();
    let (_server, _window, search) = search_for_test();
    let who = "@who:example.org";
    let other = SearchHit {
        event_id: "$other".to_owned(),
        ..lone_edit(who, 7 * DAY)
    };
    search.hits.replace(crate::matrix::merge_hits(
        vec![lone_edit(who, 5 * DAY)],
        vec![other],
        SearchOrder::Newest,
    ));
    search.show();
    let edit_row = row_of(&search, "$event");
    let other_row = row_of(&search, "$other");
    let heading = |search: &Search| {
        let days = search.days.borrow();
        days.iter()
            .map(|(group, _)| group.title().to_string())
            .collect::<Vec<_>>()
    };
    let before = heading(&search);
    assert_eq!(before.len(), 2, "two days: {before:?}");

    let message = SearchHit {
        body: "old words".to_owned(),
        thread_root: Some("$root".to_owned()),
        edited_ms: None,
        ..hit()
    };
    let message = SearchHit {
        timestamp_ms: DAY,
        ..message
    };
    let found = std::mem::take(&mut *search.hits.borrow_mut());
    search.hits.replace(crate::matrix::merge_hits(
        found,
        vec![message],
        SearchOrder::Newest,
    ));
    search.show();

    assert_ne!(row_of(&search, "$event"), edit_row);
    assert_eq!(row_of(&search, "$other"), other_row);
    let hit = search
        .hits
        .borrow()
        .iter()
        .find(|hit| hit.event_id == "$event")
        .cloned();
    let hit = hit.expect("the hit");
    assert_eq!(hit.body, "words of @who:example.org", "edit text");
    assert_eq!(hit.timestamp_ms, DAY, "the message time");
    assert_eq!(hit.thread_root.as_deref(), Some("$root"));
    let after = heading(&search);
    assert_eq!(after.len(), 2, "{after:?}");
    assert_ne!(after, before);
    assert_eq!(shown_rows(&search).len(), 2);
}

#[test]
fn message_removes_forged_edit_row() {
    skip_without_gtk!();
    let (_server, _window, search) = search_for_test();
    let (alice, mallory) = ("@alice:example.org", "@mallory:example.org");
    search.hits.replace(crate::matrix::merge_hits(
        vec![lone_edit(alice, 100)],
        vec![lone_edit(mallory, 200)],
        SearchOrder::Newest,
    ));
    search.show();
    assert_eq!(shown_rows(&search).len(), 2);

    let message = SearchHit {
        sender: alice.to_owned(),
        body: "old words".to_owned(),
        timestamp_ms: 50,
        ..hit()
    };
    let found = std::mem::take(&mut *search.hits.borrow_mut());
    search.hits.replace(crate::matrix::merge_hits(
        found,
        vec![message],
        SearchOrder::Newest,
    ));
    search.show();

    let shown = shown_rows(&search);
    assert_eq!(shown.len(), 1);
    assert_eq!(search.rows.borrow().len(), 1);
    assert!(shown[0]
        .subtitle()
        .unwrap_or_default()
        .contains("words of @alice"));
}

#[test]
fn second_show_reuses_each_row() {
    skip_without_gtk!();
    let (_server, _window, search) = search_for_test();
    let second = SearchHit {
        event_id: "$second".to_owned(),
        timestamp_ms: 1,
        ..hit()
    };
    search.hits.replace(vec![hit(), second]);
    search.show();
    let first = row_of(&search, "$event");
    search.show();
    assert_eq!(row_of(&search, "$event"), first, "the same row");
    assert_eq!(search.rows.borrow().len(), 2);
    let held: Vec<adw::ActionRow> = search
        .days
        .borrow()
        .iter()
        .flat_map(|(_, rows)| rows.clone())
        .collect();
    assert!(held.contains(&first));
}

#[test]
fn reorder_new_term_clear_rows() {
    skip_without_gtk!();
    let (_server, _window, search) = search_for_test();
    search.hits.replace(vec![hit()]);
    search.show();
    let first = row_of(&search, "$event");
    search.reorder(SearchOrder::Oldest);
    assert_ne!(row_of(&search, "$event"), first);
    search.start("another term".to_owned());
    assert!(search.rows.borrow().is_empty());
    assert!(search.days.borrow().is_empty());
}

#[test]
fn closed_search_is_freed() {
    skip_without_gtk!();
    let (_server, client) = mock_client();
    let host = adw::Window::new();
    host.present();
    let (dialog, search) = build(client, Rc::new(|_, _, _| {}), "");
    dialog.present(Some(&host));
    search.hits.replace(vec![hit()]);
    search.next_batch.replace(Some("next".to_owned()));
    search.show();
    let weak = Rc::downgrade(&search);
    drop(search);
    crate::test_support::pump();
    assert!(weak.upgrade().is_some());
    dialog.force_close();
    drop(dialog);
    crate::test_support::pump_until(|| weak.upgrade().is_none());
    assert!(weak.upgrade().is_none());
    host.destroy();
}

#[test]
fn device_search_during_server_wait() {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let server = async move {
        rx.await.ok();
        "server"
    };
    let device = async move {
        tx.send(()).ok();
        "device"
    };
    let out = glib::MainContext::new().block_on(both(server, device));
    assert_eq!(out, ("server", "device"));
}

#[test]
fn stopped_search_fails() {
    let (server, device) = super::stopped_batch();
    assert!(server.is_err());
    assert!(device.is_empty());
}
