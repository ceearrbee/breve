mod label_tests {
    use super::super::back_to_room_label;

    #[test]
    fn back_label_names_room() {
        assert_eq!(back_to_room_label("Design"), "Back to Design");
        assert_eq!(back_to_room_label("   "), "Back to room");
        assert_eq!(back_to_room_label(""), "Back to room");
    }
}

mod widgets {
    use super::super::*;

    fn watched(room: &RoomObject, property: &str) -> bool {
        let id = glib::subclass::SignalId::lookup("notify", RoomObject::static_type())
            .expect("the notify signal");
        glib::signal::signal_has_handler_pending(
            room,
            id,
            Some(glib::Quark::from_str(property)),
            false,
        )
    }

    #[test]
    fn closed_tab_removes_room_handlers() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        assert!(watched(&room, "call-count"));
        assert!(watched(&room, "parent-space-id"));
        tab.shutdown();
        assert!(!watched(&room, "call-count"), "the call mark");
        assert!(!watched(&room, "parent-space-id"), "the space crumb");
    }

    #[test]
    fn leave_item_names_kind() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Ann")
            .property("is-direct", true)
            .build();
        let tab = RoomTab::new(&room);
        let menu = tab.imp().header_overflow.menu_model().expect("the menu");
        let section = menu
            .item_link(menu.n_items() - 1, gio::MENU_LINK_SECTION)
            .expect("the leave section");
        let label = section
            .item_attribute_value(0, "label", None)
            .and_then(|v| v.get::<String>());
        assert_eq!(label.as_deref(), Some("_Leave Conversation…"));
        tab.shutdown();
    }

    #[test]
    fn room_menu_seven_keyed_tools() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Apple")
            .build();
        let tab = RoomTab::new(&room);
        let menu = tab.imp().header_overflow.menu_model().expect("the menu");
        let mut items = Vec::new();
        for section in 0..menu.n_items() {
            let Some(links) = menu.item_link(section, gio::MENU_LINK_SECTION) else {
                continue;
            };
            for at in 0..links.n_items() {
                let read = |key: &str| {
                    links
                        .item_attribute_value(at, key, None)
                        .and_then(|value| value.get::<String>())
                };
                if let (Some(label), Some(action)) = (
                    read(gio::MENU_ATTRIBUTE_LABEL),
                    read(gio::MENU_ATTRIBUTE_ACTION),
                ) {
                    items.push((label, action));
                }
            }
        }
        let expected = [
            ("_Search and History", "room.search"),
            ("_Members, Threads, Pins", "room.side-panel"),
            ("_Files and Widgets", "room.files"),
            ("_Invite People…", "room.invite"),
            ("_Open Another View", "room.another-view"),
            ("_Room Settings", "room.settings"),
            ("_Leave Room…", "room.leave"),
        ];
        let got: Vec<(&str, &str)> = items
            .iter()
            .map(|(label, action)| (label.as_str(), action.as_str()))
            .collect();
        assert_eq!(got, expected);
        let mut letters: Vec<char> = items
            .iter()
            .filter_map(|(label, _)| label[label.find('_')? + 1..].chars().next())
            .map(|letter| letter.to_ascii_lowercase())
            .collect();
        assert_eq!(letters.len(), items.len());
        letters.sort_unstable();
        letters.dedup();
        assert_eq!(letters.len(), items.len());
        assert!(crate::support::menu_case::broken(&menu).is_empty());
        tab.shutdown();
    }

    #[test]
    fn panel_item_opens_last_tab() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        let imp = tab.imp();
        tab.activate_action("room.side-panel", None).ok();
        assert!(imp.side_split.shows_sidebar());
        assert_eq!(
            imp.side_stack.visible_child_name().as_deref(),
            Some("participants"),
            "the members at first"
        );
        imp.side_stack.set_visible_child_name("pins");
        tab.activate_action("room.side-panel", None).ok();
        assert!(!imp.side_split.shows_sidebar(), "second press hides");
        tab.activate_action("room.side-panel", None).ok();
        assert_eq!(
            imp.side_stack.visible_child_name().as_deref(),
            Some("pins"),
            "last tab reopens"
        );
    }

    #[test]
    fn join_changes_only_count() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        tab.set_header_topic(&member_prefix(2), "<b>plans</b>");
        let facts = |members| crate::matrix::HeaderFacts {
            topic: Some("plans".to_owned()),
            members,
            encrypted: Some(false),
            can_invite: false,
        };
        tab.apply_header_facts(&facts(5), Some(&facts(2)));
        let line = tab.imp().header_topic.label();
        assert!(line.starts_with(&member_prefix(5)), "{line}");
        assert!(line.ends_with("<b>plans</b>"), "{line}");
        tab.shutdown();
    }

    #[test]
    fn late_topic_uses_join_count() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        tab.set_header_topic(&member_prefix(2), "plans");
        let facts = |members| crate::matrix::HeaderFacts {
            topic: Some("plans".to_owned()),
            members,
            encrypted: Some(false),
            can_invite: false,
        };
        tab.apply_header_facts(&facts(5), Some(&facts(2)));
        tab.show_late_topic("<b>plans</b>");
        let line = tab.imp().header_topic.label();
        tab.shutdown();
        assert!(line.starts_with(&member_prefix(5)), "{line}");
    }

    #[test]
    fn new_topic_reaches_open_tab() {
        use matrix_sdk_test::event_factory::EventFactory;
        use matrix_sdk_test::JoinedRoomBuilder;

        skip_without_gtk!();
        let id = matrix_sdk::ruma::room_id!("!topic:localhost");
        let context = glib::MainContext::default();
        let (server, client, room) =
            context.block_on(crate::test_support::on_runtime(async move {
                let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
                let client = server.client_builder().build().await;
                let f = EventFactory::new().sender(client.user_id().expect("signed in"));
                let room = server
                    .sync_room(
                        &client,
                        JoinedRoomBuilder::new(id).add_state_event(f.room_topic("first")),
                    )
                    .await;
                (server, client, room)
            }));
        let tab = RoomTab::new(&RoomObject::new(&room));
        let shows = |words: &str| tab.imp().header_topic_full.label().contains(words);
        assert!(crate::test_support::pump_until(|| shows("first")));

        let _server = context.block_on(crate::test_support::on_runtime(async move {
            let f = EventFactory::new().sender(client.user_id().expect("signed in"));
            server
                .sync_room(
                    &client,
                    JoinedRoomBuilder::new(id).add_state_event(f.room_topic("second")),
                )
                .await;
            server
        }));
        assert!(
            crate::test_support::pump_until(|| shows("second")),
            "stale header topic"
        );
        tab.shutdown();
    }

    #[test]
    fn tab_builds_from_bare_room() {
        skip_without_gtk!();
        // A bare RoomObject has no SDK room and `open` no-ops, but the template must still load.
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();

        let tab = RoomTab::new(&room);

        assert_eq!(tab.title(), "Test Room");
        assert!(tab.imp().chat_view.get().is_ancestor(&tab));
        assert!(tab.imp().members_view.get().is_ancestor(&tab));
        assert!(tab.imp().room.borrow().is_some());
        assert!(!tab.imp().side_split.shows_sidebar());
        // `OverlaySplitView` measures an unshown sidebar, so the closed panel must be hidden.
        assert!(!tab.imp().side_bin.is_visible());

        let root_id = matrix_sdk::ruma::owned_event_id!("$root:localhost");
        assert!(!tab.is_thread());
        tab.show_thread_as_main(root_id.clone());
        assert!(tab.is_thread());
        assert!(tab.imp().main_thread_back.is_visible());
        assert!(
            tab.imp()
                .main_thread_back_content
                .label()
                .contains("Test Room"),
            "back label: {}",
            tab.imp().main_thread_back_content.label()
        );
        tab.back_to_the_room();
        assert!(!tab.is_thread());
        assert!(!tab.imp().main_thread_back.is_visible());

        tab.open_thread_panel(root_id);
        assert!(tab.imp().thread_menu.is_visible());
        assert!(tab.imp().side_split.shows_sidebar());
        assert!(
            tab.imp().side_bin.is_visible(),
            "panel visible, not just revealed"
        );
        assert_eq!(
            tab.imp().side_stack.visible_child_name().as_deref(),
            Some("thread")
        );
    }

    #[test]
    fn thread_target_opens_panel() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        assert!(tab.imp().panel_thread_root.borrow().is_none());

        let target = crate::matrix::HitTarget::of(
            "!r:example.org",
            "$reply:example.org",
            Some("no event id"),
        );
        tab.open_target(target);
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        assert!(!tab.imp().side_split.shows_sidebar());

        let target = crate::matrix::HitTarget::of(
            "!r:example.org",
            "$reply:example.org",
            Some("$root:example.org"),
        );
        tab.open_target(target);
        assert_eq!(
            tab.imp().panel_thread_root.borrow().clone(),
            Some(matrix_sdk::ruma::owned_event_id!("$root:example.org"))
        );
        assert!(tab.imp().side_split.shows_sidebar());
    }

    #[test]
    fn message_target_exits_thread() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        tab.show_thread_as_main(matrix_sdk::ruma::owned_event_id!("$root:example.org"));
        assert!(tab.is_thread());
        tab.open_target(crate::matrix::HitTarget::of(
            "!r:example.org",
            "$old:example.org",
            None,
        ));
        let thread = tab.is_thread();
        let walking = tab.imp().chat_view.walking_to();
        tab.shutdown();
        assert!(!thread);
        assert_eq!(walking.as_deref(), Some("$old:example.org"));
    }

    #[test]
    fn archive_row_walks_to_message() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let walking = |tab: &RoomTab| tab.imp().chat_view.walking_to();

        let target = crate::matrix::HitTarget::of("!r:example.org", "$old:example.org", None);
        tab.open_local_target(target);
        // A tab with no SDK room can't open a view at the message, so it walks back.
        assert_eq!(walking(&tab).as_deref(), Some("$old:example.org"));
    }

    #[test]
    fn thread_archive_row_opens_panel() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);

        let target = crate::matrix::HitTarget::of(
            "!r:example.org",
            "$reply:example.org",
            Some("$root:example.org"),
        );
        tab.open_local_target(target);
        assert_eq!(
            tab.imp().panel_thread_root.borrow().clone(),
            Some(matrix_sdk::ruma::owned_event_id!("$root:example.org"))
        );
        assert!(tab.imp().side_split.shows_sidebar());
    }

    #[test]
    fn archive_entry_routes_by_thread_root() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let entry = |event_id: &str, thread_root: Option<&str>, lone_edit: bool| {
            crate::matrix::ArchiveEntry {
                event_id: event_id.to_owned(),
                sender: "@alice:example.org".to_owned(),
                body: "words".to_owned(),
                timestamp_ms: 0,
                edited_ms: None,
                body_state: crate::matrix::BodyState::Readable,
                redaction: None,
                edit_of: None,
                group_size: 1,
                action: false,
                thread_root: thread_root.map(str::to_owned),
                lone_edit,
                kind: crate::domain::message_kind::Kind::Message,
            }
        };

        tab.open_archive_entry(&entry("$edit:example.org", None, true));
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        assert!(!tab.imp().side_split.shows_sidebar());
        assert_eq!(
            tab.imp().chat_view.walking_to().as_deref(),
            Some("$edit:example.org")
        );

        tab.open_archive_entry(&entry(
            "$reply:example.org",
            Some("$root:example.org"),
            false,
        ));
        assert_eq!(
            tab.imp().panel_thread_root.borrow().clone(),
            Some(matrix_sdk::ruma::owned_event_id!("$root:example.org"))
        );
        assert!(tab.imp().side_split.shows_sidebar());
    }

    #[test]
    fn search_hit_walks_or_opens_thread() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let hit = |thread_root: Option<&str>, lone_edit: bool| crate::matrix::SearchHit {
            room_id: "!r:example.org".to_owned(),
            event_id: "$old:example.org".to_owned(),
            thread_root: thread_root.map(str::to_owned),
            lone_edit,
            ..crate::matrix::SearchHit::default()
        };

        tab.open_hit(&hit(None, true));
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        assert_eq!(
            tab.imp().chat_view.walking_to().as_deref(),
            Some("$old:example.org")
        );

        tab.open_hit(&hit(Some("$root:example.org"), false));
        assert_eq!(
            tab.imp().panel_thread_root.borrow().clone(),
            Some(matrix_sdk::ruma::owned_event_id!("$root:example.org"))
        );
    }

    fn hit_b(thread_root: Option<&str>) -> crate::matrix::SearchHit {
        crate::matrix::SearchHit {
            room_id: "!r:example.org".to_owned(),
            event_id: "$b:example.org".to_owned(),
            thread_root: thread_root.map(str::to_owned),
            ..crate::matrix::SearchHit::default()
        }
    }

    #[test]
    fn new_open_retires_earlier_opens() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let before = crate::support::generation::start_open();
        tab.open_hit(&hit_b(None));
        assert!(!crate::support::generation::is_latest_open(before));

        let before = crate::support::generation::start_open();
        tab.open_archive_entry(&crate::matrix::ArchiveEntry {
            event_id: "$c:example.org".to_owned(),
            sender: "@alice:example.org".to_owned(),
            body: "words".to_owned(),
            timestamp_ms: 0,
            edited_ms: None,
            body_state: crate::matrix::BodyState::Readable,
            redaction: None,
            edit_of: None,
            group_size: 1,
            action: false,
            thread_root: None,
            lone_edit: false,
            kind: crate::domain::message_kind::Kind::Message,
        });
        assert!(!crate::support::generation::is_latest_open(before));
    }

    #[test]
    fn lookup_result_root_picks_view() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);

        let stamp = crate::support::generation::start_open();
        assert!(crate::application::open_found::open_found(
            &tab,
            stamp,
            "!r:example.org",
            "$edit:example.org",
            None,
            RoomTab::open_target
        ));
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        assert_eq!(
            tab.imp().chat_view.walking_to().as_deref(),
            Some("$edit:example.org")
        );

        let stamp = crate::support::generation::start_open();
        let found = Some("$root:example.org");
        assert!(crate::application::open_found::open_found(
            &tab,
            stamp,
            "!r:example.org",
            "$edit:example.org",
            found,
            RoomTab::open_target
        ));
        assert_eq!(
            tab.imp().panel_thread_root.borrow().clone(),
            Some(matrix_sdk::ruma::owned_event_id!("$root:example.org"))
        );
        assert!(tab.imp().side_split.shows_sidebar());
    }

    #[test]
    fn stale_lookup_result_opens_nothing() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let found = Some("$root:example.org");

        let slow = crate::support::generation::start_open();
        tab.open_hit(&hit_b(None));
        assert!(!crate::application::open_found::open_found(
            &tab,
            slow,
            "!r:example.org",
            "$a:example.org",
            found,
            RoomTab::open_target
        ));
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        assert!(!tab.imp().side_split.shows_sidebar());
        assert_eq!(
            tab.imp().chat_view.walking_to().as_deref(),
            Some("$b:example.org")
        );

        let first = crate::support::generation::start_open();
        let second = crate::support::generation::start_open();
        let local = RoomTab::open_local_target;
        assert!(!crate::application::open_found::open_found(
            &tab,
            first,
            "!r:example.org",
            "$a:example.org",
            found,
            local
        ));
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        assert!(crate::application::open_found::open_found(
            &tab,
            second,
            "!r:example.org",
            "$a:example.org",
            found,
            local
        ));
        assert_eq!(
            tab.imp().panel_thread_root.borrow().clone(),
            Some(matrix_sdk::ruma::owned_event_id!("$root:example.org"))
        );
    }

    #[test]
    fn lookup_after_open_opens_nothing() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let (send, lookup, ended) = crate::test_support::held_lookup();
        let slow = crate::support::generation::start_open();
        tab.open_after_lookup(
            slow,
            "!r:example.org",
            "$a:example.org",
            lookup,
            RoomTab::open_target,
        );
        tab.open_hit(&hit_b(None));

        assert!(send.send(Some("$root:example.org".to_owned())).is_ok());
        assert!(crate::test_support::pump_until(|| ended.get()));
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        assert!(!tab.imp().side_split.shows_sidebar());
        assert_eq!(
            tab.imp().chat_view.walking_to().as_deref(),
            Some("$b:example.org")
        );
        tab.shutdown();
    }

    #[test]
    fn lookup_opens_its_thread() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let (send, lookup, ended) = crate::test_support::held_lookup();
        let stamp = crate::support::generation::start_open();
        tab.open_after_lookup(
            stamp,
            "!r:example.org",
            "$a:example.org",
            lookup,
            RoomTab::open_target,
        );
        assert!(tab.imp().panel_thread_root.borrow().is_none());

        assert!(send.send(Some("$root:example.org".to_owned())).is_ok());
        assert!(crate::test_support::pump_until(|| ended.get()));
        assert_eq!(
            tab.imp().panel_thread_root.borrow().clone(),
            Some(matrix_sdk::ruma::owned_event_id!("$root:example.org"))
        );
        assert!(tab.imp().side_split.shows_sidebar());
        tab.shutdown();
    }

    #[test]
    fn file_actions_supersede_lookup_unless_invalid() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let target = crate::room_files::FileTarget {
            event_id: "$file:example.org".to_owned(),
            sender: "@alice:example.org".to_owned(),
            body: "file.png".to_owned(),
        };
        for action in [
            crate::room_files::FileAction::Jump,
            crate::room_files::FileAction::Thread,
        ] {
            let before = crate::support::generation::start_open();
            tab.apply_file_action(action, &target);
            assert!(!crate::support::generation::is_latest_open(before));
        }
        // A thread root that is no event ID opens nothing and retires nothing.
        let bad = crate::room_files::FileTarget {
            event_id: "not an id".to_owned(),
            ..target
        };
        let before = crate::support::generation::start_open();
        tab.apply_file_action(crate::room_files::FileAction::Thread, &bad);
        assert!(crate::support::generation::is_latest_open(before));
        tab.shutdown();
    }

    #[test]
    fn log_thread_handler_starts_new_open() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let cell = &tab.imp().chat_view.imp().on_open_thread;
        let handler = cell.take().expect("the tab installs a thread handler");
        let before = crate::support::generation::start_open();
        handler(matrix_sdk::ruma::owned_event_id!("$root:example.org"));
        cell.replace(Some(handler));
        assert!(!crate::support::generation::is_latest_open(before));
        tab.shutdown();
    }

    #[test]
    fn thread_list_open_cancels_lookup() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let handler = tab
            .imp()
            .thread_list_view
            .imp()
            .on_open_thread
            .borrow()
            .clone()
            .expect("the tab installs a thread handler");
        let before = crate::support::generation::start_open();
        handler(matrix_sdk::ruma::owned_event_id!("$root:example.org"));
        assert!(!crate::support::generation::is_latest_open(before));
        tab.shutdown();
    }

    #[test]
    fn hidden_participants_load_nothing() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();

        let tab = RoomTab::new(&room);
        assert!(!tab.imp().members_loaded.get());

        tab.imp().panel_toggle.emit_clicked();
        assert!(tab.imp().members_loaded.get());
        assert!(tab.imp().side_split.shows_sidebar());
        assert_eq!(
            tab.imp().side_stack.visible_child_name().as_deref(),
            Some("participants")
        );

        tab.imp().side_stack.set_visible_child_name("thread");
        tab.imp().side_stack.set_visible_child_name("participants");
        tab.ensure_members_loaded();
        assert!(tab.imp().members_loaded.get());
    }

    #[test]
    fn panel_toggle_opens_and_closes() {
        skip_without_gtk!();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        let tab = RoomTab::new(&room);
        let imp = tab.imp();
        assert!(!imp.panel_toggle.is_active());

        imp.panel_toggle.emit_clicked();
        assert!(imp.side_split.shows_sidebar());
        assert_eq!(
            imp.side_stack.visible_child_name().as_deref(),
            Some("participants")
        );
        assert!(imp.panel_toggle.is_active());

        imp.side_stack.set_visible_child_name("thread");
        assert!(imp.panel_toggle.is_active(), "down on any page");

        imp.panel_toggle.emit_clicked();
        assert!(!imp.side_split.shows_sidebar(), "second press closes");
        assert!(!imp.panel_toggle.is_active());

        tab.open_threads_panel();
        assert!(imp.panel_toggle.is_active());
    }

    #[test]
    fn header_menus_reach_all_tools() {
        use gtk::prelude::*;

        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        for name in [
            "side-panel",
            "search",
            "another-view",
            "members",
            "threads",
            "widgets",
            "files",
            "pinned",
            "jump-date",
            "archive",
            "settings",
            "leave",
        ] {
            assert!(
                tab.imp()
                    .header_overflow
                    .activate_action(&format!("room.{name}"), None)
                    .is_ok(),
                "room.{name} unreachable"
            );
        }
    }
}

