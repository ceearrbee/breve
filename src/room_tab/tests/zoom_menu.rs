use super::super::*;

fn action_enabled(tab: &RoomTab, name: &str) -> bool {
    tab.imp()
        .room_actions
        .get()
        .and_then(|actions| actions.lookup_action(name))
        .is_some_and(|action| action.is_enabled())
}

#[test]
fn room_menu_carries_zoom() {
    skip_without_gtk!();
    let tab: RoomTab = glib::Object::new();
    let label = tab.imp().zoom_menu_label.get().expect("the zoom row");
    assert_eq!(label.label().as_deref(), Some("100%"));
    assert!(!action_enabled(&tab, "zoom-reset"), "nothing to reset");
    assert!(action_enabled(&tab, "zoom-in"));

    tab.show_zoom(2.0);
    assert_eq!(label.label().as_deref(), Some("200%"));
    assert!(!action_enabled(&tab, "zoom-in"), "2.0 is the ceiling");
    assert!(action_enabled(&tab, "zoom-reset"));
    assert!(action_enabled(&tab, "zoom-out"));
}

#[test]
fn reset_cancels_pending_zoom() {
    skip_without_gtk!();
    let tab: RoomTab = glib::Object::new();
    tab.adjust_zoom(0.5);
    assert!(tab.imp().zoom_timer.borrow().is_some());

    tab.reset_zoom();
    assert!(tab.imp().pending_zoom.get() <= 0.0);
    assert!(tab.imp().zoom_timer.borrow().is_none());
    assert!((tab.zoom_now() - 1.0).abs() < 1e-9);

    tab.zoom_in();
    let next = tab.imp().pending_zoom.get();
    assert!((next - 1.1).abs() < 1e-9, "the step went from {next}");
}

#[test]
fn reset_cancels_other_view_step() {
    skip_without_gtk!();
    let (_runtime, _server, room) = crate::test_support::mock_room();
    let object = crate::models::RoomObject::new(&room);
    let (first, second): (RoomTab, RoomTab) = (glib::Object::new(), glib::Object::new());
    first.imp().room.replace(Some(object.clone()));
    second.imp().room.replace(Some(object));
    first.adjust_zoom(0.5);
    crate::test_support::pump();
    second.reset_zoom();
    crate::test_support::pump_for(std::time::Duration::from_millis(
        crate::appearance::ZOOM_SAVE_AFTER_MS + 200,
    ));
    let class = crate::appearance::room_zoom_class(&first.room_id());
    assert!((crate::appearance::room_zoom_of(&class) - 1.0).abs() < 1e-9);
    assert!(first.imp().pending_zoom.get() <= 0.0);
    let label = first.imp().zoom_menu_label.get().expect("the zoom row");
    assert_eq!(label.label().as_deref(), Some("100%"));
    first.zoom_in();
    let next = first.imp().pending_zoom.get();
    assert!((next - 1.1).abs() < 1e-9, "the step went from {next}");
}

// The settings of this test process read the build's compiled schema, in memory.
#[test]
fn zoom_saves_reset_clears() {
    if crate::config::GSCHEMA_DIR.is_empty() {
        return;
    }
    std::env::set_var("GSETTINGS_SCHEMA_DIR", crate::config::GSCHEMA_DIR);
    std::env::set_var("GSETTINGS_BACKEND", "memory");
    skip_without_gtk!();
    let (_runtime, _server, room) = crate::test_support::mock_room();
    let tab: RoomTab = glib::Object::new();
    tab.imp()
        .room
        .replace(Some(crate::models::RoomObject::new(&room)));
    let room_id = tab.room_id();
    assert!(!room_id.is_empty());
    tab.adjust_zoom(0.25);
    tab.adjust_zoom(0.25);
    assert_eq!(
        crate::settings::room_text_scale(&room_id),
        None,
        "saved after steps stop"
    );
    crate::test_support::pump_for(std::time::Duration::from_millis(
        crate::appearance::ZOOM_SAVE_AFTER_MS + 200,
    ));
    let saved = crate::settings::room_text_scale(&room_id).expect("the zoom is saved");
    assert!((saved - 1.5).abs() < 1e-9, "saved {saved}");

    tab.reset_zoom();
    assert_eq!(crate::settings::room_text_scale(&room_id), None);
}

#[test]
fn external_zoom_updates_menu_avatars() {
    skip_without_gtk!();
    let tab: RoomTab = glib::Object::new();
    tab.apply_zoom(1.5);
    let label = tab.imp().zoom_menu_label.get().expect("the zoom row");
    assert_eq!(label.label().as_deref(), Some("150%"));
    let avatars = tab.imp().chat_view.imp().avatar_zoom.get();
    assert!((avatars - 1.5).abs() < 0.01, "the avatars are at {avatars}");
    tab.apply_zoom(9.0);
    assert_eq!(
        label.label().as_deref(),
        Some("200%"),
        "clamped to the range"
    );
}

