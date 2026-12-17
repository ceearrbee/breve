use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
use matrix_sdk::ruma::{room_id, server_name, user_id, RoomVersionId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};

use super::{is_space_once_known, overview};

#[async_test]
async fn test_overview_lists_children_homeserver_holds() {
    let space = room_id!("!space:localhost");
    let child = room_id!("!child:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, space).await;
    server
        .mock_get_hierarchy()
        .ok_with_room_ids(vec![space, child])
        .mount()
        .await;

    let overview = overview(&room, super::HIERARCHY_PAGES)
        .await
        .expect("an overview");

    assert_eq!(overview.ids.len(), 1);
    assert!(overview.ids.contains(child.as_str()));
    assert!(overview.summaries.contains_key(child.as_str()));
    assert!(!overview.more, "no Show More");
}

#[async_test]
async fn test_hierarchy_error_uses_local_children() {
    let space = room_id!("!space:localhost");
    let child = room_id!("!child:localhost");
    let admin = user_id!("@admin:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server.sync_joined_room(&client, space).await;
    let f = EventFactory::new().room(space).sender(admin);
    let link = SpaceChildEventContent::new(vec![server_name!("localhost").to_owned()]);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(space)
                .add_state_event(f.create(admin, RoomVersionId::V11))
                .add_state_event(f.event(link).state_key(child.as_str())),
        )
        .await;
    server.mock_get_hierarchy().error500().mount().await;

    let overview = overview(&room, super::HIERARCHY_PAGES)
        .await
        .expect("the local children");

    assert_eq!(overview.ids.len(), 1);
    assert!(overview.ids.contains(child.as_str()));
    assert!(overview.summaries.is_empty());
}

#[async_test]
async fn test_overview_carries_child_order_keys() {
    let space = room_id!("!space:localhost");
    let (keyed, plain) = (room_id!("!keyed:localhost"), room_id!("!plain:localhost"));
    let admin = user_id!("@admin:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server.sync_joined_room(&client, space).await;
    let f = EventFactory::new().room(space).sender(admin);
    let mut with_key = SpaceChildEventContent::new(vec![server_name!("localhost").to_owned()]);
    with_key.order = Some(matrix_sdk::ruma::SpaceChildOrder::parse("m").expect("an order"));
    let without = SpaceChildEventContent::new(vec![server_name!("localhost").to_owned()]);
    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(space)
                .add_state_event(f.create(admin, RoomVersionId::V11))
                .add_state_event(f.event(with_key).state_key(keyed.as_str()))
                .add_state_event(f.event(without).state_key(plain.as_str())),
        )
        .await;
    server.mock_get_hierarchy().error500().mount().await;

    let overview = overview(&room, super::HIERARCHY_PAGES)
        .await
        .expect("the local children");

    assert_eq!(overview.ids.len(), 2);
    assert_eq!(overview.orders.len(), 1);
    assert_eq!(
        overview.orders.get(keyed.as_str()).map(String::as_str),
        Some("m")
    );
}

#[async_test]
async fn test_overview_without_children_errors() {
    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, space).await;
    server.mock_get_hierarchy().error500().mount().await;

    assert!(overview(&room, super::HIERARCHY_PAGES).await.is_err());
}

fn hierarchy_page(rooms: &[&str], next: Option<&str>) -> serde_json::Value {
    let rooms: Vec<serde_json::Value> = rooms
        .iter()
        .map(|id| {
            serde_json::json!({
                "room_id": id, "num_joined_members": 2, "world_readable": false,
                "guest_can_join": false, "join_rule": "public", "children_state": [],
                "name": format!("name of {id}"),
            })
        })
        .collect();
    match next {
        Some(next) => serde_json::json!({ "rooms": rooms, "next_batch": next }),
        None => serde_json::json!({ "rooms": rooms }),
    }
}

