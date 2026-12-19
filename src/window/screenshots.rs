//! Store-page screenshots drawn off screen from the real window over a mock homeserver that syncs
//! one room with sample users. The test is ignored and `just screenshots` runs it.

use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{room_id, user_id, OwnedEventId, RoomId, UserId};
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::JoinedRoomBuilder;

use crate::appearance::figures::{settle, shoot};
use crate::models::RoomObject;

pub(super) const SIZE: (i32, i32) = (1200, 760);

const TRIP: &str = "!trip:localhost";

const PRIYA: &str = "@priya:localhost";
const SAM: &str = "@sam:localhost";
const MIA: &str = "@mia:localhost";
const YOU: &str = "@example:localhost";
const YOU_NAME: &str = "Alex";

const LINES: [(&str, &str); 9] = [
    (
        PRIYA,
        "Train tickets are booked: Saturday, 9:40 from the central station.",
    ),
    (SAM, "Perfect. I'll bring the board games."),
    (MIA, "Does the cabin have a kettle?"),
    (YOU, "It does. I asked the owner yesterday."),
    (PRIYA, "The forecast says sun on both days ☀️"),
    (SAM, "Who wants to walk the ridge trail on Sunday?"),
    (MIA, "Me, but slowly 😄"),
    (YOU, "Count me in. I'll pack lunch for everyone."),
    (
        PRIYA,
        "I pinned the packing list, so nothing gets left behind.",
    ),
];

// Buddy list rows: name, last line, unread count, minutes since the last message, is a DM.
const ROWS: [(&str, &str, u32, u64, bool); 7] = [
    (
        "Weekend Trip",
        "Priya: I pinned the packing list",
        0,
        8,
        false,
    ),
    ("Priya Shah", "See you at the station!", 2, 12, true),
    ("Family", "Mom: Photos from the weekend", 5, 40, false),
    ("Book Club", "Sam: Chapter four for Thursday?", 0, 95, false),
    ("Mia Chen", "Thanks for the recipe!", 0, 180, true),
    ("GNOME Design", "Mia: New mockups are up", 1, 420, false),
    ("Matrix HQ", "Welcome to Matrix HQ", 0, 2_000, false),
];

/// Two more rooms, with the IDs of their rows in the buddy list: the room ID, the name, who wrote
/// the last line, and the line. A layout with tabs opens them behind the sample room.
pub(super) const MORE_ROOMS: [(&str, &str, &str, &str); 2] = [
    ("!s2:localhost", "Family", MIA, "Photos from the weekend"),
    (
        "!s3:localhost",
        "Book Club",
        SAM,
        "Chapter four for Thursday?",
    ),
];

const SPACES: [(&str, &str); 3] = [
    ("!hiking:localhost", "Hiking Club"),
    ("!studio:localhost", "Studio"),
    ("!town:localhost", "Neighbours"),
];
const INVITES: [(&str, &str); 1] = [("!climb:localhost", "Climbing Wall")];

pub(super) enum Pane<'a> {
    List,
    Rooms(&'a [matrix_sdk::Room]),
    Home,
}

/// A mock homeserver with the sample room synced. The server must outlive the window, and the
/// timeline asks it for more.
pub(crate) fn sample_room() -> (MatrixMockServer, matrix_sdk::Room) {
    let context = glib::MainContext::new();
    context.block_on(crate::test_support::on_runtime(async {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.mock_room_state_encryption().plain().mount().await;
        // The timeline asks for older history at the top. There is none.
        server
            .mock_room_messages()
            .ok(RoomMessagesResponseTemplate::default())
            .mount()
            .await;
        let room_id = room_id!("!trip:localhost");
        let factory = EventFactory::new().room(room_id);
        let mut room = JoinedRoomBuilder::new(room_id).add_state_event(
            factory
                .room_name("Weekend Trip")
                .sender(user_id!("@priya:localhost"))
                .into_raw_sync_state(),
        );
        for (id, name) in [
            (PRIYA, "Priya Shah"),
            (SAM, "Sam Okafor"),
            (MIA, "Mia Chen"),
            (YOU, YOU_NAME),
        ] {
            let user = <&UserId>::try_from(id).expect("a user id");
            room = room.add_state_event(
                factory
                    .member(user)
                    .display_name(name)
                    .into_raw_sync_state(),
            );
        }
        // The create event gives the room its version and the rules that power levels need.
        room = room.add_state_event(
            factory
                .create(
                    user_id!("@priya:localhost"),
                    matrix_sdk::ruma::RoomVersionId::V10,
                )
                .into_raw_sync_state(),
        );
        // Priya created the room and the power level pages read real levels.
        let mut levels = std::collections::BTreeMap::new();
        for (id, level) in [(PRIYA, 100), (YOU, 50)] {
            let user = <&UserId>::try_from(id).expect("a user id").to_owned();
            levels.insert(user, matrix_sdk::ruma::Int::from(level));
        }
        room = room.add_state_event(
            factory
                .power_levels()
                .set_users(std::mem::take(&mut levels))
                .sender(user_id!("@priya:localhost"))
                .into_raw_sync_state(),
        );
        let start = minutes_ago(40);
        for (index, (sender, body)) in LINES.iter().enumerate() {
            let user = <&UserId>::try_from(*sender).expect("a user id");
            let id =
                OwnedEventId::try_from(format!("$line{index}:localhost")).expect("an event id");
            let minutes = u64::try_from(index).unwrap_or(0) * 4;
            room = room.add_timeline_event(
                factory
                    .text_msg(*body)
                    .sender(user)
                    .event_id(&id)
                    .server_ts(start + minutes * 60_000),
            );
        }
        server.sync_room(&client, room).await;
        for (id, name, sender, body) in MORE_ROOMS {
            let id = <&RoomId>::try_from(id).expect("a room id");
            let user = <&UserId>::try_from(sender).expect("a user id");
            let factory = EventFactory::new().room(id);
            let more = JoinedRoomBuilder::new(id)
                .add_state_event(factory.room_name(name).sender(user).into_raw_sync_state())
                .add_timeline_event(factory.text_msg(body).sender(user).server_ts(start));
            server.sync_room(&client, more).await;
        }
        let room = client.get_room(room_id).expect("the room is synced");
        (server, room)
    }))
}

