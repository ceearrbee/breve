//! The manual's images, drawn off screen from the tour examples with sample users.
//! Light goes to `help/C/figures/` and dark to `help/C/figures/dark/`. `just help-figures` runs it.

use adw::prelude::*;
use adw::subclass::prelude::ObjectSubclassIsExt;
use matrix_sdk::ruma::{RoomId, UserId};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::InvitedRoomBuilder;

use super::figure::SCALE;
use crate::onboarding::checklist::Item;
use crate::onboarding::examples;

/// Width of an image, the 440 pixels at which a tour example is laid out.
pub(super) const WIDTH: i32 = 440;

const LAYOUT_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

type Draw = fn() -> gtk::Widget;

/// Every image: its file name under `figures/` and what draws it, at [`WIDTH`] and its own height.
pub(super) const FIGURES: &[(&str, Draw)] = &[
    ("window.png", examples::overview),
    ("buddy-list.png", examples::buddy_list),
    ("fold.png", examples::collapse),
    ("home.png", examples::home),
    ("tabs.png", tabs),
    ("panels.png", examples::panels),
    ("composer.png", examples::composer),
    ("expression.png", examples::expression),
    ("threads.png", examples::threads),
    ("profile.png", examples::people),
    ("notifications.png", examples::notifications),
    ("appearance.png", examples::make_it_yours),
    ("encryption.png", examples::encryption),
    ("recovery.png", recovery),
    ("first-steps.png", first_steps),
    ("room-settings.png", examples::room_settings),
    ("voice-message.png", voice_message),
    ("voice-bar.png", voice_bar),
    ("settings.png", settings),
    ("verification.png", verification),
    ("requests.png", requests),
    ("search-history.png", search_history),
];

// Invites of the Requests image: room ID, room name, inviter user ID, inviter name.
const INVITES: [(&str, &str, &str, &str); 2] = [
    (
        "!climbing:localhost",
        "Climbing Club",
        "@priya:localhost",
        "Priya Shah",
    ),
    (
        "!garden:localhost",
        "Community Garden",
        "@sam:localhost",
        "Sam Okafor",
    ),
];

thread_local! {
    // The mock homeserver of the store screenshots, with its room and the [`INVITES`]. The windows
    // query it, and it lives as long as the test. Leaked on purpose: a thread-local value drops
    // when the test thread ends, and dropping a mock server and client must not hold the process.
    static SERVER: &'static (MatrixMockServer, matrix_sdk::Room) =
        Box::leak(Box::new(with_invites(crate::window::screenshots::sample_room())));
}

fn with_invites(
    (server, room): (MatrixMockServer, matrix_sdk::Room),
) -> (MatrixMockServer, matrix_sdk::Room) {
    let client = room.client();
    let server = glib::MainContext::new().block_on(crate::test_support::on_runtime(async move {
        let you = client.user_id().expect("a signed-in client").to_owned();
        for (id, name, inviter, inviter_name) in INVITES {
            let room_id = <&RoomId>::try_from(id).expect("a room id");
            let inviter = <&UserId>::try_from(inviter).expect("a user id");
            let factory = EventFactory::new().room(room_id);
            let invite = InvitedRoomBuilder::new(room_id)
                .add_state_event(factory.room_name(name).sender(inviter))
                .add_state_event(factory.member(inviter).display_name(inviter_name))
                .add_state_event(factory.member(inviter).invited(&you));
            server.sync_room(&client, invite).await;
        }
        server
    }));
    (server, room)
}

/// The tabs, on the tab with the shortest name. At this width a tab has about 135 pixels,
/// so libadwaita fades a title that doesn't fit beside the close button of the open tab.
pub(crate) fn tabs() -> gtk::Widget {
    let example = examples::tabs();
    let view = crate::support::widgets::descendant::<adw::TabView>(&example);
    if let Some((view, last)) =
        view.and_then(|view| Some((view.clone(), view.n_pages().checked_sub(1)?)))
    {
        view.set_selected_page(&view.nth_page(last));
    }
    example
}

/// With the text of the real row over the buddy list.
pub(crate) fn recovery() -> gtk::Widget {
    let (title, button) =
        crate::matrix::recovery_banner_copy(crate::matrix::RecoveryAffordance::Create)
            .unwrap_or_default();
    let note = crate::support::notice::Notice::default();
    note.add_css_class("notice-card");
    note.set_icon_name(Some("channel-secure-symbolic"));
    note.set_title(&title);
    note.set_button_label(Some(&button));
    note.set_revealed(true);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&note);
    column.append(&crate::shell::samples::buddy_list(
        &crate::shell::samples::ROOMS,
    ));
    column.upcast()
}

pub(crate) fn first_steps() -> gtk::Widget {
    crate::onboarding::checklist_card::sample(&[Item::Recovery, Item::Verify, Item::Conversation])
        .upcast()
}