#[async_test]
async fn test_overview_reads_each_hierarchy_page() {
    use wiremock::matchers::{method, path_regex, query_param};
    use wiremock::{Mock, ResponseTemplate};
    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, space).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/hierarchy$"))
        .and(query_param("from", "p2"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(hierarchy_page(&["!b:localhost"], None)),
        )
        .with_priority(1)
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/hierarchy$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(hierarchy_page(
            &[space.as_str(), "!a:localhost"],
            Some("p2"),
        )))
        .with_priority(2)
        .mount(server.server())
        .await;

    let overview = overview(&room, super::HIERARCHY_PAGES)
        .await
        .expect("an overview");

    assert_eq!(overview.summaries.len(), 2);
    assert_eq!(
        overview.summaries["!a:localhost"].name,
        "name of !a:localhost"
    );
    assert!(overview.summaries.contains_key("!b:localhost"));
    assert!(
        !overview.ids.contains(space.as_str()),
        "space not own child"
    );
}

#[async_test]
async fn test_endless_hierarchy_stops_at_bound() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};
    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, space).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/hierarchy$"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(hierarchy_page(&["!a:localhost"], Some("more"))),
        )
        .expect(super::HIERARCHY_PAGES as u64)
        .mount(server.server())
        .await;

    let overview = overview(&room, super::HIERARCHY_PAGES)
        .await
        .expect("an overview");

    assert_eq!(overview.summaries.len(), 1);
    assert!(overview.more, "Show More shown");
}

#[async_test]
async fn test_space_detected_once_type_arrives() {
    let space = room_id!("!space:localhost");
    let admin = user_id!("@admin:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server.sync_joined_room(&client, space).await;
    assert!(!room.is_space(), "no create event yet");

    let f = EventFactory::new().room(space).sender(admin);
    let wait = is_space_once_known(&room, std::time::Duration::from_secs(10));
    let sync = server.sync_room(
        &client,
        JoinedRoomBuilder::new(space)
            .add_state_event(f.create(admin, RoomVersionId::V11).with_space_type()),
    );
    let (is_space, _) = tokio::join!(wait, sync);

    assert!(is_space);
}

#[async_test]
async fn test_type_wait_ends_at_bound() {
    let room_id = room_id!("!room:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, room_id).await;

    let started = std::time::Instant::now();
    let is_space = is_space_once_known(&room, std::time::Duration::from_millis(50)).await;

    assert!(!is_space);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

async fn space_and_room(server: &MatrixMockServer) -> matrix_sdk::Client {
    let client = server.client_builder().build().await;
    server
        .sync_joined_room(&client, room_id!("!space:localhost"))
        .await;
    server
        .sync_joined_room(&client, room_id!("!child:localhost"))
        .await;
    client
}

#[async_test]
async fn test_refused_parent_link_adds_room() {
    use matrix_sdk::ruma::events::StateEventType;
    use wiremock::ResponseTemplate;

    let server = MatrixMockServer::new().await;
    let client = space_and_room(&server).await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path_regex(r"/state/m\.space\.parent/"))
        .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
            "errcode": "M_NOT_FOUND",
            "error": "Event not found."
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .ok(matrix_sdk::ruma::owned_event_id!("$child"))
        .mock_once()
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceParent)
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "errcode": "M_FORBIDDEN",
            "error": "You can't change this room"
        })))
        .mock_once()
        .mount()
        .await;

    super::add_room_to_space(
        &client,
        room_id!("!space:localhost"),
        room_id!("!child:localhost"),
    )
    .await
    .expect("the room is in the space");
}

#[async_test]
async fn test_refused_child_link_is_error() {
    use matrix_sdk::ruma::events::StateEventType;
    use wiremock::ResponseTemplate;

    let server = MatrixMockServer::new().await;
    let client = space_and_room(&server).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "errcode": "M_FORBIDDEN",
            "error": "No"
        })))
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceParent)
        .ok(matrix_sdk::ruma::owned_event_id!("$parent"))
        .never()
        .mount()
        .await;

    assert!(super::add_room_to_space(
        &client,
        room_id!("!space:localhost"),
        room_id!("!child:localhost"),
    )
    .await
    .is_err());
}

async fn holds_child(server: &MatrixMockServer, content: serde_json::Value) {
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path_regex(
            r"/state/m\.space\.child/!child:localhost",
        ))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(content))
        .mount(server.server())
        .await;
}

