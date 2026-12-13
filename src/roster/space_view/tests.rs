use super::*;

#[test]
fn long_description_offers_more() {
    assert!(!topic_is_long("A friendly place."));
    assert!(topic_is_long(&"word ".repeat(60)));
    assert!(topic_is_long("one\ntwo\nthree\nfour\nfive"));
    assert!(!topic_is_long("one\ntwo\nthree\nfour"));
}

#[test]
fn description_expands_and_collapses() {
    skip_without_gtk!();
    let view = SpaceView::default();
    let imp = view.imp();
    imp.topic_label.set_lines(TOPIC_LINES);
    view.toggle_topic();
    assert_eq!(imp.topic_label.lines(), -1);
    assert_eq!(imp.topic_more_button.label().as_deref(), Some("Show Less"));
    view.toggle_topic();
    assert_eq!(imp.topic_label.lines(), TOPIC_LINES);
    assert_eq!(imp.topic_more_button.label().as_deref(), Some("Show More"));
}

#[test]
fn new_space_clears_previous_permissions() {
    skip_without_gtk!();
    let view = SpaceView::default();
    let imp = view.imp();
    imp.can_manage.set(true);
    view.offer_management(true);
    view.offer_an_invite(true);
    let next = crate::test_support::room_object("!b:example.org", "B");
    view.set_space(&next);
    assert!(!imp.can_manage.get());
    assert!(!imp.manage_rooms_bar.is_visible());
    assert!(!imp.invite_button.is_visible());
    assert!(imp.children.borrow().is_none());
    // An avatar that arrives after the page shows.
    let texture = gtk::gdk::MemoryTexture::new(
        1,
        1,
        gtk::gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_static(&[0, 0, 0, 255]),
        4,
    );
    next.set_avatar(Some(texture.upcast::<gtk::gdk::Paintable>()));
    assert!(imp.space_avatar.custom_image().is_some());
}

fn rows_of(list: &gtk::ListBox) -> Vec<adw::ActionRow> {
    let loading = gettextrs::gettext("Loading…");
    let children = list.observe_children();
    crate::support::list_model::items::<adw::ActionRow>(&children)
        .filter(|row| row.title() != loading)
        .collect()
}

fn joined_rows(view: &SpaceView) -> usize {
    rows_of(&view.imp().rooms_list).len()
}

fn a_space_that_fails() -> (
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    crate::models::RoomObject,
) {
    let (server, space) =
        glib::MainContext::new().block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let space = matrix_sdk::ruma::room_id!("!space:localhost");
            let room = server.sync_joined_room(&client, space).await;
            server.mock_get_hierarchy().error500().mount().await;
            (server, room)
        }));
    (server, crate::models::RoomObject::new(&space))
}

#[test]
fn failed_space_load_offers_retry() {
    skip_without_gtk!();
    let (_server, space) = a_space_that_fails();
    let view = SpaceView::default();
    view.set_space(&space);
    assert!(crate::test_support::pump_until(|| joined_rows(&view) > 0));
    let rows = rows_of(&view.imp().rooms_list);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].title(),
        glib::markup_escape_text("Couldn't Load This Part of the Space")
    );
    assert!(!view.imp().empty_label.is_visible());
}

fn a_slow_space() -> (
    matrix_sdk::test_utils::mocks::MatrixMockServer,
    crate::models::RoomObject,
) {
    use matrix_sdk::ruma::events::space::child::SpaceChildEventContent;
    use matrix_sdk::ruma::{room_id, server_name, user_id, RoomVersionId};
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;

    let (server, space) =
        glib::MainContext::new().block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let (space, child) = (room_id!("!space:localhost"), room_id!("!child:localhost"));
            let admin = user_id!("@admin:localhost");
            server.sync_joined_room(&client, child).await;
            let f = EventFactory::new().room(space).sender(admin);
            let link = SpaceChildEventContent::new(vec![server_name!("localhost").to_owned()]);
            let room = server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(space)
                        .add_state_event(f.create(admin, RoomVersionId::V11))
                        .add_state_event(f.event(link).state_key(child.as_str())),
                )
                .await;
            wiremock::Mock::given(wiremock::matchers::method("GET"))
                .and(wiremock::matchers::path_regex(r"/hierarchy"))
                .respond_with(
                    wiremock::ResponseTemplate::new(200)
                        .set_body_json(serde_json::json!({ "rooms": [] }))
                        .set_delay(std::time::Duration::from_millis(150)),
                )
                .mount(server.server())
                .await;
            (server, room)
        }));
    (server, crate::models::RoomObject::new(&space))
}

// With no space nothing is asked. The flag stays down and a later open with a space loads.
#[test]
fn space_people_load_first_open() {
    skip_without_gtk!();
    let empty = SpaceView::default();
    empty.show_members();
    assert!(!empty.imp().members_requested.get(), "no space, no request");
    let (_server, space) = a_slow_space();
    let view = SpaceView::default();
    view.set_space(&space);
    view.show_members();
    assert!(view.imp().members_requested.get());
    view.show_members();
    assert!(view.imp().members_requested.get());
}

