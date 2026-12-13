//! Tour window image (light and dark) and normalized widget region bounds (`tour-regions.json`).
//! `just tour-picture` generates the assets into `src/pictures/`.

use std::collections::BTreeMap;

use adw::prelude::*;
use gtk::{graphene, gsk};
use serde::{Deserialize, Serialize};

use super::screenshots::{
    focus_the_composer, let_the_pane_fill, prepare, sample_room, window_with, Pane, SIZE,
};
use crate::appearance::figures::{frame_of, settle};
use crate::onboarding::eligibility::CoachStep;
use crate::onboarding::layouts::LAYOUTS;
use crate::window::MatrixClientWindow;

const REGION_KEYS: [&str; 6] = [
    "identity",
    "icon_strip",
    "buddy_list",
    "conversation",
    "composer",
    "main_menu",
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct RegionBounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[expect(clippy::cast_precision_loss)]
fn px(value: i32) -> f32 {
    value as f32
}

fn normalized(rect: graphene::Rect, width: f64, height: f64) -> RegionBounds {
    let x = (f64::from(rect.x()) / width).clamp(0.0, 1.0);
    let y = (f64::from(rect.y()) / height).clamp(0.0, 1.0);
    let w = (f64::from(rect.width()) / width).clamp(0.0, 1.0 - x);
    let h = (f64::from(rect.height()) / height).clamp(0.0, 1.0 - y);
    RegionBounds { x, y, w, h }
}

fn measure_regions(window: &MatrixClientWindow) -> BTreeMap<String, RegionBounds> {
    let width = f64::from(window.width().max(1));
    let height = f64::from(window.height().max(1));
    let root: &gtk::Widget = window.upcast_ref();
    let roster = window.roster_view();
    let chat = window.embedded_chat().expect("embedded chat is open");

    let composer_rect = chat
        .onboarding_target(CoachStep::Composer)
        .and_then(|w| w.compute_bounds(root))
        .expect("composer bounds");
    let chat_rect = chat.compute_bounds(root).expect("chat bounds");
    let conv_height = (composer_rect.y() - chat_rect.y()).max(1.0);
    let conv_rect =
        graphene::Rect::new(chat_rect.x(), chat_rect.y(), chat_rect.width(), conv_height);

    let targets: [(&str, graphene::Rect); 6] = [
        (
            "identity",
            roster
                .onboarding_target(CoachStep::IdentityHeader)
                .and_then(|w| w.compute_bounds(root))
                .expect("identity bounds"),
        ),
        (
            "icon_strip",
            roster
                .onboarding_target(CoachStep::IconStrip)
                .and_then(|w| w.compute_bounds(root))
                .expect("icon strip bounds"),
        ),
        (
            "buddy_list",
            roster
                .onboarding_target(CoachStep::BuddyList)
                .and_then(|w| w.compute_bounds(root))
                .expect("buddy list bounds"),
        ),
        ("conversation", conv_rect),
        ("composer", composer_rect),
        (
            "main_menu",
            window
                .main_menu_button()
                .compute_bounds(root)
                .expect("main menu bounds"),
        ),
    ];

    targets
        .into_iter()
        .map(|(key, rect)| (key.to_owned(), normalized(rect, width, height)))
        .collect()
}

fn draw_window(window: &MatrixClientWindow, path: &str) -> bool {
    let Some(node) = frame_of(window.upcast_ref()) else {
        return false;
    };
    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None).expect("an off-screen renderer");
    let canvas = graphene::Rect::new(0.0, 0.0, px(SIZE.0), px(SIZE.1));
    renderer
        .render_texture(&node, Some(&canvas))
        .save_to_png(path)
        .expect("tour picture is written");
    renderer.unrealize();
    true
}

fn render_pass(
    trip: &matrix_sdk::Room,
    path: &str,
    capture_regions: bool,
) -> Option<BTreeMap<String, RegionBounds>> {
    for _ in 0..3 {
        let window = window_with(&Pane::Rooms(std::slice::from_ref(trip)), None, SIZE);
        let_the_pane_fill();
        focus_the_composer(&window);
        window.set_focus_visible(false);
        settle();
        let regions = capture_regions.then(|| measure_regions(&window));
        let written = draw_window(&window, path);
        window.destroy();
        settle();
        if written {
            return regions;
        }
    }
    panic!("{path}: no frame after three tries");
}

#[test]
#[ignore = "writes PNG and JSON files; `just tour-picture` draws the tour assets"]
fn render_the_tour_picture() {
    skip_without_gtk!();
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| "src/pictures".to_owned());
    std::fs::create_dir_all(format!("{directory}/dark")).expect("tour picture directory");
    prepare();
    let (_server, trip) = sample_room();
    LAYOUTS[1].apply();

    let manager = adw::StyleManager::default();
    let mut regions = None;
    for (folder, scheme) in [
        ("", adw::ColorScheme::ForceLight),
        ("dark/", adw::ColorScheme::ForceDark),
    ] {
        manager.set_color_scheme(scheme);
        crate::appearance::apply();
        settle();
        let captured = render_pass(
            &trip,
            &format!("{directory}/{folder}tour-window.png"),
            regions.is_none(),
        );
        if regions.is_none() {
            regions = captured;
        }
    }

    let regions = regions.expect("region bounds captured");
    let json = serde_json::to_string_pretty(&regions).expect("serialize tour regions");
    std::fs::write(
        format!("{directory}/tour-regions.json"),
        format!("{json}\n"),
    )
    .expect("write tour-regions.json");
}

#[test]
fn tour_regions_json_is_valid() {
    let raw = include_str!("../pictures/tour-regions.json");
    let parsed: BTreeMap<String, RegionBounds> =
        serde_json::from_str(raw).expect("tour-regions.json parses");
    for key in REGION_KEYS {
        let region = parsed
            .get(key)
            .unwrap_or_else(|| panic!("missing region {key}"));
        assert!(region.x >= 0.0 && region.x <= 1.0, "{key}.x");
        assert!(region.y >= 0.0 && region.y <= 1.0, "{key}.y");
        assert!(region.w > 0.0 && region.x + region.w <= 1.001, "{key}.w");
        assert!(region.h > 0.0 && region.y + region.h <= 1.001, "{key}.h");
    }
}
