use adw::subclass::prelude::*;

use gtk::prelude::*;

use super::{
    bar_visible, initial_page, pane_action, strip_names_rooms, InitialPage, MatrixClientWindow,
    PaneAction,
};

#[test]
fn tab_bar_needs_tabs_room() {
    assert!(bar_visible(crate::settings::ChatNavigation::Tabs, 1, false));
    assert!(bar_visible(crate::settings::ChatNavigation::Tabs, 3, false));
    assert!(bar_visible(crate::settings::ChatNavigation::Tabs, 1, false));
    assert!(!bar_visible(
        crate::settings::ChatNavigation::Roster,
        3,
        false
    ));
    assert!(!bar_visible(
        crate::settings::ChatNavigation::Tabs,
        0,
        false
    ));
    assert!(!bar_visible(crate::settings::ChatNavigation::Tabs, 3, true));
    assert!(!bar_visible(crate::settings::ChatNavigation::Tabs, 0, true));
}

#[test]
fn only_tab_navigation_names_rooms() {
    assert!(strip_names_rooms(crate::settings::ChatNavigation::Tabs));
    assert!(!strip_names_rooms(crate::settings::ChatNavigation::Roster));
}

#[test]
fn launch_home_unless_room_reopened() {
    assert_eq!(initial_page(true, 0), InitialPage::Home);
    assert_eq!(initial_page(true, 4), InitialPage::Home);
    assert_eq!(initial_page(false, 0), InitialPage::Home);
    assert_eq!(initial_page(false, 2), InitialPage::LastRoom);
}

#[test]
fn home_is_page_not_tab() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.select_home();
    let view = window.existing_tab_view().expect("the pane was built");
    assert!(window.showing_home());
    assert_eq!(view.n_pages(), 0, "Home holds no tab");
    assert_eq!(window.ensure_home(), window.home_view().expect("Home"));
}

#[test]
fn retired_home_ignores_roster() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    assert!(window.roster_view().built_home().is_none());
    let home = window.ensure_home();
    assert_eq!(window.roster_view().built_home(), Some(home));

    window.retire_home();
    assert!(window.roster_view().built_home().is_none());
}

#[test]
fn raised_room_shows_tabs() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.select_home();
    let room = crate::test_support::room_object("!a:example.org", "Room A");
    window.open_room_embedded(&room, crate::chat_window::Raise::Now);
    assert!(!window.showing_home(), "room took pane");
    assert!(window.imp().home.borrow().is_some(), "Home stays built");
    assert_eq!(window.selected_room_id().as_deref(), Some("!a:example.org"));

    window.select_home();
    assert!(window.showing_home());
    assert_eq!(window.selected_room_id(), None, "no room on screen");
    assert_eq!(window.open_room_ids(), vec!["!a:example.org".to_owned()]);
}

#[test]
fn room_behind_home_keeps_home() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.select_home();
    let room = crate::test_support::room_object("!a:example.org", "Room A");
    window.open_room_embedded(&room, crate::chat_window::Raise::Later);
    assert!(window.showing_home());
}

#[test]
fn last_close_home_or_collapse() {
    assert_eq!(pane_action(true, 2), PaneAction::Stay);
    assert_eq!(pane_action(false, 1), PaneAction::Stay);
    assert_eq!(pane_action(true, 0), PaneAction::ShowHome);
    assert_eq!(pane_action(false, 0), PaneAction::Collapse);
}

#[test]
fn tile_leaves_button_returns_home() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.select_home();
    window.leave_home();
    assert!(!window.showing_home(), "rail tile took Home");
    assert!(
        window.existing_tab_view().is_none(),
        "roster reclaims window"
    );
    window.leave_home();

    window.select_home();
    assert!(window.showing_home(), "Home button restores it");
}

#[test]
fn retiring_home_takes_pane() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.select_home();
    assert!(window.showing_home());

    window.retire_home();
    assert!(window.existing_tab_view().is_none(), "pane goes too");
    assert!(!window.showing_home());
}

#[test]
fn window_defaults_to_loading_page() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    // The loading spinner is shown first. `restore()` then routes to login or session. The login
    // form never flashes on resume.
    assert_eq!(
        window.imp().stack.visible_child_name().as_deref(),
        Some("loading")
    );
    window.show_login();
    assert_eq!(
        window.imp().stack.visible_child_name().as_deref(),
        Some("login")
    );
}

