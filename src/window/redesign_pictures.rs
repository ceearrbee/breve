//! Images of the redesigned surfaces for checking by eye, in `light/` and `dark/` (`hc-light/` and
//! `hc-dark/` with `ADW_DEBUG_HIGH_CONTRAST=1`). `just redesign-pictures` runs the ignored test.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gsk;

use super::screenshots::{let_the_pane_fill, prepare, sample_room, window_with, Pane, SIZE};
use crate::appearance::figures::{settle, shoot};

// Five menus and the pages of Settings (3 of the account and 7) and Room Settings (5).
const SCREENSHOT_COUNT: usize = 5 + 10 + 5;

fn sidebar_of(root: &gtk::Widget) -> Option<gtk::ListBox> {
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(list) = widget
            .downcast_ref::<gtk::ListBox>()
            .filter(|list| list.has_css_class("navigation-sidebar"))
        {
            return Some(list.clone());
        }
        if let Some(found) = sidebar_of(&widget) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

fn chat_rows(root: &gtk::Widget, out: &mut Vec<crate::chat::ChatRow>) {
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(row) = widget.downcast_ref::<crate::chat::ChatRow>() {
            out.push(row.clone());
        }
        chat_rows(&widget, out);
        child = widget.next_sibling();
    }
}

// One image per visible page, named `{stem}-{row}.png` after its row in the page list.
fn shoot_pages(window: &gtk::Window, stem: &str) {
    let list = sidebar_of(window.upcast_ref()).unwrap_or_else(|| panic!("{stem}: a page list"));
    let mut index = 0;
    while let Some(row) = list.row_at_index(index) {
        if row.is_visible() {
            list.select_row(Some(&row));
            settle();
            shoot(window, &format!("{stem}-{index}.png"));
        }
        index += 1;
    }
}

// A popover is its own surface and the window's image leaves it out.
fn shoot_popover(popover: &impl IsA<gtk::Popover>, path: &str) {
    let popover = popover.as_ref();
    // A row that appears after the first popup leaves the menu short, so the menu opens again.
    for attempt in 1..=3 {
        popover.popup();
        for _ in 0..50 {
            settle();
            if popover.height() > 0 {
                break;
            }
        }
        let (_, natural, _, _) = popover.measure(gtk::Orientation::Vertical, popover.width());
        if natural - popover.height() <= 8 {
            break;
        }
        eprintln!("{path}: the menu is {} high of {natural}", popover.height());
        // The last attempt stays open and draws short.
        if attempt == 3 {
            break;
        }
        popover.popdown();
        settle();
        // The message menu unparents itself when it closes.
        if popover.parent().is_none() {
            eprintln!("{path}: skipped, the menu closed for good");
            return;
        }
    }
    let paintable = gtk::WidgetPaintable::new(Some(popover));
    let node = (0..50).find_map(|_| {
        settle();
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(
            &snapshot,
            f64::from(popover.width()),
            f64::from(popover.height()),
        );
        snapshot.to_node()
    });
    match node {
        Some(node) => write(&node, path),
        None => eprintln!("{path}: skipped, the menu drew nothing"),
    }
    popover.popdown();
}

fn write(node: &gsk::RenderNode, path: &str) {
    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None).expect("an off-screen renderer");
    renderer
        .render_texture(node, None)
        .save_to_png(path)
        .expect("the picture is written");
    renderer.unrealize();
}

fn shoot_menus(window: &crate::window::MatrixClientWindow, path: &dyn Fn(&str) -> String) {
    let main = window.imp().main_menu_button.get();
    // The button builds its menu on the first popup.
    main.popup();
    if let Some(menu) = main.popover() {
        shoot_popover(&menu, &path("main-menu.png"));
    }
    let roster = window.roster_view();
    for (button, name) in [
        (roster.imp().presence_button.get(), "name-menu.png"),
        (roster.imp().sort_button.get(), "sort-menu.png"),
    ] {
        button.popup();
        if let Some(menu) = button.popover() {
            shoot_popover(&menu, &path(name));
        }
    }
    if let Some(model) = window.imp().login_menu_button.menu_model() {
        let menu = gtk::PopoverMenu::from_model(Some(&model));
        menu.set_parent(&main);
        shoot_popover(&menu, &path("signed-out-menu.png"));
        menu.unparent();
    }
    // The row with the longest menu, which has the most actions.
    let mut rows = Vec::new();
    chat_rows(window.upcast_ref(), &mut rows);
    let mut menus: Vec<gtk::PopoverMenu> = rows.iter().map(|row| row.context_menu(None)).collect();
    menus.sort_by_key(|menu| menu.menu_model().map_or(0, |model| items_in(&model)));
    let longest = menus.pop();
    for menu in menus {
        menu.unparent();
    }
    if let Some(menu) = longest {
        shoot_popover(&menu, &path("message-menu.png"));
    }
}

