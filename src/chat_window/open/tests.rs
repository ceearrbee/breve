//! Tests for opening room tabs.
//! A test application is never registered, so `windows()` is empty and each test names them.

use super::*;

fn room(id: &str) -> RoomObject {
    crate::test_support::room_object(id, id)
}

fn root() -> matrix_sdk::ruma::OwnedEventId {
    matrix_sdk::ruma::owned_event_id!("$root:example.org")
}

fn windows(list: &[&gtk::Window]) -> Vec<gtk::Window> {
    list.iter().map(|window| (*window).clone()).collect()
}

fn tabs_of(windows: &[gtk::Window], room_id: &str) -> Vec<RoomTab> {
    windows
        .iter()
        .flat_map(room_tabs_of)
        .filter(|tab| tab.room_id() == room_id)
        .collect()
}

#[test]
fn room_answers_other_window_open() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let first = ChatWindow::new(&app);
    first.add_or_focus(&room("!a:example.org"), Raise::Now);
    let second = ChatWindow::new(&app);
    second.add_or_focus(&room("!b:example.org"), Raise::Now);
    let all = windows(&[first.upcast_ref(), second.upcast_ref()]);

    let (window, tab) = room_tab_anywhere(&all, "!a:example.org", None).expect("the tab of !a");
    assert_eq!(window, first.clone().upcast::<gtk::Window>());
    assert_eq!(tab.room_id(), "!a:example.org");
    assert!(room_tab_anywhere(&all, "!c:example.org", None).is_none());

    assert!(raise_held(&all, "!a:example.org", None, Raise::Now));
    assert!(raise_held(&all, "!a:example.org", None, Raise::Later));
    assert!(!raise_held(&all, "!c:example.org", None, Raise::Now));
    assert_eq!(tabs_of(&all, "!a:example.org").len(), 1);
}

#[test]
fn elsewhere_thread_tab_not_room() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let first = ChatWindow::new(&app);
    let second = ChatWindow::new(&app);
    let all = windows(&[first.upcast_ref(), second.upcast_ref()]);
    let a = room("!a:example.org");
    open_thread_in(&second.imp().tab_view, &a, root(), Raise::Now);

    assert!(!raise_held(&all, "!a:example.org", None, Raise::Now));
    assert!(raise_held(
        &all,
        "!a:example.org",
        Some("$root:example.org"),
        Raise::Now
    ));
    first.add_or_focus(&a, Raise::Now);
    assert!(raise_held(&all, "!a:example.org", None, Raise::Now));
    assert_eq!(tabs_of(&all, "!a:example.org").len(), 2);
}

#[test]
fn threaded_room_tab_is_room() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    let all = windows(&[window.upcast_ref()]);
    let a = room("!a:example.org");
    window.add_or_focus(&a, Raise::Now);
    let tab = window.selected_tab().expect("the tab");
    tab.show_thread_as_main(root());
    assert!(tab.is_thread());
    assert!(tab.is_room_view());

    window.add_or_focus(&a, Raise::Now);
    assert!(raise_held(&all, "!a:example.org", None, Raise::Now));
    assert!(raise_held(
        &all,
        "!a:example.org",
        Some("$root:example.org"),
        Raise::Now
    ));
    open_thread_in(&window.imp().tab_view, &a, root(), Raise::Now);
    assert_eq!(window.imp().tab_view.n_pages(), 1);
}

#[test]
fn thread_back_becomes_room_view() {
    skip_without_gtk!();
    let tab = RoomTab::new_thread(&room("!a:example.org"), root());
    assert!(!tab.is_room_view());
    tab.back_to_the_room();
    assert!(tab.is_room_view());
    assert!(!tab.is_thread());
}