#[test]
fn login_page_opens_without_password() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.login_view().imp().password_row.set_text("hunter2");
    window.show_login();
    assert_eq!(window.login_view().imp().password_row.text(), "");
}

#[test]
fn start_page_names_saved_session() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    let page = window.imp().loading_page.get();
    let words = || {
        (
            page.title().to_string(),
            page.description().map(String::from).unwrap_or_default(),
        )
    };
    window.show_opening_session();
    assert_eq!(
        window.imp().stack.visible_child_name().as_deref(),
        Some("loading")
    );
    assert_eq!(
        words(),
        (
            "Opening Your Session".to_owned(),
            "Loading messages stored on this device.".to_owned()
        )
    );
    window.show_loading();
    assert_eq!(words(), ("Breve".to_owned(), "Starting…".to_owned()));
}

#[test]
fn sidebar_collapse_with_without_dock() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    let roster = window.roster_view();
    assert!(roster.list_collapse_available());
    gtk::prelude::WidgetExt::activate_action(&window, "win.toggle-sidebar", None).unwrap();
    assert!(roster.is_list_collapsed(), "a roster-only window folds");
    assert!(roster.imp().icon_strip.get_visible(), "rail stays shown");
    gtk::prelude::WidgetExt::activate_action(&window, "win.toggle-sidebar", None).unwrap();
    assert!(!roster.is_list_collapsed());
    window.ensure_tab_view();
    assert!(roster.list_collapse_available());
    gtk::prelude::WidgetExt::activate_action(&window, "win.toggle-sidebar", None).unwrap();
    assert!(roster.is_list_collapsed());
    gtk::prelude::WidgetExt::activate_action(&window, "win.toggle-sidebar", None).unwrap();
    assert!(!roster.is_list_collapsed());
}

#[test]
fn auto_scale_narrow_folds_list() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    let roster = window.roster_view();
    crate::settings::AUTO_SCALE_TO_WINDOW.set(false);
    window.apply_narrow(true);
    assert!(!roster.is_list_collapsed(), "no fold chosen");
    window.apply_narrow(false);

    crate::settings::AUTO_SCALE_TO_WINDOW.set(true);
    window.apply_narrow(true);
    let collapsed = roster.is_list_collapsed();
    window.apply_narrow(false);
    let back = !roster.is_list_collapsed();
    window.ensure_tab_view();
    window.apply_narrow(true);
    let docked_collapsed = roster.is_list_collapsed();
    window.apply_narrow(false);
    let docked_back = !roster.is_list_collapsed();
    crate::settings::AUTO_SCALE_TO_WINDOW.set(false);
    assert!(collapsed, "a narrow window folds");
    assert!(back, "wider window restores list");
    assert!(docked_collapsed && docked_back);
}

// Needs the real layout. `width-request` is a minimum and a hidden widget measures nothing.
#[test]
fn icon_strip_collapse_narrows_roster() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    // Load the real stylesheet. Without it the tiles keep the stock size and the icon strip
    // measures differently.
    crate::test_support::load_app_style();
    let window = MatrixClientWindow::new(&app);
    // The roster is on the session page, and a widget on a non-current page measures nothing.
    window.show_session(0);
    window.set_default_size(900, 700);
    window.present();
    crate::test_support::pump();
    let roster = window.roster_view();
    let icon_strip = roster.imp().icon_strip.get();
    assert!(!roster.is_list_collapsed(), "starts with list up");
    let wide = crate::test_support::settled(|| icon_strip.width());
    let min_width = crate::test_support::settled(|| roster.collapse_widths().list_min_width);
    assert!(min_width > 0, "minimum width measured");

    gtk::prelude::WidgetExt::activate_action(&window, "win.toggle-sidebar", None).unwrap();
    crate::test_support::pump();
    assert!(roster.is_list_collapsed());
    assert!(icon_strip.is_visible(), "rail still shown");
    assert!(
        roster.imp().icon_strip_actions.is_visible(),
        "rail took roster actions"
    );
    assert!(
        roster.imp().roster_list.is_visible(),
        "column stays at avatars"
    );
    assert!(
        roster.imp().roster_list.has_css_class("icons-only"),
        "column styled for avatars"
    );
    assert!(
        !roster.imp().identity_card.is_visible(),
        "no identity header"
    );
    let narrow = crate::test_support::settled(|| icon_strip.width());
    assert!(narrow > 0, "the rail measures something");
    assert!(
        narrow < min_width / 2,
        "strip {narrow}px, min {min_width}px"
    );
    assert!(narrow <= wide.max(1) + 2, "rail {wide}px to {narrow}px");
    let dock = crate::test_support::settled(|| roster.collapse_widths().icons_min_width);
    assert!(
        dock > narrow && dock < min_width && dock - narrow < narrow * 2,
        "dock {dock}px, min {min_width}px, strip {narrow}px"
    );

    gtk::prelude::WidgetExt::activate_action(&window, "win.toggle-sidebar", None).unwrap();
    crate::test_support::pump();
    assert!(!roster.is_list_collapsed());
    assert!(!roster.imp().icon_strip_actions.is_visible());
    assert!(
        !roster.imp().roster_list.has_css_class("icons-only"),
        "column styled for rows"
    );
    window.destroy();
}