// Reads the homeserver's event. The store can lag a move made a moment ago.
#[async_test]
async fn test_suggest_copies_servers_and_order() {
    use matrix_sdk::ruma::events::StateEventType;

    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let f = EventFactory::new().room(space);
    let mut content = SpaceChildEventContent::new(vec![
        server_name!("a.org").to_owned(),
        server_name!("b.org").to_owned(),
    ]);
    content.order = Some(matrix_sdk::ruma::SpaceChildOrder::parse("old").expect("an order"));
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(space).add_state_event(
                f.event(content)
                    .sender(user_id!("@admin:localhost"))
                    .state_key("!child:localhost"),
            ),
        )
        .await;
    holds_child(
        &server,
        serde_json::json!({"via": ["a.org", "b.org"], "order": "x"}),
    )
    .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .for_key("!child:localhost".to_owned())
        .body_matches_partial_json(serde_json::json!({
            "via": ["a.org", "b.org"],
            "order": "x",
            "suggested": true
        }))
        .ok(matrix_sdk::ruma::owned_event_id!("$child"))
        .mock_once()
        .mount()
        .await;

    super::set_child_suggested(&room, room_id!("!child:localhost"), true)
        .await
        .expect("the mark");
}

#[async_test]
async fn test_suggested_on_removed_refused() {
    use matrix_sdk::ruma::events::StateEventType;

    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let f = EventFactory::new().room(space);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(space).add_state_event(
                f.event(SpaceChildEventContent::new(vec![
                    server_name!("a.org").to_owned()
                ]))
                .sender(user_id!("@admin:localhost"))
                .state_key("!child:localhost"),
            ),
        )
        .await;
    holds_child(&server, serde_json::json!({"via": []})).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .ok(matrix_sdk::ruma::owned_event_id!("$child"))
        .never()
        .mount()
        .await;

    assert!(matches!(
        super::set_child_suggested(&room, room_id!("!child:localhost"), true).await,
        Err(crate::matrix::RoomSettingsError::Changed)
    ));
}

#[async_test]
async fn test_suggested_on_absent_refused() {
    use matrix_sdk::ruma::events::StateEventType;

    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_room(&client, JoinedRoomBuilder::new(space))
        .await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path_regex(
            r"/state/m\.space\.child/!child:localhost",
        ))
        .respond_with(
            wiremock::ResponseTemplate::new(404)
                .set_body_json(serde_json::json!({"errcode": "M_NOT_FOUND", "error": "no state"})),
        )
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .ok(matrix_sdk::ruma::owned_event_id!("$child"))
        .never()
        .mount()
        .await;

    assert!(
        super::set_child_suggested(&room, room_id!("!child:localhost"), true)
            .await
            .is_err()
    );
}

// A room version 12 ID names no server. The join can't guess one from the ID.
#[async_test]
async fn test_child_joins_through_space_servers() {
    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let f = EventFactory::new().room(space);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(space).add_state_event(
                f.event(SpaceChildEventContent::new(vec![server_name!(
                    "remote.org"
                )
                .to_owned()]))
                    .sender(user_id!("@admin:localhost"))
                    .state_key("!child:localhost"),
            ),
        )
        .await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path_regex(r"/join/"))
        .and(|request: &wiremock::Request| {
            let url = request.url.as_str();
            matches!(
                (url.find("remote.org"), url.find("other.org")),
                (Some(own), Some(hint)) if own < hint
            )
        })
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "room_id": "!child:localhost" })),
        )
        .expect(1)
        .mount(server.server())
        .await;

    // The space's own servers go first, and the hierarchy's follow in case the own ones are down.
    let hint = [server_name!("other.org").to_owned()];
    super::join_space_child(&room, room_id!("!child:localhost"), &hint)
        .await
        .expect("the join");
}

#[async_test]
async fn test_stateless_child_joins_via_hierarchy() {
    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_room(&client, JoinedRoomBuilder::new(space))
        .await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path_regex(r"/join/"))
        .and(|request: &wiremock::Request| request.url.as_str().contains("remote.org"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "room_id": "!child:localhost" })),
        )
        .expect(1)
        .mount(server.server())
        .await;

    let hint = [server_name!("remote.org").to_owned()];
    super::join_space_child(&room, room_id!("!child:localhost"), &hint)
        .await
        .expect("the join");
}