mod zoom_menu;

mod priority_menu {
    use super::super::*;

    fn state(tab: &RoomTab, name: &str) -> Option<bool> {
        tab.imp()
            .room_actions
            .get()?
            .action_state(name)?
            .get::<bool>()
    }

    #[test]
    fn room_menu_shows_room_tags() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        room.set_is_favourite(true);
        tab.follow_priority(&room);
        assert_eq!(state(&tab, "favourite"), Some(true));
        assert_eq!(state(&tab, "low-priority"), Some(false));

        room.set_is_favourite(false);
        room.set_is_low_priority(true);
        assert_eq!(state(&tab, "favourite"), Some(false));
        assert_eq!(state(&tab, "low-priority"), Some(true));
    }

    #[test]
    fn favourite_without_sdk_room_is_noop() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        let room: RoomObject = glib::Object::builder()
            .property("display-name", "Test Room")
            .build();
        tab.imp().room.replace(Some(room.clone()));
        tab.follow_priority(&room);
        tab.activate_action("room.favourite", None).ok();
        assert_eq!(state(&tab, "favourite"), Some(false));
    }
}

mod composer_focus {
    use super::super::*;

    #[test]
    fn thread_open_focuses_thread_composer() {
        skip_without_gtk!();
        let tab = RoomTab::default();
        tab.focus_composer_when_ready();
        assert!(tab.chat_view().imp().composer.focus_on_show.get());
        assert!(!tab.imp().thread_chat.imp().composer.focus_on_show.get());

        tab.chat_view().imp().composer.focus_on_show.set(false);
        let imp = tab.imp();
        imp.side_split.set_show_sidebar(true);
        imp.side_stack.set_visible_child_name("thread");
        imp.thread_inner.set_visible_child_name("chat");
        tab.focus_composer_when_ready();
        assert!(!tab.chat_view().imp().composer.focus_on_show.get());
        assert!(imp.thread_chat.imp().composer.focus_on_show.get());
    }
}
