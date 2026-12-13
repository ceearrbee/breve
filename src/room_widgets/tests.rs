use super::*;

#[test]
fn lone_refresh_needs_one_round() {
    let mut gate = RefreshGate::default();
    assert!(gate.begin(), "idle gate starts");
    assert!(!gate.finish(), "no waiters, no round");
    assert!(gate.begin(), "gate reopens after round");
}

#[test]
fn refresh_gate_merges_stacked_opens() {
    let mut gate = RefreshGate::default();
    assert!(gate.begin());
    assert!(!gate.begin(), "second ask waits");
    assert!(!gate.begin(), "nor a third");
    assert!(gate.finish(), "one more round");
    assert!(gate.begin());
    assert!(!gate.finish(), "round satisfied all");
}

#[test]
fn subtitle_names_kind_and_user() {
    let with_sender = test_widget("https://c.example.org/", "Call", "jitsi");
    let room = Place::Room { pinned: false };
    assert_eq!(
        row_subtitle(&with_sender, room),
        "Video call · Added by @alice:example.org"
    );
    let mut anonymous = with_sender.clone();
    anonymous.sender = None;
    assert_eq!(row_subtitle(&anonymous, room), "Video call");
}

#[test]
fn pinned_widget_says_so_first() {
    let widget = test_widget("https://c.example.org/", "Call", "jitsi");
    assert_eq!(
        row_subtitle(&widget, Place::Room { pinned: true }),
        "Pinned · Video call · Added by @alice:example.org"
    );
}

#[test]
fn account_subtitle_names_rooms_kind() {
    let board = test_widget("https://w.example.org/", "Board", "m.custom");
    assert!(row_subtitle(&board, Place::Account).ends_with(" · All your rooms"));
    assert!(!row_subtitle(&board, Place::Account).contains("Added by"));
    let stickers = test_widget("https://s.example.org/", "Stickers", "m.stickerpicker");
    assert_eq!(
        row_subtitle(&stickers, Place::Account),
        "Sticker picker · All your rooms"
    );
}

#[test]
fn add_button_shows_without_power() {
    skip_without_gtk!();
    let view = RoomWidgetsView::default();
    view.show(&[], false);
    let imp = view.imp();
    assert!(imp.empty_add_button.is_visible());
    assert_eq!(
        imp.empty_add_button.label().as_deref(),
        Some(add_label(false).as_str())
    );
    assert!(empty_description(false).contains("personal widget"));
    view.show(&[], true);
    assert_eq!(
        imp.add_button.label().as_deref(),
        Some(add_label(true).as_str())
    );
}

#[test]
fn full_top_offers_no_pin() {
    let full = order::MAX_PINNED;
    let free = row_menu_of(Place::Room { pinned: false }, false, true, full, true);
    assert!(!free.enables("pin"));
    let pinned = row_menu_of(Place::Room { pinned: true }, false, true, full, true);
    assert!(pinned.enables("unpin"));
    let room = row_menu_of(Place::Room { pinned: false }, false, true, full - 1, true);
    assert!(room.enables("pin"));
}

#[test]
fn refused_account_write_skips_power() {
    assert!(!refusal_body(true).contains("power level"));
    assert!(refusal_body(true).contains("your widgets"));
    assert!(refusal_body(false).contains("power level"));
}

#[test]
fn account_widget_changes_never_pins() {
    let menu = row_menu_of(Place::Account, false, true, 0, true);
    assert!(menu.enables("change") && menu.enables("remove"));
    assert!(!menu.enables("pin") && !menu.enables("unpin"));
    let room = row_menu_of(Place::Room { pinned: true }, false, true, 0, true);
    assert!(room.enables("unpin") && !room.enables("remove"));
}

#[test]
fn panel_empty_until_widget() {
    skip_without_gtk!();
    let view = RoomWidgetsView::default();
    view.show(&[], false);
    assert_eq!(
        view.imp().widgets_stack.visible_child_name().as_deref(),
        Some("empty")
    );
    view.show(
        &[test_widget("https://w.example.org/", "Board", "m.custom")],
        false,
    );
    assert_eq!(
        view.imp().widgets_stack.visible_child_name().as_deref(),
        Some("list")
    );
    assert!(view.imp().widgets_list.row_at_index(0).is_some());
}

