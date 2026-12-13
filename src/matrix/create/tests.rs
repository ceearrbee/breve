use matrix_sdk::ruma::events::room::join_rules::JoinRule;
use matrix_sdk::ruma::owned_room_id;

use super::{
    both, is_valid_alias_localpart, join_rule_for, local_part, must_leave_first, suggested_alias,
    with_exact, NewRoom, UserSearchResult,
};

#[test]
fn name_has_no_hidden_chars() {
    assert_eq!(super::directory_name(Some("B\u{202E}o\nx")), "Box");
    assert_eq!(super::directory_name(None), "");
}

// `exact` blocks until `directory` runs, so awaiting them in turn would hang.
#[test]
fn directory_and_profile_asked_together() {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let exact = async move {
        rx.await.ok();
        "exact"
    };
    let directory = async move {
        tx.send(()).ok();
        "directory"
    };
    let out = glib::MainContext::new().block_on(both(exact, directory));
    assert_eq!(out, ("exact", "directory"));
}

#[test]
fn joined_room_left_before_forget() {
    use matrix_sdk::RoomState;
    assert!(must_leave_first(RoomState::Joined));
    assert!(must_leave_first(RoomState::Invited));
    assert!(must_leave_first(RoomState::Knocked));
    assert!(!must_leave_first(RoomState::Left));
    assert!(!must_leave_first(RoomState::Banned));
}

fn user(id: &str, name: &str) -> UserSearchResult {
    UserSearchResult {
        user_id: id.to_owned(),
        display_name: name.to_owned(),
    }
}

#[test]
fn exact_id_added_when_unlisted() {
    let people = with_exact(Some(user("@alice:example.org", "")), Vec::new());
    assert_eq!(people, vec![user("@alice:example.org", "")]);
}

#[test]
fn exact_id_first_and_unique() {
    let people = with_exact(
        Some(user("@alice:example.org", "")),
        vec![
            user("@alice2:example.org", "Alice 2"),
            user("@alice:example.org", "Alice"),
        ],
    );
    assert_eq!(
        people,
        vec![
            user("@alice:example.org", "Alice"),
            user("@alice2:example.org", "Alice 2"),
        ]
    );
}

#[test]
fn profile_name_beats_directory() {
    let people = with_exact(
        Some(user("@alice:example.org", "Alice P.")),
        vec![user("@alice:example.org", "Alice")],
    );
    assert_eq!(people, vec![user("@alice:example.org", "Alice P.")]);
}

#[test]
fn no_exact_id_order_unchanged() {
    let found = vec![
        user("@bob:example.org", "Bob"),
        user("@alice:example.org", "Alice"),
    ];
    assert_eq!(with_exact(None, found.clone()), found);
}

// Public rooms and rooms with no space take the preset rule.
#[test]
fn private_space_room_admits_members() {
    let mut room = NewRoom {
        space: Some(owned_room_id!("!space:example.org")),
        space_members_join: true,
        ..NewRoom::default()
    };
    let rule = join_rule_for(&room).expect("a restricted rule");
    assert!(matches!(rule.join_rule, JoinRule::Restricted(_)));

    room.public = true;
    assert!(join_rule_for(&room).is_none());
    room.public = false;
    room.space_members_join = false;
    assert!(join_rule_for(&room).is_none());
    room.space_members_join = true;
    room.space = None;
    assert!(join_rule_for(&room).is_none());
}

#[test]
fn address_must_be_local_part() {
    assert!(is_valid_alias_localpart(""), "no address is valid");
    assert!(is_valid_alias_localpart("team"));
    assert!(is_valid_alias_localpart("#team-2_b.c"));
    assert!(!is_valid_alias_localpart("my team"));
    assert!(!is_valid_alias_localpart("team:example.org"));
    assert!(!is_valid_alias_localpart("te#am"));
    assert_eq!(local_part("  #team "), Some("team".to_owned()));
    assert_eq!(local_part(" # "), None);
}

#[test]
fn name_suggests_address() {
    assert_eq!(suggested_alias("Book Club"), "book-club");
    assert_eq!(suggested_alias("  Rust -- Users! "), "rust-users");
    assert_eq!(suggested_alias("Café Ü"), "café-ü");
    assert_eq!(suggested_alias("!!!"), "");
    assert!(is_valid_alias_localpart(&suggested_alias("a: b # c")));
}

mod homeserver {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::super::{create_room, create_space, CreateError, NewRoom};