pub(super) fn minutes_ago(minutes: u64) -> u64 {
    u64::try_from(glib::real_time() / 1000)
        .unwrap_or(0)
        .saturating_sub(minutes * 60_000)
}

/// Setup runs before the window shows. An off-screen window gets no frame after a layout
/// change.
pub(super) fn window_with(
    pane: &Pane<'_>,
    dialog: Option<&adw::Dialog>,
    size: (i32, i32),
) -> crate::window::MatrixClientWindow {
    let app = adw::Application::builder()
        .application_id("io.github.ceearrbee.BreveScreenshots")
        .build();
    let window = crate::window::MatrixClientWindow::new(&app);
    // Home is off in a fresh install and its shot turns it on.
    crate::settings::HOME_SURFACE.set(matches!(pane, Pane::Home));
    window.show_session(0);
    window.set_default_size(size.0, size.1);
    let model = window
        .roster_view()
        .imp()
        .roster
        .get()
        .expect("roster")
        .clone();
    let roster = window.roster_view();
    roster.imp().identity_name.set_label(YOU_NAME);
    for avatar in [
        &roster.imp().identity_avatar,
        &roster.imp().icon_strip_identity_avatar,
    ] {
        avatar.set_text(Some(YOU_NAME));
    }
    for (index, (name, last, unread, minutes, direct)) in ROWS.iter().enumerate() {
        let row: RoomObject = glib::Object::new();
        let id = if index == 0 {
            TRIP.to_owned()
        } else {
            format!("!s{index}:localhost")
        };
        row.set_room_id(id);
        row.set_display_name(*name);
        row.set_is_direct(*direct);
        row.set_unread_count(*unread);
        row.set_has_unread(*unread > 0);
        row.set_last_message(*last);
        let ts = minutes_ago(*minutes);
        row.set_last_ts(ts);
        row.set_recency(ts);
        row.set_last_time(crate::support::time::format_ms(
            ts,
            crate::support::time::hour_minute(),
        ));
        model.insert_synthetic(&row);
    }
    match pane {
        Pane::List => {}
        Pane::Rooms(rooms) => {
            window.ensure_tab_view();
            for room in *rooms {
                window.open_room_embedded(&RoomObject::new(room), crate::chat_window::Raise::Now);
            }
        }
        Pane::Home => {
            window.ensure_tab_view();
            fill_home(&window, &model);
        }
    }
    if let Some(dialog) = dialog {
        dialog.present(Some(&window));
    }
    // Ignore the pointer to keep any control from showing a hover state in the shot.
    window.set_can_target(false);
    window.present();
    settle();
    window
}

// The application owns the mention list in a live run.
fn fill_home(window: &crate::window::MatrixClientWindow, model: &crate::models::Roster) {
    for (id, name) in SPACES {
        let space: RoomObject = glib::Object::new();
        space.set_room_id(id);
        space.set_display_name(name);
        space.set_is_space(true);
        model.insert_synthetic(&space);
    }
    for (id, name) in INVITES {
        let invite: RoomObject = glib::Object::new();
        invite.set_room_id(id);
        invite.set_display_name(name);
        invite.set_is_invite(true);
        model.insert_synthetic(&invite);
    }
    window.select_home();
    if let Some(home) = window.home_view() {
        home.set_mention_log(&crate::models::MentionLog::default());
    }
}