fn speech(points: usize) -> Vec<f32> {
    (0..points)
        .map(|n| {
            #[expect(clippy::cast_precision_loss, reason = "a hundred points")]
            let at = n as f32;
            let syllable = (at * 0.9).sin().abs();
            let phrase = (at * 0.13).sin().abs() * 0.6 + 0.3;
            if n % 23 > 19 {
                0.04
            } else {
                syllable * phrase
            }
        })
        .collect()
}

pub(crate) fn voice_message() -> gtk::Widget {
    crate::chat::voice_message_sample(crate::models::VoiceShape {
        heights: speech(100),
        length: Some(std::time::Duration::from_secs(12)),
    })
}

pub(crate) fn voice_bar() -> gtk::Widget {
    use adw::subclass::prelude::ObjectSubclassIsExt;

    let view = crate::chat::ChatView::default();
    view.sample_voice_bar(&speech(70), std::time::Duration::from_secs(7));
    let bar = view.imp().composer_bar.get();
    bar.unparent();
    // The levels draw from the view, which nothing else holds.
    bar.connect_destroy(move |_| {
        let _ = &view;
    });
    bar.upcast()
}

pub(crate) fn settings() -> gtk::Widget {
    let prefs = crate::preferences::Preferences::default();
    prefs.set_default_size(860, 520);
    prefs.show_page("appearance");
    prefs.upcast()
}

pub(crate) fn verification() -> gtk::Widget {
    let dialog = crate::dialogs::verification::VerificationDialog::default();
    dialog.apply(&crate::matrix::VerificationUpdate::Sas {
        emojis: crate::window::screenshots::sample_emoji(),
    });
    dialog.imp().stack.set_vhomogeneous(false);
    in_window(dialog.upcast(), 400, -1)
}

pub(crate) fn requests() -> gtk::Widget {
    let client = SERVER.with(|(_, room)| room.client());
    let shell = crate::requests::build(&client);
    shell.window.set_default_size(720, 380);
    shell.window.upcast()
}

/// The history this device kept of the sample conversation. The members supply the sender names.
pub(crate) fn search_history() -> gtk::Widget {
    let room = SERVER.with(|(_, room)| room.clone());
    let members = glib::MainContext::new().block_on(crate::test_support::on_runtime({
        let room = room.clone();
        async move {
            room.members_no_sync(matrix_sdk::RoomMemberships::JOIN)
                .await
                .unwrap_or_default()
        }
    }));
    for member in members {
        let name = member.display_name().unwrap_or_default();
        crate::matrix::remember_user(member.user_id(), name);
    }
    in_window(
        crate::search_history::build(None, &room, crate::search_history::Start::History),
        940,
        640,
    )
}

// The content of `dialog` in a window of its title, `width` by `height`. A height of `-1` is the
// height the content asks for. The bar is the dialog's own, and an `adw::Window` adds none.
fn in_window(dialog: adw::Dialog, width: i32, height: i32) -> gtk::Widget {
    let content = dialog.child().expect("a dialog with content");
    dialog.set_child(None::<&gtk::Widget>);
    let window = adw::Window::builder()
        .title(dialog.title())
        .default_width(width)
        .default_height(height)
        .content(&content)
        .build();
    // The rows of the dialog reach it, and nothing else holds it.
    window.connect_destroy(move |_| {
        let _ = &dialog;
    });
    window.upcast()
}

fn hide_hints(widget: &gtk::Widget) {
    if widget.has_css_class("example-hint") {
        widget.set_visible(false);
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        hide_hints(&current);
        child = current.next_sibling();
    }
}

// A stand-in `app.` action for each named button. Off screen there is no application.
fn stand_in_actions(widget: &gtk::Widget, group: &gtk::gio::SimpleActionGroup) {
    let name = widget
        .dynamic_cast_ref::<gtk::Actionable>()
        .and_then(ActionableExt::action_name);
    if let Some(action) = name.as_deref().and_then(|name| name.strip_prefix("app.")) {
        if group.lookup_action(action).is_none() {
            group.add_action(&gtk::gio::SimpleAction::new(action, None));
        }
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        stand_in_actions(&current, group);
        child = current.next_sibling();
    }
}

fn present_offscreen(widget: &gtk::Widget) -> Option<(gtk::Window, bool)> {
    hide_hints(widget);
    let own = widget.clone().downcast::<gtk::Window>();
    let loads = own.is_ok();
    let window = own.unwrap_or_else(|widget| {
        gtk::Window::builder()
            .default_width(WIDTH)
            .child(&widget)
            .build()
    });
    // A window off screen has no focus and its bar draws dim. GTK sets that state after each
    // focus change, so it is removed each time.
    window.connect_state_flags_changed(|window, _| {
        if window.state_flags().contains(gtk::StateFlags::BACKDROP) {
            window.unset_state_flags(gtk::StateFlags::BACKDROP);
        }
    });
    let actions = gtk::gio::SimpleActionGroup::new();
    stand_in_actions(widget, &actions);
    window.insert_action_group("app", Some(&actions));
    window.set_can_target(false);
    window.present();
    if !widget.is_visible() {
        window.destroy();
        return None;
    }
    Some((window, loads))
}