#[async_test]
async fn test_hierarchy_orders_drops_removed() {
    let admin = user_id!("@admin:localhost");
    let (parent, alpha, zulu, removed) = (
        room_id!("!parent:localhost"),
        room_id!("!alpha:localhost"),
        room_id!("!zulu:localhost"),
        room_id!("!removed:localhost"),
    );
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let space = |id, name: &str| {
        let f = EventFactory::new().room(id).sender(admin);
        JoinedRoomBuilder::new(id)
            .add_state_event(f.create(admin, RoomVersionId::V11).with_space_type())
            .add_state_event(f.room_name(name))
    };
    let link = |content: serde_json::Value| -> SpaceChildEventContent {
        serde_json::from_value(content).expect("a child event")
    };
    let f = EventFactory::new().room(parent).sender(admin);
    server
        .sync_room(
            &client,
            space(parent, "Parent")
                .add_state_event(
                    f.event(link(serde_json::json!({ "via": ["localhost"] })))
                        .state_key(alpha.as_str()),
                )
                .add_state_event(
                    f.event(link(
                        serde_json::json!({ "via": ["localhost"], "order": "a" }),
                    ))
                    .state_key(zulu.as_str()),
                )
                .add_state_event(
                    f.event(link(serde_json::json!({ "via": [] })))
                        .state_key(removed.as_str()),
                ),
        )
        .await;
    for (id, name) in [(alpha, "Alpha"), (zulu, "Zulu"), (removed, "Removed")] {
        server.sync_room(&client, space(id, name)).await;
    }

    let hierarchy = super::space_hierarchy(&client).await;

    let entry = |id: &matrix_sdk::ruma::RoomId, depth| (id.to_string(), depth);
    assert_eq!(
        hierarchy,
        vec![
            entry(parent, 0),
            entry(zulu, 1),
            entry(alpha, 1),
            entry(removed, 0)
        ]
    );
}

#[async_test]
async fn test_missing_child_sends_empty_event() {
    use matrix_sdk::ruma::events::StateEventType;

    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.sync_joined_room(&client, space).await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .for_key("!child:localhost".to_owned())
        .body_matches_partial_json(serde_json::json!({}))
        .ok(matrix_sdk::ruma::owned_event_id!("$gone"))
        .mock_once()
        .mount()
        .await;

    super::remove_room_from_space(&client, space, room_id!("!child:localhost"))
        .await
        .expect("the removal");
    let sent = server
        .server()
        .received_requests()
        .await
        .unwrap_or_default();
    let child = sent
        .iter()
        .find(|request| request.method.as_str() == "PUT")
        .expect("the child event went out");
    assert_eq!(child.body, b"{}", "empty event removes child");
}

#[async_test]
async fn test_add_resends_canonical_flag() {
    use matrix_sdk::ruma::events::StateEventType;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let server = MatrixMockServer::new().await;
    let client = space_and_room(&server).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.space\.parent/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "via": ["old.org"],
            "canonical": true
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .ok(matrix_sdk::ruma::owned_event_id!("$child"))
        .mount()
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceParent)
        .body_matches_partial_json(serde_json::json!({"canonical": true}))
        .ok(matrix_sdk::ruma::owned_event_id!("$parent"))
        .mock_once()
        .mount()
        .await;

    super::add_room_to_space(
        &client,
        room_id!("!space:localhost"),
        room_id!("!child:localhost"),
    )
    .await
    .expect("the room is in the space");
}

async fn own_space(
    server: &MatrixMockServer,
    client: &matrix_sdk::Client,
    id: &matrix_sdk::ruma::RoomId,
    children: &[&matrix_sdk::ruma::RoomId],
) {
    let own = client.user_id().expect("signed in").to_owned();
    let f = EventFactory::new().room(id).sender(&own);
    let mut room = JoinedRoomBuilder::new(id)
        .add_state_event(f.create(&own, RoomVersionId::V11).with_space_type());
    for child in children {
        let via = SpaceChildEventContent::new(vec![server_name!("localhost").to_owned()]);
        room = room.add_state_event(f.event(via).state_key(child.as_str()));
    }
    server.sync_room(client, room).await;
}