#[test]
fn long_list_loads_by_page() {
    skip_without_gtk!();
    let page = crate::domain::paging::PAGE;
    let widgets: Vec<RoomWidget> = (0..250)
        .map(|n| test_widget("https://w.example.org/", &format!("Board {n}"), "m.custom"))
        .collect();
    let view = RoomWidgetsView::default();
    view.show(&widgets, false);
    let rows = &view.imp().widgets_list;
    let count = || {
        let mut count = 0_usize;
        while rows
            .row_at_index(i32::try_from(count).expect("a small count"))
            .is_some()
        {
            count += 1;
        }
        count
    };
    assert_eq!(count(), page + 1, "page plus more row");
    let more = || {
        let bottom = rows.row_at_index(i32::try_from(count() - 1).expect("a small count"));
        bottom.and_downcast::<adw::ButtonRow>()
    };
    more()
        .expect("a row for more")
        .emit_by_name::<()>("activated", &[]);
    assert_eq!(count(), 2 * page + 1);
    more()
        .expect("a row for more")
        .emit_by_name::<()>("activated", &[]);
    assert_eq!(count(), 250, "no more row");
    assert!(more().is_none());
    view.show(&widgets[..3], false);
    assert_eq!(count(), 3, "new list replaces old");
}

#[test]
fn failed_read_shows_failed_page() {
    skip_without_gtk!();
    let view = RoomWidgetsView::default();
    view.show(
        &[test_widget("https://w.example.org/", "Board", "m.custom")],
        true,
    );
    view.show_failed(true);
    let imp = view.imp();
    assert_eq!(
        imp.widgets_stack.visible_child_name().as_deref(),
        Some("failed")
    );
    assert!(
        imp.widgets_list.row_at_index(0).is_none(),
        "no stale row stays"
    );
    view.show(&[], true);
    assert_eq!(
        imp.widgets_stack.visible_child_name().as_deref(),
        Some("empty")
    );
}

#[test]
fn row_actions_follow_state_power() {
    skip_without_gtk!();
    let view = RoomWidgetsView::default();
    let widget = test_widget("https://w.example.org/", "Board", "m.custom");
    let open = gtk::Button::new();
    let on = |group: &gtk::gio::SimpleActionGroup, name: &str| {
        group
            .lookup_action(name)
            .is_some_and(|action| action.is_enabled())
    };
    let member = view.row_actions(
        &widget,
        widget.url.clone(),
        &open,
        row_menu::RowMenu::of(false, true),
        Place::Room { pinned: false },
    );
    assert!(on(&member, "open") && on(&member, "copy"));
    assert!(!on(&member, "change") && !on(&member, "remove"));
    let manager = view.row_actions(
        &widget,
        widget.url.clone(),
        &open,
        row_menu::RowMenu::of(true, false),
        Place::Room { pinned: false },
    );
    assert!(!on(&manager, "open"), "an address Breve refuses");
    assert!(on(&manager, "change") && on(&manager, "remove"));
}

#[test]
fn row_has_three_controllers() {
    skip_without_gtk!();
    let view = RoomWidgetsView::default();
    let widget = test_widget("https://w.example.org/", "Board", "m.custom");
    let fields = TemplateFields::external("w1", "!r:example.org", "dark", "en");
    let row = view.row(&widget, &fields, Place::Room { pinned: false });
    assert!(
        row.observe_controllers().n_items() >= 3,
        "click, press, keys"
    );
}

#[test]
fn new_room_starts_loading() {
    skip_without_gtk!();
    let view = RoomWidgetsView::default();
    assert_eq!(
        view.imp().widgets_stack.visible_child_name().as_deref(),
        Some("loading"),
        "first page loading"
    );
    view.show(&[], false);
    assert_eq!(
        view.imp().widgets_stack.visible_child_name().as_deref(),
        Some("empty")
    );
}

#[test]
fn open_insensitive_for_insecure_url() {
    skip_without_gtk!();
    let view = RoomWidgetsView::default();
    let fields = TemplateFields::external("w1", "!r:example.org", "dark", "en");
    let plain = view.open_button(
        &test_widget("http://w.example.org/", "Plain", "m.custom"),
        resolved_url(
            &test_widget("http://w.example.org/", "Plain", "m.custom"),
            &fields,
        ),
    );
    assert!(!plain.is_sensitive());
    let secure_widget = test_widget("https://w.example.org/", "Secure", "m.custom");
    let secure = view.open_button(&secure_widget, resolved_url(&secure_widget, &fields));
    assert!(secure.is_sensitive());
}

#[test]
fn refusal_states_fitting_reason() {
    use crate::domain::error_text::{Failure, Reason};
    let refused = |reason| Failure {
        text: String::new(),
        reason: Some(reason),
    };
    assert_eq!(
        refusal_words(&refused(Reason::Forbidden), false),
        refusal_body(false)
    );
    assert_eq!(
        refusal_words(&refused(Reason::RateLimited), false),
        Reason::RateLimited.words()
    );
    assert_eq!(
        refusal_words(&refused(Reason::Forbidden), true),
        Reason::Forbidden.words()
    );
    assert_eq!(
        refusal_words(&Failure::text("odd"), true),
        refusal_body(true)
    );
    // A refused read before the write names no power level.
    let read = refused(Reason::Forbidden).into_read();
    assert_ne!(refusal_words(&read, false), refusal_body(false));
    assert_eq!(refusal_words(&read, false), Reason::ReadRefused.words());
}