/// Makes sure no control has the keyboard focus ring.
pub(super) fn focus_the_composer(window: &impl IsA<gtk::Window>) {
    if let Some(tab) = crate::chat_window::selected_room_tab(window.upcast_ref()) {
        tab.chat_view().focus_composer();
    }
    window.set_focus_visible(false);
    settle();
}

/// Home sorts its rooms 200 ms after the last change.
pub(super) fn let_the_pane_fill() {
    for _ in 0..40 {
        settle();
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub(crate) fn sample_emoji() -> Vec<(String, String)> {
    [
        ("🐶", "Dog"),
        ("🔑", "Key"),
        ("🎸", "Guitar"),
        ("🚀", "Rocket"),
        ("🌵", "Cactus"),
        ("📕", "Book"),
        ("🍕", "Pizza"),
    ]
    .iter()
    .map(|(symbol, name)| ((*symbol).to_owned(), (*name).to_owned()))
    .collect()
}

/// Settings of a long-time user: default look, no tips, tour, first-steps card or motion.
pub(super) fn prepare() {
    let display = gtk::gdk::Display::default().expect("a display");
    // A dialog that fades in would be half drawn in a still image.
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    gtk::IconTheme::for_display(&display).add_resource_path("/io/github/ceearrbee/Breve/icons");
    crate::support::fonts::register_bundled();
    crate::home::figures::load_style();
    crate::settings::SKIN.set("breve");
    crate::settings::MOTION_ENABLED.set(false);
    crate::appearance::apply_room_looks();
    let tips: Vec<String> = crate::onboarding::state::ALL_TIPS
        .iter()
        .map(|tip| tip.as_key().to_owned())
        .collect();
    crate::settings::set_tips_seen(&tips);
    let walks: Vec<String> = crate::onboarding::walks::ALL_WALKS
        .iter()
        .map(|walk| walk.as_key().to_owned())
        .collect();
    crate::settings::set_walks_seen(&walks);
    crate::settings::ONBOARDING_CHECKLIST_OPEN.set(false);
    // No dot on the main menu: pictures show a window someone has used.
    crate::settings::MAIN_MENU_SEEN.set("menu");
    for seen in [
        &crate::settings::ONBOARDING_TOUR_SEEN,
        &crate::settings::ONBOARDING_LAYOUT_SEEN,
        &crate::settings::ONBOARDING_COACHMARKS_SEEN,
    ] {
        seen.set(true);
    }
}

/// Builds a window with `build` and draws it to `path`. A compositor sends no frame to a window it
/// thinks is covered and a missed shot is retried up to three times.
pub(super) fn shoot_until_written(path: &str, build: impl Fn() -> gtk::Window) {
    let _ = std::fs::remove_file(path);
    for _ in 0..3 {
        let window = build();
        shoot(&window, path);
        window.destroy();
        if std::path::Path::new(path).exists() {
            return;
        }
    }
    panic!("{path}: no frame after three tries");
}

#[test]
#[ignore = "writes PNG files; `just screenshots` draws the store screenshots"]
fn render_the_store_screenshots() {
    skip_without_gtk!();
    let directory =
        std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| "data/screenshots".to_owned());
    std::fs::create_dir_all(&directory).expect("the folder of the screenshots");
    prepare();
    let (_server, room) = sample_room();
    let manager = adw::StyleManager::default();
    for (mode, scheme) in [
        ("light", adw::ColorScheme::ForceLight),
        ("dark", adw::ColorScheme::ForceDark),
    ] {
        manager.set_color_scheme(scheme);
        crate::appearance::apply();
        settle();

        shoot_until_written(&format!("{directory}/conversation-{mode}.png"), || {
            let window = window_with(&Pane::Rooms(std::slice::from_ref(&room)), None, SIZE);
            let_the_pane_fill();
            focus_the_composer(&window);
            window.upcast()
        });
        shoot_until_written(&format!("{directory}/verification-{mode}.png"), || {
            let verification = crate::dialogs::verification::VerificationDialog::default();
            verification.apply(&crate::matrix::VerificationUpdate::Sas {
                emojis: sample_emoji(),
            });
            let window = window_with(
                &Pane::Rooms(std::slice::from_ref(&room)),
                Some(verification.upcast_ref()),
                SIZE,
            );
            let_the_pane_fill();
            window.upcast()
        });
        shoot_until_written(&format!("{directory}/settings-{mode}.png"), || {
            let prefs = crate::preferences::Preferences::default();
            prefs.set_default_size(SIZE.0, SIZE.1);
            prefs.show_page("appearance");
            prefs.upcast()
        });
        shoot_until_written(&format!("{directory}/home-{mode}.png"), || {
            let window = window_with(&Pane::Home, None, SIZE);
            let_the_pane_fill();
            window.set_focus_visible(false);
            settle();
            window.upcast()
        });
    }
}