fn settle() {
    let main_loop = glib::MainLoop::new(None, false);
    let quit = main_loop.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || quit.quit());
    main_loop.run();
}

fn mode_at(width: i32) -> adw::InlineViewSwitcherDisplayMode {
    let switcher = adw::InlineViewSwitcher::new();
    let bin = adw::BreakpointBin::new();
    bin.set_size_request(100, 100);
    bin.set_child(Some(&switcher));
    bin.add_breakpoint(super::super::panels::side_labels_breakpoint(&switcher));
    let window = gtk::Window::builder()
        .child(&bin)
        .default_width(width)
        .default_height(200)
        .build();
    window.present();
    settle();
    let mode = switcher.display_mode();
    window.destroy();
    mode
}

#[test]
fn side_switcher_names_fitting_pages() {
    use super::super::panels::SIDE_LABELS_FIT_SP;

    skip_without_gtk!();
    let tab: RoomTab = glib::Object::new();
    let imp = tab.imp();
    assert!(!imp.side_switcher.is_homogeneous());
    let pages = imp.side_stack.pages();
    let titles: Vec<String> = crate::support::list_model::items::<adw::ViewStackPage>(&pages)
        .filter(adw::ViewStackPage::is_visible)
        .filter_map(|page| page.title().map(String::from))
        .collect();
    // The Widgets page shows only while a widget is docked there.
    assert_eq!(titles, ["Members", "Threads", "Pins"]);

    // One px over the breakpoint, with the thread menu shown, no name is cut.
    assert!(imp.side_split.max_sidebar_width() > SIDE_LABELS_FIT_SP);
    let fit = SIDE_LABELS_FIT_SP + 1.0;
    imp.side_split.set_min_sidebar_width(fit);
    imp.side_split.set_max_sidebar_width(fit);
    imp.side_split.set_show_sidebar(true);
    imp.thread_menu.set_visible(true);
    let window = gtk::Window::builder()
        .child(&tab)
        .default_width(1600)
        .default_height(600)
        .build();
    window.present();
    settle();
    assert_eq!(
        imp.side_switcher.display_mode(),
        adw::InlineViewSwitcherDisplayMode::Labels
    );
    let mut cut = Vec::new();
    let mut stack = vec![imp.side_switcher.clone().upcast::<gtk::Widget>()];
    while let Some(widget) = stack.pop() {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            if label.layout().is_ellipsized() {
                cut.push(label.label().to_string());
            }
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            stack.push(current);
        }
    }
    window.destroy();
    assert!(cut.is_empty(), "cut names: {cut:?}");

    assert_eq!(mode_at(200), adw::InlineViewSwitcherDisplayMode::Icons);
    assert_eq!(mode_at(400), adw::InlineViewSwitcherDisplayMode::Labels);
}

#[test]
fn narrow_tab_collapses_side_panel() {
    skip_without_gtk!();
    let collapsed_at = |width: i32| {
        let tab: RoomTab = glib::Object::new();
        let window = gtk::Window::builder()
            .child(&tab)
            .default_width(width)
            .default_height(600)
            .build();
        window.present();
        settle();
        let collapsed = tab.imp().side_split.is_collapsed();
        window.destroy();
        collapsed
    };
    assert!(collapsed_at(480));
    assert!(!collapsed_at(1200));
}

#[test]
fn breakpoint_preserves_sidebar_choice() {
    skip_without_gtk!();
    // Move the same tab between a wide and a narrow window so its own breakpoint collapses it.
    let shown_in = |tab: &RoomTab, width: i32| {
        let window = gtk::Window::builder()
            .child(tab)
            .default_width(width)
            .default_height(600)
            .build();
        window.present();
        settle();
        let split = tab.imp().side_split.get();
        let state = (split.is_collapsed(), split.shows_sidebar());
        window.set_child(None::<&gtk::Widget>);
        window.destroy();
        state
    };
    for open in [false, true] {
        let tab: RoomTab = glib::Object::new();
        tab.imp().side_split.set_show_sidebar(open);
        let wide = shown_in(&tab, 1200);
        let narrow = shown_in(&tab, 480);
        let wide_again = shown_in(&tab, 1200);
        assert_eq!(wide, (false, open), "wide, open {open}");
        assert_eq!(narrow, (true, open), "narrow, open {open}");
        assert_eq!(wide_again, (false, open), "wide again, open {open}");
    }
}

#[test]
fn zoom_reset_label_names_zoom() {
    let name = super::super::zoom::reset_zoom_name("120%");
    assert!(name.starts_with("Reset zoom"), "{name}");
    assert!(name.contains("120%"), "{name}");
}