// The hidden menu button that `AdwTabOverview` keeps in its own header is primary in libadwaita's
// template. It shows only with a secondary menu, which Breve doesn't provide. It never takes
// F10.
fn primary_menus(widget: &gtk::Widget) -> usize {
    let own = widget
        .downcast_ref::<gtk::MenuButton>()
        .is_some_and(|menu| {
            let hidden_in_an_overview =
                !menu.is_visible() && menu.ancestor(adw::TabOverview::static_type()).is_some();
            menu.is_primary() && !hidden_in_an_overview
        });
    let mut count = usize::from(own);
    let mut child = widget.first_child();
    while let Some(next) = child {
        count += primary_menus(&next);
        child = next.next_sibling();
    }
    count
}

#[test]
fn window_has_one_primary_menu() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    let pages: [(&str, &dyn Fn()); 4] = [
        ("loading", &|| window.show_loading()),
        ("login", &|| window.show_login()),
        ("restore-failed", &|| window.show_restore_failed("x", false)),
        ("session", &|| window.show_session(0)),
    ];
    for (name, show) in pages {
        show();
        assert_eq!(primary_menus(window.upcast_ref()), 1, "{name}");
        let page = window.imp().stack.visible_child().expect("a page");
        assert_eq!(primary_menus(&page), 1, "{name}");
    }
}

#[test]
fn recency_tint_follows_sort_order() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    window.show_session(0);
    crate::test_support::pump();
    let roster = window.roster_view();
    let imp = roster.imp();
    assert_eq!(
        crate::settings::roster_layout(),
        crate::settings::RosterLayout::Sections
    );
    // The list must be the direct child of its scroller. In a box it binds about 200 rows and the
    // rooms after them stay blank.
    assert_eq!(
        imp.list_scroller.child().as_ref(),
        Some(imp.unified_list.upcast_ref::<gtk::Widget>())
    );
    let lists = [imp.open_list.get(), imp.unified_list.get()];
    let _ = imp
        .sort_button
        .activate_action("roster.sort", Some(&"name".to_variant()));
    for list in &lists {
        assert!(
            !list.has_css_class("recency-active"),
            "{list:?} tints by name"
        );
    }
    let _ = imp
        .sort_button
        .activate_action("roster.sort", Some(&"activity".to_variant()));
    for list in &lists {
        assert!(list.has_css_class("recency-active"), "{list:?} has no tint");
    }
    window.destroy();
}

// A taller minimum width floods the log with a libadwaita warning and clips the window.
#[test]
fn every_page_fits_short_screen() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    let stack = window.imp().stack.get();
    for page in ["loading", "restore-failed", "login", "session"] {
        assert!(stack.child_by_name(page).is_some(), "no {page} page");
        stack.set_visible_child_name(page);
        let (min_width, _, _, _) = stack.measure(gtk::Orientation::Vertical, 420);
        assert!(min_width < 600, "{page} needs {min_width} px");
    }
}

// The window isn't shown and the test reads the button's property.
#[test]
fn restore_without_keyring_offers_steps() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let window = MatrixClientWindow::new(&app);
    let button = window.imp().restore_keyring_button.get();
    window.show_restore_failed("x", true);
    assert!(button.get_visible());
    assert_eq!(button.action_name().as_deref(), Some("app.keyring-setup"));
    window.show_restore_failed("x", false);
    assert!(!button.get_visible());
}
