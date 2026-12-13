//! Images of the four layouts for the welcome setup and the Home & Layout page, drawn from the real
//! windows with the sample rooms of [`super::screenshots`]. `just layout-pictures` runs it.

use adw::prelude::*;
use gtk::{gdk, graphene, gsk};
use matrix_sdk::ruma::RoomId;

use super::screenshots::{
    focus_the_composer, let_the_pane_fill, prepare, sample_room, window_with, Pane, MORE_ROOMS,
    SIZE,
};
use crate::appearance::figures::{frame_of, settle};
use crate::chat_window::{ChatWindow, Raise};
use crate::domain::layout::Preset;
use crate::models::RoomObject;
use crate::onboarding::layouts::{FirstRunLayout, LAYOUTS};

// The two windows of the Classic layout: the buddy list on the left, and the conversation window
// over the lower right of the image.
const LIST_WINDOW: (i32, i32) = (420, SIZE.1);
const CHAT_WINDOW: (i32, i32) = (800, 640);

const WINDOW_RADIUS: f32 = 15.0;

pub(super) type Placed = (gtk::Window, (i32, i32));

// A pixel size as a float. Each size is far below the 24 bits of the mantissa.
#[expect(clippy::cast_precision_loss)]
fn px(value: i32) -> f32 {
    value as f32
}

pub(super) fn scene(layout: FirstRunLayout, rooms: &[matrix_sdk::Room]) -> Vec<Placed> {
    if !layout.single_window {
        let list = window_with(&Pane::List, None, LIST_WINDOW);
        let app = list.application().expect("the window has its application");
        let chat = ChatWindow::new(&app);
        chat.set_default_size(CHAT_WINDOW.0, CHAT_WINDOW.1);
        for room in rooms {
            chat.add_or_focus(&RoomObject::new(room), Raise::Now);
        }
        chat.set_can_target(false);
        chat.present();
        let_the_pane_fill();
        focus_the_composer(&chat);
        let at = (SIZE.0 - CHAT_WINDOW.0, SIZE.1 - CHAT_WINDOW.1);
        return vec![(list.upcast(), (0, 0)), (chat.upcast(), at)];
    }
    let pane = if layout.preset == Preset::Home {
        Pane::Home
    } else {
        Pane::Rooms(rooms)
    };
    let window = window_with(&pane, None, SIZE);
    let_the_pane_fill();
    focus_the_composer(&window);
    window.set_focus_visible(false);
    settle();
    vec![(window.upcast(), (0, 0))]
}

pub(super) fn scene_node(scene: &[Placed]) -> Option<gsk::RenderNode> {
    let snapshot = gtk::Snapshot::new();
    for (index, (window, (x, y))) in scene.iter().enumerate() {
        let node = frame_of(window)?;
        snapshot.save();
        snapshot.translate(&graphene::Point::new(px(*x), px(*y)));
        // A window in front of another casts a shadow and two windows read as two.
        if index > 0 {
            let bounds = graphene::Rect::new(0.0, 0.0, px(window.width()), px(window.height()));
            let corner = graphene::Size::new(WINDOW_RADIUS, WINDOW_RADIUS);
            let outline = gsk::RoundedRect::new(bounds, corner, corner, corner, corner);
            let shade = gdk::RGBA::new(0.0, 0.0, 0.0, 0.3);
            snapshot.append_outset_shadow(&outline, &shade, 0.0, 6.0, 0.0, 24.0);
        }
        snapshot.append_node(&node);
        snapshot.restore();
    }
    snapshot.to_node()
}

fn draw(scene: &[Placed], path: &str) -> bool {
    let Some(node) = scene_node(scene) else {
        return false;
    };
    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None).expect("an off-screen renderer");
    // The image is the size of the window. The layout choice shows it at half that width and it
    // is sharp at scale 2.
    let canvas = graphene::Rect::new(0.0, 0.0, px(SIZE.0), px(SIZE.1));
    renderer
        .render_texture(&node, Some(&canvas))
        .save_to_png(path)
        .expect("the picture is written");
    renderer.unrealize();
    true
}

// Builds the scene of `layout` and draws it to `path`. A compositor sends no frame to a window it
// thinks is covered and a missed image is retried up to three times.
fn draw_until_written(path: &str, layout: FirstRunLayout, rooms: &[matrix_sdk::Room]) {
    for _ in 0..3 {
        let windows = scene(layout, rooms);
        let written = draw(&windows, path);
        for (window, _) in windows {
            window.destroy();
        }
        settle();
        if written {
            return;
        }
    }
    panic!("{path}: no frame after three tries");
}

#[test]
#[ignore = "writes PNG files; `just layout-pictures` draws the pictures of the layouts"]
fn render_the_layout_pictures() {
    skip_without_gtk!();
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| "src/pictures".to_owned());
    std::fs::create_dir_all(format!("{directory}/dark")).expect("the folder of the pictures");
    prepare();
    let (_server, trip) = sample_room();
    let client = trip.client();
    let mut rooms: Vec<matrix_sdk::Room> = MORE_ROOMS
        .iter()
        .filter_map(|(id, ..)| client.get_room(<&RoomId>::try_from(*id).ok()?))
        .collect();
    rooms.push(trip);
    let manager = adw::StyleManager::default();
    for (folder, scheme) in [
        ("", adw::ColorScheme::ForceLight),
        ("dark/", adw::ColorScheme::ForceDark),
    ] {
        manager.set_color_scheme(scheme);
        crate::appearance::apply();
        settle();
        for layout in LAYOUTS {
            layout.apply();
            draw_until_written(
                &format!("{directory}/{folder}{}.png", layout.id),
                layout,
                &rooms,
            );
        }
    }
}