fn items_in(model: &gtk::gio::MenuModel) -> i32 {
    (0..model.n_items())
        .map(|index| {
            let links = [gtk::gio::MENU_LINK_SECTION, gtk::gio::MENU_LINK_SUBMENU];
            1 + links
                .iter()
                .filter_map(|link| model.item_link(index, link))
                .map(|inner| items_in(&inner))
                .sum::<i32>()
        })
        .sum()
}

fn draw_all(directory: &str, trip: &matrix_sdk::Room) {
    let path = |name: &str| format!("{directory}/{name}");
    let window = window_with(&Pane::Rooms(std::slice::from_ref(trip)), None, SIZE);
    let_the_pane_fill();
    window.set_focus_visible(false);
    settle();
    shoot_menus(&window, &path);

    let client = trip.client();
    let prefs = crate::preferences::Preferences::default();
    prefs.set_client(client);
    prefs.present_for(&window);
    shoot_pages(prefs.upcast_ref(), &path("settings"));
    prefs.destroy();

    let room = crate::models::RoomObject::new(trip);
    let settings = crate::room_settings::RoomSettingsWindow::default().open(&window, &room);
    shoot_pages(settings.upcast_ref(), &path("room-settings"));
    settings.destroy();
    window.destroy();
}

// Mocks the profile, third-party IDs and devices to give each account page rows.
fn mock_the_account(server: &matrix_sdk::test_utils::mocks::MatrixMockServer) {
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};
    let threepids = serde_json::json!({ "threepids": [
        { "medium": "email", "address": "alex@example.org", "validated_at": 1, "added_at": 1 },
        { "medium": "msisdn", "address": "14035550100", "validated_at": 1, "added_at": 1 },
    ]});
    let devices = serde_json::json!({ "devices": [
        { "device_id": "BREVELAPTOP", "display_name": "Breve on the laptop",
          "last_seen_ip": "203.0.113.5", "last_seen_ts": 1_700_000_000_000_u64 },
        { "device_id": "PHONE", "display_name": "Phone",
          "last_seen_ip": "198.51.100.7", "last_seen_ts": 1_699_990_000_000_u64 },
    ]});
    // A mount only registers the answer and needs no tokio runtime.
    glib::MainContext::new().block_on(async {
        Mock::given(method("GET"))
            .and(path_regex(r"/account/3pid$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(threepids))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/profile/[^/]+(/displayname)?$"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "displayname": "Alex" })),
            )
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/devices$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(devices))
            .mount(server.server())
            .await;
    });
}

#[test]
fn settings_window_lists_seven_pages() {
    skip_without_gtk!();
    let prefs = crate::preferences::Preferences::default();
    let list = sidebar_of(prefs.upcast_ref()).expect("a page list");
    assert!(list.row_at_index(6).is_some());
    assert!(list.row_at_index(7).is_none());
    prefs.destroy();
}

#[test]
#[ignore = "writes PNG files; `just redesign-pictures` draws the redesigned surfaces"]
fn render_the_redesign_pictures() {
    skip_without_gtk!();
    let directory =
        std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| "_build/redesign-pictures".to_owned());
    prepare();
    let (server, trip) = sample_room();
    mock_the_account(&server);
    let manager = adw::StyleManager::default();
    let prefix = if manager.is_high_contrast() {
        "hc-"
    } else {
        ""
    };
    for (name, scheme) in [
        ("light", adw::ColorScheme::ForceLight),
        ("dark", adw::ColorScheme::ForceDark),
    ] {
        let folder = format!("{directory}/{prefix}{name}");
        std::fs::create_dir_all(&folder).expect("the folder of the pictures");
        manager.set_color_scheme(scheme);
        crate::appearance::apply();
        settle();
        let start = std::time::SystemTime::now();
        draw_all(&folder, &trip);
        // Only this run's files count. An earlier run leaves its images in place.
        let drawn = std::fs::read_dir(&folder).map_or(0, |entries| {
            entries
                .flatten()
                .filter_map(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
                .filter(|modified| *modified >= start)
                .count()
        });
        assert_eq!(
            drawn, SCREENSHOT_COUNT,
            "{folder}: {drawn} of {SCREENSHOT_COUNT}"
        );
    }
}