#[test]
fn other_view_second_room_tab() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    let all = windows(&[window.upcast_ref()]);
    let a = room("!a:example.org");
    window.add_or_focus(&a, Raise::Now);
    let first = window.selected_tab().expect("the tab");

    open_another_view_beside(&first);
    assert_eq!(window.imp().tab_view.n_pages(), 2);
    let second = window.selected_tab().expect("the new view is on screen");
    assert_ne!(second, first);
    assert_eq!(second.view_number(), 1);
    assert_eq!(
        window.open_record_entries(),
        vec!["!a:example.org".to_owned(), "+!a:example.org".to_owned()]
    );
    assert_eq!(free_view(&all, "!a:example.org"), 2);

    // A normal open still adds nothing, and the record finds each view.
    window.add_or_focus(&a, Raise::Now);
    assert_eq!(window.imp().tab_view.n_pages(), 2);
    let (_, found) = entry_tab_anywhere(&all, "+!a:example.org").expect("view 1");
    assert_eq!(found, second);
    let (_, original) = entry_tab_anywhere(&all, "!a:example.org").expect("view 0");
    assert_eq!(original, first);
}

#[test]
fn raise_finds_docked_chat_tabs() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let main = crate::window::MatrixClientWindow::new(&app);
    let chat = ChatWindow::new(&app);
    let all = windows(&[main.upcast_ref(), chat.upcast_ref()]);
    let a = room("!a:example.org");
    chat.add_or_focus(&a, Raise::Now);
    assert!(raise_held(&all, "!a:example.org", None, Raise::Now));

    let b = room("!b:example.org");
    main.open_room_embedded(&b, Raise::Now);
    main.open_room_embedded(&b, Raise::Now);
    assert_eq!(main.open_room_ids(), vec!["!b:example.org".to_owned()]);
    main.select_home();
    assert!(raise_held(&all, "!b:example.org", None, Raise::Now));
    assert!(!main.showing_home());

    open_thread_in(&chat.imp().tab_view, &b, root(), Raise::Now);
    let (window, _) = room_tab_anywhere(&all, "!b:example.org", None).expect("the docked tab");
    assert_eq!(window, main.clone().upcast::<gtk::Window>());
    let (window, _) = room_tab_anywhere(&all, "!b:example.org", Some("$root:example.org"))
        .expect("the thread tab");
    assert_eq!(window, chat.clone().upcast::<gtk::Window>());
}

#[test]
fn docked_view_is_second_tab() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let main = crate::window::MatrixClientWindow::new(&app);
    let a = room("!a:example.org");
    main.open_room_embedded(&a, Raise::Now);
    main.add_view_embedded(&a, None, 1, Raise::Now);
    assert_eq!(
        main.open_room_ids(),
        vec!["!a:example.org".to_owned(), "!a:example.org".to_owned()]
    );
    assert_eq!(
        main.open_record_entries(),
        vec!["!a:example.org".to_owned(), "+!a:example.org".to_owned()]
    );
}

#[test]
fn other_view_opens_beside_source() {
    skip_without_gtk!();
    let app = crate::test_support::registered_app();
    let window = ChatWindow::new(&app);
    window.add_or_focus(&room("!a:example.org"), Raise::Now);
    window.add_or_focus(&room("!b:example.org"), Raise::Now);
    let source = room_tabs_of(window.upcast_ref()).remove(0);
    assert_eq!(source.room_id(), "!a:example.org");
    assert_eq!(windows_of(&source).len(), 1);

    open_another_view_beside(&source);
    assert_eq!(
        window.open_record_entries(),
        vec![
            "!a:example.org".to_owned(),
            "+!a:example.org".to_owned(),
            "!b:example.org".to_owned()
        ]
    );
    open_another_view_beside(&source);
    assert_eq!(
        window.open_record_entries(),
        vec![
            "!a:example.org".to_owned(),
            "++!a:example.org".to_owned(),
            "+!a:example.org".to_owned(),
            "!b:example.org".to_owned()
        ]
    );
}

#[test]
fn new_view_sits_beside_source() {
    skip_without_gtk!();
    let app = crate::test_support::registered_app();
    let window = ChatWindow::new(&app);
    window.add_or_focus(&room("!a:example.org"), Raise::Now);
    window.add_or_focus(&room("!b:example.org"), Raise::Now);
    let source = room_tabs_of(window.upcast_ref()).remove(0);
    open_another_view_beside(&source);

    let strip = room_tabs_of(window.upcast_ref());
    let rooms: Vec<(String, u32)> = strip
        .iter()
        .map(|tab| (tab.room_id(), tab.view_number()))
        .collect();
    assert_eq!(
        rooms,
        [
            ("!a:example.org".to_owned(), 0),
            ("!a:example.org".to_owned(), 1),
            ("!b:example.org".to_owned(), 0)
        ]
    );
}