#[test]
fn two_loads_render_space_once() {
    skip_without_gtk!();
    let (_server, space) = a_slow_space();
    let once = SpaceView::default();
    once.set_space(&space);
    assert!(crate::test_support::pump_until(|| joined_rows(&once) > 0));
    let twice = SpaceView::default();
    twice.set_space(&space);
    twice.set_space(&space);
    assert!(crate::test_support::pump_until(|| joined_rows(&twice) > 0));
    // The older load arrives first. Wait past the second one too.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(400);
    while std::time::Instant::now() < deadline {
        crate::test_support::pump();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(joined_rows(&twice), joined_rows(&once));
}

fn facts(can_ban: bool) -> crate::domain::space_manage::RoomFacts {
    use crate::domain::space_manage::Mark;
    crate::domain::space_manage::RoomFacts {
        id: "!dice".to_owned(),
        name: "Dice Rollers".to_owned(),
        member_total: 2,
        join: crate::domain::directory::JoinRule::Public,
        encrypted: Some(false),
        version: Some("11".to_owned()),
        can_ban,
        members_read: true,
        outranks: std::collections::BTreeSet::default(),
        marks: [
            (
                "@spam:example.org".to_owned(),
                ("spamcat".to_owned(), Mark::Member),
            ),
            (
                "@alice:example.org".to_owned(),
                ("Ana".to_owned(), Mark::Power),
            ),
        ]
        .into_iter()
        .collect(),
        bans: Vec::new(),
    }
}

#[test]
fn manage_for_moderator_then_hides() {
    skip_without_gtk!();
    let view = SpaceView::default();
    let imp = view.imp();
    assert!(!imp.manage_page.is_visible());
    let check = crate::domain::space_manage::Check {
        user: "@spam:example.org".to_owned(),
        name: "spamcat".to_owned(),
        why: crate::domain::space_manage::Why::OnList {
            list: "Community Bans".to_owned(),
            member: vec!["Dice Rollers".to_owned()],
        },
    };
    view.take_manage(manage_tab::ManageData {
        rooms: vec![facts(true)],
        checks: vec![check],
        not_in: 3,
        ids: std::collections::HashSet::new(),
        joined: std::collections::HashSet::new(),
        full: true,
    });
    assert!(imp.manage_page.is_visible());
    assert_eq!(imp.manage_page.badge_number(), 1);
    assert!(imp
        .checked_label
        .label()
        .starts_with("Checked 1 of 4 rooms."));
    imp.sections.set_visible_child_name("manage");
    view.take_manage(manage_tab::ManageData {
        rooms: vec![facts(false)],
        checks: Vec::new(),
        not_in: 0,
        ids: std::collections::HashSet::new(),
        joined: std::collections::HashSet::new(),
        full: true,
    });
    assert!(!imp.manage_page.is_visible());
    assert_eq!(imp.sections.visible_child_name().as_deref(), Some("home"));
}

#[test]
fn user_detail_opens_back_returns() {
    skip_without_gtk!();
    let view = SpaceView::default();
    view.take_manage(manage_tab::ManageData {
        rooms: vec![facts(true)],
        checks: Vec::new(),
        not_in: 0,
        ids: std::collections::HashSet::new(),
        joined: std::collections::HashSet::new(),
        full: true,
    });
    view.show_user("@spam:example.org");
    let imp = view.imp();
    assert_eq!(
        imp.manage_stack.visible_child_name().as_deref(),
        Some("detail")
    );
    imp.detail_back.emit_clicked();
    assert_eq!(
        imp.manage_stack.visible_child_name().as_deref(),
        Some("overview")
    );
}

#[test]
fn root_path_hidden_sub_visible() {
    skip_without_gtk!();
    let view = SpaceView::default();
    let space = crate::test_support::room_object("!minis:example.org", "Minis");
    view.show_space(&space, Vec::new());
    assert!(!view.imp().path_bar.is_visible());
    view.show_space(
        &space,
        vec![
            ("!games:example.org".to_owned(), "Games".to_owned()),
            ("!tabletop:example.org".to_owned(), "Tabletop".to_owned()),
        ],
    );
    assert!(view.imp().path_bar.is_visible());
}

#[test]
fn failed_overview_leaves_people_list() {
    skip_without_gtk!();
    let (_server, space) = a_slow_space();
    let view = SpaceView::default();
    view.set_space(&space);
    let imp = view.imp();
    imp.member_list.remove_all();
    imp.member_list.append(&gtk::Label::new(Some("loaded")));
    imp.members_requested.set(true);
    let sdk_room = space.room().expect("a space with a room");
    view.take_overview(
        &space,
        &sdk_room,
        Err("no hierarchy".to_owned()),
        std::collections::HashSet::new(),
    );
    let first = imp.member_list.row_at_index(0).expect("the people stay");
    assert!(first.child().and_downcast::<gtk::Label>().is_some());
    assert!(imp.members_requested.get(), "members requested once");
}

#[test]
fn failed_overview_loads_people() {
    skip_without_gtk!();
    let (_server, space) = a_slow_space();
    let view = SpaceView::default();
    view.set_space(&space);
    let imp = view.imp();
    imp.sections.set_visible_child_name("people");
    imp.members_requested.set(false);
    let sdk_room = space.room().expect("a space with a room");
    view.take_overview(
        &space,
        &sdk_room,
        Err("no hierarchy".to_owned()),
        std::collections::HashSet::new(),
    );
    assert!(imp.members_requested.get());
}
