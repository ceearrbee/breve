//! Surfaces that teach a new user what the app can do. One surface runs at a time.
//! [`state`], [`setup::steps`] and [`eligibility`] are pure and decide what runs.

pub(crate) mod card;
mod card_watch;
pub(crate) mod catalog;
pub(crate) mod checklist;
pub(crate) mod checklist_card;
pub(crate) mod coachmarks;
pub(crate) mod eligibility;
pub(crate) mod examples;
pub(crate) mod layout_choice;
pub(crate) mod layouts;
pub(crate) mod setup;
pub(crate) mod spotlight;
pub(crate) mod state;
pub(crate) mod tips;
pub(crate) mod tour;
pub(crate) mod walks;

use std::cell::Cell;

use adw::prelude::*;
use matrix_sdk::Client;

use self::setup::steps::{Facts, Step};
use self::state::Surface;
use crate::window::MatrixClientWindow;

thread_local! {
    // A tip waits while a surface runs, so a new user sees one lesson at a time.
    static RUNNING: Cell<Option<Surface>> = const { Cell::new(None) };
    // A sign-out closes the open setup.
    static SETUP: glib::WeakRef<setup::OnboardingSetup> = glib::WeakRef::new();
}

pub(crate) fn running() -> Option<Surface> {
    RUNNING.with(Cell::get)
}

fn set_running(surface: Option<Surface>) {
    RUNNING.with(|running| running.set(surface));
    // The First steps card waits for every other surface to end.
    checklist_card::refresh_all();
}

// Ends `surface` only if it is on screen and a late end from another surface can't clear it.
fn clear_running(surface: Surface) {
    if running() == Some(surface) {
        set_running(None);
    }
}

/// Starts the surface this launch needs, after the window shows the session so the setup opens
/// over a real buddy list. A first session or a restart for new words gets it, but old
/// installs don't.
pub(crate) fn begin(window: &MatrixClientWindow, client: &Client) {
    let stored = crate::settings::ONBOARDING_SETUP_STEP.get();
    if let Some(at) = setup_opening(&stored) {
        present_setup(window, Some(client.clone()), at);
        return;
    }
    if !stored.is_empty() {
        crate::settings::ONBOARDING_SETUP_STEP.set("");
    }
    let progress = state::Progress {
        tour_seen: crate::settings::ONBOARDING_TOUR_SEEN.get(),
        coachmarks_seen: crate::settings::ONBOARDING_COACHMARKS_SEEN.get(),
        tips_pending: state::tips_pending(&state::decode_seen(&crate::settings::tips_seen())),
    };
    match state::next_surface(&progress) {
        Surface::Setup => present_setup(window, Some(client.clone()), Step::Welcome),
        Surface::CoachMarks => coachmarks::arm(window, eligibility::Depth::Quick),
        // The tour is a refresher that the user asks for. Tips start from their own call sites.
        Surface::Tour | Surface::Tips | Surface::Walk | Surface::Nothing => {}
    }
}

fn setup_opening(stored: &str) -> Option<Step> {
    let earlier_user = crate::settings::ONBOARDING_LAYOUT_SEEN.get()
        || crate::settings::ONBOARDING_TOUR_SEEN.get();
    setup::steps::opening(
        crate::settings::ONBOARDING_SETUP_SEEN.get(),
        earlier_user,
        stored,
    )
}

/// True while a surface is on screen or the setup is still to open. Startup dialogs wait for false.
pub(crate) fn busy() -> bool {
    running().is_some()
        || !crate::settings::ONBOARDING_TOUR_SEEN.get()
        || setup_opening(&crate::settings::ONBOARDING_SETUP_STEP.get()).is_some()
}

/// Opens the setup at `at`, from the start or Run Setup Again. An open one comes to the front.
pub(crate) fn present_setup(window: &MatrixClientWindow, client: Option<Client>, at: Step) {
    if let Some(open) = SETUP.with(glib::WeakRef::upgrade) {
        open.present(Some(window));
        return;
    }
    let user_id = client
        .as_ref()
        .and_then(|client| client.user_id().map(ToString::to_string))
        .unwrap_or_default();
    let facts = Facts {
        verified: client.as_ref().is_some_and(crate::matrix::device_verified),
    };
    let dialog = setup::OnboardingSetup::new(window, client, &user_id, facts, at);
    SETUP.with(|open| open.set(Some(&dialog)));
    set_running(Some(Surface::Setup));
    dialog.present(Some(window));
}

/// Closes the open setup without writing its gates and the next account still gets it.
pub(crate) fn abandon_setup() {
    crate::settings::ONBOARDING_SETUP_STEP.set("");
    if let Some(dialog) = SETUP.with(glib::WeakRef::upgrade) {
        dialog.abandon();
    }
}

pub(crate) fn start_walk(window: &MatrixClientWindow, depth: eligibility::Depth) {
    coachmarks::arm(window, depth);
}

/// Opens the tour on every page. A user request skips the first-run gate and the menu item works.
pub(crate) fn present_tour(parent: &impl IsA<gtk::Widget>) {
    present_tour_on(parent, &[]);
}

pub(crate) fn present_tour_pages(parent: &impl IsA<gtk::Widget>, pages: &[&str]) {
    if !pages.is_empty() {
        present_tour_on(parent, pages);
    }
}

fn present_tour_on(parent: &impl IsA<gtk::Widget>, pages: &[&str]) {
    let tour = tour::OnboardingTour::with_pages(pages);
    // Don't open a blank tour when none of the listed pages exists.
    if tour.page_count() == 0 {
        return;
    }
    set_running(Some(Surface::Tour));
    tour.connect_closed(|_| clear_running(Surface::Tour));
    tour.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_ignores_other_surface() {
        set_running(Some(Surface::Walk));
        clear_running(Surface::CoachMarks);
        let kept = running();
        set_running(Some(Surface::CoachMarks));
        clear_running(Surface::CoachMarks);
        let cleared = running();
        set_running(None);
        assert_eq!(kept, Some(Surface::Walk));
        assert_eq!(cleared, None);
    }
}