#[test]
fn view_count_spans_every_window() {
    skip_without_gtk!();
    let app = crate::test_support::registered_app();
    let first = ChatWindow::new(&app);
    let second = ChatWindow::new(&app);
    let a = room("!a:example.org");
    first.add_or_focus(&a, Raise::Now);
    add_view_in(&second.imp().tab_view, &a, None, 1, Raise::Now);
    let source = room_tabs_of(first.upcast_ref()).remove(0);

    open_another_view_beside(&source);
    assert_eq!(
        first.open_record_entries(),
        vec!["!a:example.org".to_owned(), "++!a:example.org".to_owned()]
    );
}

#[test]
fn windows_of_lists_app_windows() {
    skip_without_gtk!();
    let app = crate::test_support::registered_app();
    let first = ChatWindow::new(&app);
    let second = ChatWindow::new(&app);
    first.add_or_focus(&room("!a:example.org"), Raise::Now);
    let tab = room_tabs_of(first.upcast_ref()).remove(0);
    let listed = windows_of(&tab);
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(first.upcast_ref()) && listed.contains(second.upcast_ref()));
    assert!(windows_of(&gtk::Label::new(None)).is_empty());
}

#[test]
fn jump_leaves_thread_tab_alone() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    open_thread_in(
        &window.imp().tab_view,
        &room("!a:example.org"),
        root(),
        Raise::Now,
    );
    let all = windows(&[window.upcast_ref()]);
    assert_eq!(
        jump_in_room_tab(&all, "!a:example.org", "$event:example.org"),
        Attempt::Missing
    );
    assert_eq!(
        quote_in_room_tab(&all, "!a:example.org", "Ann", "hello"),
        Attempt::Missing
    );
    assert!(tabs_of(&all, "!a:example.org")[0].is_thread());
}

#[test]
fn jump_without_tab_missing() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    window.add_or_focus(&room("!a:example.org"), Raise::Now);
    let all = windows(&[window.upcast_ref()]);
    assert_eq!(
        jump_in_room_tab(&all, "!c:example.org", "$event:example.org"),
        Attempt::Missing
    );
    assert_eq!(
        quote_in_room_tab(&all, "!c:example.org", "Ann", "hi"),
        Attempt::Missing
    );
    assert_eq!(
        jump_in_room_tab(&[], "!a:example.org", "$event:example.org"),
        Attempt::Missing
    );
}

#[test]
fn pending_jump_leaves_thread_view() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    window.add_or_focus(&room("!a:example.org"), Raise::Now);
    let tab = window.selected_tab().expect("the tab");
    tab.show_thread_as_main(root());
    let all = windows(&[window.upcast_ref()]);

    for _ in 0..3 {
        assert_eq!(
            jump_in_room_tab(&all, "!a:example.org", "$event:example.org"),
            Attempt::Pending
        );
        assert!(tab.is_thread());
    }
    assert!(!show_room_in_tab(&all, "!c:example.org"));
    assert!(show_room_in_tab(&all, "!a:example.org"));
    assert!(!tab.is_thread());
}

#[test]
fn jump_quote_keep_thread_view() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let all_of = |window: &ChatWindow| windows(&[window.upcast_ref()]);
    for quote in [false, true] {
        let window = ChatWindow::new(&app);
        window.add_or_focus(&room("!a:example.org"), Raise::Now);
        let tab = window.selected_tab().expect("the tab");
        tab.show_thread_as_main(root());
        assert!(tab.is_thread());
        let all = all_of(&window);

        let attempt = if quote {
            quote_in_room_tab(&all, "!a:example.org", "Ann", "hello")
        } else {
            // A jump shows the room once, and then each try scrolls.
            assert!(show_room_in_tab(&all, "!a:example.org"));
            jump_in_room_tab(&all, "!a:example.org", "$event:example.org")
        };
        assert_eq!(
            attempt,
            if quote {
                Attempt::Done
            } else {
                Attempt::Pending
            },
            "quote: {quote}"
        );
        assert!(!tab.is_thread(), "timeline shows {quote}");
        assert!(tab.is_room_view());
    }
}