/// Snapshots `widget` off screen at `scale`, returning the render node and scaled pixel size.
pub(crate) fn widget_node(
    widget: &gtk::Widget,
    scale: f32,
) -> Option<(gtk::gsk::RenderNode, i32, i32)> {
    let (window, loads) = present_offscreen(widget)?;
    let context = glib::MainContext::default();
    let deadline = std::time::Instant::now() + LAYOUT_LIMIT;
    while widget.width() == 0 && std::time::Instant::now() < deadline {
        if !context.iteration(false) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    if widget.width() == 0 {
        window.destroy();
        return None;
    }
    // A window reads its rows from the mock homeserver on the SDK runtime. Give that work time to
    // arrive.
    if loads {
        for _ in 0..40 {
            crate::appearance::figures::settle();
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let mut node = None;
    for _ in 0..50 {
        crate::appearance::figures::settle();
        let snapshot = gtk::Snapshot::new();
        snapshot.scale(scale, scale);
        paintable.snapshot(
            &snapshot,
            f64::from(widget.width()),
            f64::from(widget.height()),
        );
        node = snapshot.to_node();
        if node.is_some() {
            break;
        }
    }
    #[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let width = (widget.width() as f32 * scale).round() as i32;
    #[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    let height = (widget.height() as f32 * scale).round() as i32;
    window.destroy();
    node.map(|rendered| (rendered, width, height))
}

// Draws `widget` into `path` at [`SCALE`]x. A window keeps its default size, and any other widget
// is [`WIDTH`] wide.
fn render(widget: &gtk::Widget, path: &str) {
    #[expect(clippy::cast_precision_loss)]
    let Some((node, _, _)) = widget_node(widget, SCALE as f32) else {
        panic!(
            "{path}: the widget stayed hidden, got no width in {LAYOUT_LIMIT:?}, or drew nothing"
        );
    };
    let renderer = gtk::gsk::CairoRenderer::new();
    renderer.realize(None).expect("an off-screen renderer");
    renderer
        .render_texture(&node, None)
        .save_to_png(path)
        .expect("the picture is written");
    renderer.unrealize();
}

#[test]
fn drawn_pictures_are_named_ones() {
    use std::collections::BTreeSet;
    let drawn: BTreeSet<String> = FIGURES
        .iter()
        .map(|(name, _)| format!("figures/{name}"))
        .collect();
    let named: BTreeSet<String> = super::pages::all()
        .iter()
        .flat_map(|page| &page.blocks)
        .filter_map(|block| match block {
            super::parse::Block::Figure { src, .. } => Some(src.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(drawn, named);
}

#[test]
fn render_draws_unshown_window() {
    skip_without_gtk!();
    let window = gtk::Window::new();
    window.set_default_size(120, 80);
    window.set_child(Some(&gtk::Label::new(Some("a"))));
    let path = std::env::temp_dir().join(format!("breve-figure-{}.png", std::process::id()));
    let path = path.to_str().expect("a UTF-8 path");
    let _ = std::fs::remove_file(path);
    render(window.upcast_ref(), path);
    let written = std::fs::metadata(path).is_ok_and(|m| m.len() > 0);
    let _ = std::fs::remove_file(path);
    assert!(written, "{path} is empty or missing");
}

#[test]
#[ignore = "writes PNG files; `just help-figures` runs it"]
fn render_the_manual_figures() {
    skip_without_gtk!();
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
    let display = gtk::gdk::Display::default().expect("a display");
    gtk::IconTheme::for_display(&display).add_resource_path("/io/github/ceearrbee/Breve/icons");
    crate::support::fonts::register_bundled();
    crate::home::figures::load_style();
    crate::settings::MOTION_ENABLED.set(false);
    // Screenshot windows start no onboarding walk and show a single close button.
    let walks: Vec<String> = crate::onboarding::walks::ALL_WALKS
        .iter()
        .map(|walk| walk.as_key().to_owned())
        .collect();
    crate::settings::set_walks_seen(&walks);
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_decoration_layout(Some(":close"));
    }
    // No frame clock ticks off screen and an animation stays at its first frame. Stop each one, or
    // a part that fades in isn't there.
    let still = gtk::CssProvider::new();
    still.load_from_string("* { animation: none; transition: none; }");
    gtk::style_context_add_provider_for_display(
        &display,
        &still,
        gtk::STYLE_PROVIDER_PRIORITY_USER,
    );
    let manager = adw::StyleManager::default();
    for (scheme, folder) in [
        (adw::ColorScheme::ForceLight, directory.clone()),
        (adw::ColorScheme::ForceDark, format!("{directory}/dark")),
    ] {
        manager.set_color_scheme(scheme);
        crate::appearance::apply();
        crate::appearance::figures::settle();
        std::fs::create_dir_all(&folder).expect("the folder of the pictures");
        for (name, draw) in FIGURES {
            render(&draw(), &format!("{folder}/{name}"));
        }
    }
}