#[async_test]
async fn test_picker_excludes_self_and_cycles() {
    let (top, sub, other) = (
        room_id!("!top:localhost"),
        room_id!("!sub:localhost"),
        room_id!("!other:localhost"),
    );
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    own_space(&server, &client, top, &[sub]).await;
    own_space(&server, &client, sub, &[]).await;
    own_space(&server, &client, other, &[]).await;
    let ids = |list: Vec<(String, String)>| -> Vec<String> {
        let mut ids: Vec<String> = list.into_iter().map(|(id, _)| id).collect();
        ids.sort();
        ids
    };

    let sub_room = client.get_room(sub).expect("sub");
    assert_eq!(
        ids(super::spaces_that_can_take(&sub_room).await),
        vec!["!other:localhost"],
        "top and sub excluded"
    );
    let top_room = client.get_room(top).expect("top");
    assert_eq!(
        ids(super::spaces_that_can_take(&top_room).await),
        vec!["!other:localhost"],
        "sub is under top"
    );
    assert_eq!(
        super::ancestor_ids(&sub_room).await,
        std::collections::HashSet::from(["!top:localhost".to_owned()])
    );
}

#[async_test]
async fn test_upgrade_copies_order_and_suggested() {
    use matrix_sdk::ruma::events::StateEventType;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let (space, old, new) = (
        room_id!("!space:localhost"),
        room_id!("!old:localhost"),
        room_id!("!new:localhost"),
    );
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    own_space(&server, &client, space, &[old]).await;
    server.sync_joined_room(&client, new).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.space\.child/(!|%21)old"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "via": ["localhost"], "order": "m", "suggested": true
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .for_type(StateEventType::SpaceChild)
        .for_key(new.to_string())
        .body_matches_partial_json(serde_json::json!({"order": "m", "suggested": true}))
        .ok(matrix_sdk::ruma::owned_event_id!("$new"))
        .mock_once()
        .mount()
        .await;
    server
        .mock_room_send_state()
        .ok(matrix_sdk::ruma::owned_event_id!("$other"))
        .mount()
        .await;

    let space_room = client.get_room(space).expect("space");
    super::parents::move_child(&client, &space_room, old, new).await;
}

#[async_test]
async fn test_child_summary_has_space_servers() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};
    let space = room_id!("!space:localhost");
    let server = MatrixMockServer::new().await;
    let room = crate::test_support::mock_joined_room(&server, space).await;
    let mut page = hierarchy_page(&[space.as_str(), "!a:remote.org"], None);
    page["rooms"][0]["room_type"] = "m.space".into();
    page["rooms"][0]["children_state"] = serde_json::json!([{
        "type": "m.space.child", "state_key": "!a:remote.org", "sender": "@alice:localhost",
        "origin_server_ts": 1, "content": {"via": ["remote.org"]}
    }]);
    Mock::given(method("GET"))
        .and(path_regex(r"/hierarchy$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(page))
        .mount(server.server())
        .await;

    let overview = overview(&room, super::HIERARCHY_PAGES)
        .await
        .expect("an overview");

    let via: Vec<String> = overview.summaries["!a:remote.org"]
        .via
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(via, ["remote.org"]);
}

#[async_test]
async fn test_unreadable_old_child_sends_nothing() {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let (space, old, new) = (
        room_id!("!space:localhost"),
        room_id!("!old:localhost"),
        room_id!("!new:localhost"),
    );
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    own_space(&server, &client, space, &[old]).await;
    server.sync_joined_room(&client, new).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/state/m\.space\.child/"))
        .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
            "errcode": "M_FORBIDDEN", "error": "no"
        })))
        .mount(server.server())
        .await;
    server
        .mock_room_send_state()
        .ok(matrix_sdk::ruma::owned_event_id!("$never"))
        .never()
        .mount()
        .await;

    let space_room = client.get_room(space).expect("space");
    super::parents::move_child(&client, &space_room, old, new).await;
}