    fn create_answers(body: fn(&serde_json::Value) -> bool) -> Mock {
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/createRoom"))
            .and(move |request: &wiremock::Request| body(&request.body_json().unwrap_or_default()))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "room_id": "!room:example.org" })),
            )
            .expect(1)
    }

    async fn versions(server: &MatrixMockServer, default: &str, available: &[&str]) {
        let available: serde_json::Map<String, serde_json::Value> = available
            .iter()
            .map(|v| ((*v).to_owned(), serde_json::json!("stable")))
            .collect();
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/capabilities"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "capabilities": {
                    "m.room_versions": { "default": default, "available": available }
                }
            })))
            .mount(server.server())
            .await;
    }

    fn space_room() -> NewRoom {
        NewRoom {
            name: "Team".to_owned(),
            space: Some(matrix_sdk::ruma::owned_room_id!("!space:example.org")),
            space_members_join: true,
            ..NewRoom::default()
        }
    }

    fn has_restricted_rule(body: &serde_json::Value) -> bool {
        body["initial_state"].as_array().is_some_and(|state| {
            state.iter().any(|event| {
                event["type"] == "m.room.join_rules"
                    && event["content"]["join_rule"] == "restricted"
            })
        })
    }

    async fn create_body(server: &MatrixMockServer, room: &NewRoom) -> serde_json::Value {
        let client = server.client_builder().build().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/createRoom"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "room_id": "!room:example.org" })),
            )
            .mount(server.server())
            .await;
        let _ = create_room(&client, room).await;
        let requests = server
            .server()
            .received_requests()
            .await
            .unwrap_or_default();
        let made = requests
            .iter()
            .find(|request| request.url.path().ends_with("/createRoom"))
            .expect("a create request");
        made.body_json().expect("json")
    }

    #[tokio::test]
    async fn old_default_upgrades_for_rule() {
        let server = MatrixMockServer::new().await;
        versions(&server, "6", &["6", "9", "10"]).await;
        let body = create_body(&server, &space_room()).await;
        assert_eq!(body["room_version"], "9");
        assert!(has_restricted_rule(&body));
    }

    #[tokio::test]
    async fn unstable_version_never_asked() {
        let server = MatrixMockServer::new().await;
        Mock::given(method("GET"))
            .and(path("/_matrix/client/v3/capabilities"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "capabilities": { "m.room_versions": {
                    "default": "6",
                    "available": { "6": "stable", "8": "unstable", "10": "stable" }
                }}
            })))
            .mount(server.server())
            .await;
        let body = create_body(&server, &space_room()).await;
        assert_eq!(body["room_version"], "10");
    }

    #[tokio::test]
    async fn new_default_version_is_kept() {
        let server = MatrixMockServer::new().await;
        versions(&server, "10", &["6", "10"]).await;
        let body = create_body(&server, &space_room()).await;
        assert!(body.get("room_version").is_none());
        assert!(has_restricted_rule(&body));
    }

    #[tokio::test]
    async fn no_version_invite_only() {
        let server = MatrixMockServer::new().await;
        versions(&server, "6", &["5", "6"]).await;
        let body = create_body(&server, &space_room()).await;
        assert!(!has_restricted_rule(&body));
    }

    #[tokio::test]
    async fn public_space_created_with_alias() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        create_answers(|body| {
            body["visibility"] == "public"
                && body["power_level_content_override"]["events_default"] == 100
                && body["preset"] == "public_chat"
                && body["room_alias_name"] == "team"
                && body["creation_content"]["type"] == "m.space"
        })
        .mount(server.server())
        .await;
        create_space(&client, "Team", "", true, "#team")
            .await
            .expect("created");
    }

    #[tokio::test]
    async fn private_space_takes_no_address() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        create_answers(|body| {
            body["visibility"] != "public" && body.get("room_alias_name").is_none()
        })
        .mount(server.server())
        .await;
        create_space(&client, "Team", "", false, "team")
            .await
            .expect("created");
    }

    #[tokio::test]
    async fn space_address_in_use() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/createRoom"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "errcode": "M_ROOM_IN_USE",
                "error": "Room alias already taken",
            })))
            .mount(server.server())
            .await;
        let result = create_space(&client, "Team", "", true, "team").await;
        assert!(
            matches!(result, Err(CreateError::AddressTaken)),
            "{result:?}"
        );
    }

    fn team() -> NewRoom {
        NewRoom {
            name: "Team".to_owned(),
            alias_localpart: "team".to_owned(),
            ..NewRoom::default()
        }
    }

    #[tokio::test]
    async fn room_address_in_use() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/createRoom"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "errcode": "M_ROOM_IN_USE",
                "error": "Room alias already taken",
            })))
            .mount(server.server())
            .await;
        let result = create_room(&client, &team()).await;
        assert!(
            matches!(result, Err(CreateError::AddressTaken)),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn address_picture_ride_request() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_authenticated_media_config()
            .ok(matrix_sdk::ruma::uint!(10_000_000))
            .mount()
            .await;
        server
            .mock_upload()
            .ok(matrix_sdk::ruma::mxc_uri!("mxc://example.org/avatar"))
            .mock_once()
            .mount()
            .await;
        Mock::given(method("POST"))
            .and(path("/_matrix/client/v3/createRoom"))
            .and(|request: &wiremock::Request| {
                let body: serde_json::Value = request.body_json().unwrap_or_default();
                let avatar = body["initial_state"].as_array().is_some_and(|state| {
                    state.iter().any(|event| {
                        event["type"] == "m.room.avatar"
                            && event["content"]["url"] == "mxc://example.org/avatar"
                    })
                });
                body["room_alias_name"] == "team" && avatar
            })
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "room_id": "!room:example.org" })),
            )
            .expect(1)
            .mount(server.server())
            .await;
        let png = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 2, 2)
            .expect("a pixbuf")
            .save_to_bufferv("png", &[])
            .expect("a PNG");
        let room = NewRoom {
            avatar_file: Some((png, "image/png".to_owned())),
            ..team()
        };
        let created = create_room(&client, &room).await.expect("created");
        assert_eq!(created.room_id().as_str(), "!room:example.org");
    }

    #[tokio::test]
    async fn unknown_picture_type_no_room() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room = NewRoom {
            avatar_file: Some((vec![1, 2, 3], "not a type".to_owned())),
            ..team()
        };
        let result = create_room(&client, &room).await;
        assert!(matches!(result, Err(CreateError::Mime)), "{result:?}");
    }
}
