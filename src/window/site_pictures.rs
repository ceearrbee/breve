//! Web site images drawn off screen over the sample rooms of [`super::screenshots`], light in
//! `site/pictures/` and dark in `site/pictures/dark/`. `just site-pictures` runs the ignored test.

use adw::prelude::*;

use super::screenshots::{
    focus_the_composer, let_the_pane_fill, prepare, sample_room, shoot_until_written, window_with,
    Pane,
};
use crate::appearance::figures::settle;
use crate::onboarding::layouts::LAYOUTS;
use crate::onboarding::setup::steps::{Facts, Step};
use crate::onboarding::setup::OnboardingSetup;
use crate::onboarding::tour::OnboardingTour;

// The size of the store screenshots. At a smaller size the conversation pane needs more room
// than is left, and the window grows past the image.
const DOCKED: (i32, i32) = super::screenshots::SIZE;

/// Every image, by file name. The Classic layout of the front page is
/// `src/pictures/layout-buddy-list.png`, from `just layout-pictures`.
pub(super) const SCREENSHOTS: [&str; 5] = [
    "welcome.png",
    "tour.png",
    "manual.png",
    "shortcuts.png",
    "bigger-text.png",
];

const MANUAL: (i32, i32) = (1000, 700);

// The list width is a setting and an earlier window can leave its own value. Each shot
// starts from the default.
fn default_list_width() {
    crate::settings::ROSTER_WIDTH.set(crate::settings::ROSTER_WIDTH.default);
}

pub(super) fn docked(trip: &matrix_sdk::Room) -> gtk::Window {
    default_list_width();
    let window = window_with(&Pane::Rooms(std::slice::from_ref(trip)), None, DOCKED);
    let_the_pane_fill();
    focus_the_composer(&window);
    window.upcast()
}

/// A window with `dialog` over the sample room. A dialog shows before its window. An
/// off-screen window gets no frame after a layout change.
pub(super) fn with_dialog(trip: &matrix_sdk::Room, dialog: &adw::Dialog) -> gtk::Window {
    default_list_width();
    let window = window_with(
        &Pane::Rooms(std::slice::from_ref(trip)),
        Some(dialog),
        DOCKED,
    );
    let_the_pane_fill();
    window.set_focus_visible(false);
    settle();
    window.upcast()
}

/// The welcome setup needs its window first and comes after the window shows.
pub(super) fn welcome() -> gtk::Window {
    default_list_width();
    let window = window_with(&Pane::List, None, DOCKED);
    OnboardingSetup::new(
        &window,
        None,
        "@you:example.org",
        Facts::default(),
        Step::Welcome,
    )
    .present(Some(&window));
    let_the_pane_fill();
    window.set_focus_visible(false);
    settle();
    window.upcast()
}

pub(super) fn manual() -> gtk::Window {
    let window = crate::manual::window_on("learn");
    window.set_default_size(MANUAL.0, MANUAL.1);
    window.set_can_target(false);
    window.present();
    let_the_pane_fill();
    window.set_focus_visible(false);
    settle();
    window.upcast()
}

pub(super) fn bigger_text(trip: &matrix_sdk::Room) -> gtk::Window {
    crate::settings::TEXT_SCALE.set(1.5);
    crate::appearance::apply();
    let window = docked(trip);
    window.connect_destroy(|_| {
        crate::settings::TEXT_SCALE.set(1.0);
        crate::appearance::apply();
    });
    window
}

fn draw_all(directory: &str, trip: &matrix_sdk::Room) {
    let path = |name: &str| format!("{directory}/{name}");
    // The second layout is Tabs: one window, the list beside the open conversation.
    LAYOUTS[1].apply();
    shoot_until_written(&path(SCREENSHOTS[0]), welcome);
    shoot_until_written(&path(SCREENSHOTS[1]), || {
        with_dialog(trip, OnboardingTour::with_pages(&[]).upcast_ref())
    });
    shoot_until_written(&path(SCREENSHOTS[2]), manual);
    shoot_until_written(&path(SCREENSHOTS[3]), || {
        with_dialog(trip, crate::dialogs::shortcuts::dialog().upcast_ref())
    });
    shoot_until_written(&path(SCREENSHOTS[4]), || bigger_text(trip));
}

#[test]
fn site_images_have_unique_names() {
    let mut names = SCREENSHOTS.to_vec();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), SCREENSHOTS.len());
    assert!(SCREENSHOTS.iter().all(|name| {
        std::path::Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    }));
}

#[test]
#[ignore = "writes PNG files; `just site-pictures` draws the pictures of the web site"]
fn render_the_site_pictures() {
    skip_without_gtk!();
    let directory =
        std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| "site/pictures".to_owned());
    std::fs::create_dir_all(format!("{directory}/dark")).expect("the folder of the pictures");
    prepare();
    let (_server, trip) = sample_room();

    let manager = adw::StyleManager::default();
    for (folder, scheme) in [
        (directory.clone(), adw::ColorScheme::ForceLight),
        (format!("{directory}/dark"), adw::ColorScheme::ForceDark),
    ] {
        manager.set_color_scheme(scheme);
        crate::appearance::apply();
        settle();
        draw_all(&folder, &trip);
    }
}