#[async_test]
async fn test_removal_waits_for_store_exit() {
    let (space, child) = (room_id!("!space:localhost"), room_id!("!child:localhost"));
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    own_space(&server, &client, space, &[child]).await;
    let room = client.get_room(space).expect("the space");
    let updates = room.subscribe_to_updates();
    let echo = async {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let own = client.user_id().expect("signed in").to_owned();
        let removed: matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncStateEvent> =
            matrix_sdk::ruma::serde::Raw::new(&serde_json::json!({
                "type": "m.space.child", "state_key": child.as_str(), "sender": own,
                "event_id": "$gone", "origin_server_ts": 2, "content": {}
            }))
            .expect("an event")
            .cast_unchecked();
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(space).add_state_event(removed),
            )
            .await;
    };
    let started = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(5);
    tokio::join!(
        super::until_echo(updates, limit, || async {
            super::child_ids(&room).await.contains(child.as_str())
        }),
        echo
    );
    assert!(started.elapsed() < limit, "ended at echo");
    assert!(!super::child_ids(&room).await.contains(child.as_str()));
}

// The full descendant list still holds the direct message.
#[async_test]
async fn test_bulk_actions_skip_direct_messages() {
    let (space, dm, group) = (
        room_id!("!space:localhost"),
        room_id!("!dm:localhost"),
        room_id!("!group:localhost"),
    );
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let f = EventFactory::new()
        .room(space)
        .sender(user_id!("@admin:localhost"));
    let child = |id: &matrix_sdk::ruma::RoomId| {
        f.event(SpaceChildEventContent::new(vec![
            server_name!("localhost").to_owned()
        ]))
        .state_key(id.as_str())
    };
    let space_room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(space)
                .add_state_event(child(dm))
                .add_state_event(child(group)),
        )
        .await;
    server.sync_joined_room(&client, dm).await;
    server.sync_joined_room(&client, group).await;
    server
        .mock_sync()
        .ok_and_run(&client, |builder| {
            builder.add_global_account_data(
                EventFactory::new()
                    .sender(user_id!("@me:localhost"))
                    .direct()
                    .add_user(user_id!("@bob:localhost"), dm),
            );
        })
        .await;

    let bulk = super::bulk_room_ids(&space_room).await;
    assert_eq!(bulk, [group.to_string()].into_iter().collect());
    let leave: Vec<String> = super::joined_children_elsewhere(&space_room)
        .await
        .into_iter()
        .map(|(room, _)| room.room_id().to_string())
        .collect();
    assert_eq!(leave, [group.to_string()]);
    let all = super::descendant_ids(&space_room).await;
    assert!(all.contains(dm.as_str()));
    let (managed, not_in) = super::joined_rooms(&client, &all);
    let managed: Vec<String> = managed.iter().map(|r| r.room_id().to_string()).collect();
    assert_eq!((managed, not_in), (vec![group.to_string()], 0));

    // A direct message the user left isn't a room to join either.
    server
        .sync_room(&client, matrix_sdk_test::LeftRoomBuilder::new(dm))
        .await;
    let (managed, not_in) = super::joined_rooms(&client, &all);
    assert_eq!((managed.len(), not_in), (1, 0));
}

#[async_test]
async fn test_leave_space_lists_by_name() {
    let admin = user_id!("@admin:localhost");
    let space = room_id!("!space:localhost");
    let names = [
        (room_id!("!a:localhost"), "zulu"),
        (room_id!("!b:localhost"), "Alpha"),
        (room_id!("!c:localhost"), "mike"),
    ];
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let f = EventFactory::new().room(space).sender(admin);
    let mut builder = JoinedRoomBuilder::new(space);
    for (id, _) in names {
        builder = builder.add_state_event(
            f.event(SpaceChildEventContent::new(vec![
                server_name!("localhost").to_owned()
            ]))
            .state_key(id.as_str()),
        );
    }
    let space_room = server.sync_room(&client, builder).await;
    for (id, name) in names {
        let f = EventFactory::new().room(id).sender(admin);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id).add_state_event(f.room_name(name)),
            )
            .await;
    }
    let order: Vec<String> = super::joined_children_elsewhere(&space_room)
        .await
        .into_iter()
        .map(|(room, _)| crate::matrix::room_label(&room))
        .collect();
    assert_eq!(order, ["Alpha", "mike", "zulu"]);
}