#[test]
fn jump_moves_only_raised_tab() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    let a = room("!a:example.org");
    window.add_or_focus(&a, Raise::Now);
    add_view_in(&window.imp().tab_view, &a, None, 1, Raise::Now);
    let all = windows(&[window.upcast_ref()]);
    let held = tabs_of(&all, "!a:example.org");
    assert_eq!(held.len(), 2);
    let raised = room_tab_anywhere(&all, "!a:example.org", None)
        .map(|(_, tab)| tab)
        .expect("the tab of the room");

    assert_eq!(
        jump_in_room_tab(&all, "!a:example.org", "$event:example.org"),
        Attempt::Pending
    );
    let walking = |tab: &RoomTab| tab.chat_view().walking_to();
    for tab in &held {
        let expected = (*tab == raised).then(|| "$event:example.org".to_owned());
        assert_eq!(walking(tab), expected, "view {}", tab.view_number());
    }
}

#[test]
fn tab_switch_counts_as_open() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    let (a, b) = (room("!a:example.org"), room("!b:example.org"));
    let open = crate::support::generation::start_open();
    window.add_or_focus(&a, Raise::Now);
    window.add_or_focus(&b, Raise::Now);
    window.add_or_focus(&a, Raise::Now);
    let all = windows(&[window.upcast_ref()]);
    let (_, tab_b) = room_tab_anywhere(&all, "!b:example.org", None).expect("the tab of B");
    raise_tab(window.upcast_ref(), &tab_b);
    assert!(crate::support::generation::is_latest_open(open));

    // A tab that arrived holds the switches to the next idle.
    crate::test_support::pump();
    let view = window.imp().tab_view.get();
    view.set_selected_page(&view.nth_page(0));
    assert!(!crate::support::generation::is_latest_open(open));
}

#[test]
fn thread_back_raises_room_tab() {
    skip_without_gtk!();
    let app = crate::test_support::registered_app();
    let window = ChatWindow::new(&app);
    let view = window.imp().tab_view.get();
    window.add_or_focus(&room("!a:example.org"), Raise::Now);
    open_thread_in(&view, &room("!a:example.org"), root(), Raise::Now);
    assert_eq!(view.n_pages(), 2);
    let thread_tab = selected_room_tab(window.upcast_ref()).expect("the thread tab");
    assert!(thread_tab.imp().thread_tab.get());

    thread_tab.back_to_the_room();
    crate::test_support::pump();
    assert_eq!(view.n_pages(), 1);
    let shown = selected_room_tab(window.upcast_ref()).expect("the room tab");
    assert_eq!(shown.room_id(), "!a:example.org");
    assert!(!shown.imp().thread_tab.get());
    window.destroy();
}

#[test]
fn thread_tab_counts_after_back() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = ChatWindow::new(&app);
    let a = room("!a:example.org");
    open_thread_in(&window.imp().tab_view, &a, root(), Raise::Now);
    let page = window.imp().tab_view.nth_page(0);
    let tab = page.child().downcast::<RoomTab>().expect("a room tab");

    a.set_unread_count(3);
    assert!(
        !page.title().contains('3'),
        "room traffic: {}",
        page.title()
    );
    assert!(!page.needs_attention());

    let two = crate::matrix::thread_counts::ThreadCounts {
        unread: 2,
        ..Default::default()
    };
    tab.note_thread_counts("$other:example.org", two);
    assert!(
        !page.title().contains('2'),
        "another thread: {}",
        page.title()
    );
    tab.note_thread_counts(root().as_str(), two);
    assert!(page.title().contains('2'), "{}", page.title());
    assert!(page.needs_attention());

    tab.back_to_the_room();
    assert!(page.title().contains('3'), "{}", page.title());
    assert!(!page.title().contains('2'), "{}", page.title());
}
