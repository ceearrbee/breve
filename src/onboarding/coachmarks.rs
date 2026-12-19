//! Coach marks: a card with a ring beside each widget the user needs to find, in order.
//! Every exit calls [`Sequence::teardown`]: a popover outliving its parent makes GTK log
//! critical warnings.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::onboarding::card::{self, Card, CardSpec};
use crate::onboarding::catalog;
use crate::onboarding::eligibility::{self, ChatPlacement, CoachStep, Depth, UiState};
use crate::onboarding::spotlight;
use crate::window::MatrixClientWindow;

// Wait before any coach mark, as the buddy list needs a first batch of rooms and widgets a layout.
const ARM_DELAY: std::time::Duration = std::time::Duration::from_millis(700);

/// Where a card sits relative to its target. The composer is at the window bottom and its cards
/// go above. The buddy list is as tall as the window and its card goes beside it. Others go below.
pub(crate) const fn preferred_position(step: CoachStep) -> gtk::PositionType {
    match step {
        CoachStep::ExpressionButton | CoachStep::Composer => gtk::PositionType::Top,
        CoachStep::BuddyList | CoachStep::IconStrip | CoachStep::HomeWaiting => {
            gtk::PositionType::Right
        }
        CoachStep::HomePeople => gtk::PositionType::Left,
        CoachStep::IdentityHeader
        | CoachStep::RecoveryKey
        | CoachStep::SearchField
        | CoachStep::SortOrder
        | CoachStep::Presence
        | CoachStep::NewConversation
        | CoachStep::HomeSpaces
        | CoachStep::RoomSearch
        | CoachStep::PanelsButton
        | CoachStep::RoomMenu
        | CoachStep::MainMenu => gtk::PositionType::Bottom,
    }
}

struct State {
    steps: Vec<CoachStep>,
    index: usize,
    popover: Option<gtk::Popover>,
    /// Current target and its `unmap` handler. [`Sequence::teardown`] removes it, which keeps the
    /// unmap of an earlier target, such as a collapsed buddy list, from ending the sequence.
    unmap: Option<(gtk::Widget, glib::SignalHandlerId)>,
    /// Whether a card was ever shown. [`Sequence::finish`] records nothing until one was.
    shown: bool,
    /// Steps shown so far, which the end of a full tour uses to find the chapters left.
    shown_steps: Vec<CoachStep>,
}

thread_local! {
    // A second start ends the sequence on screen first, so two cards never show at once.
    static CURRENT: RefCell<std::rc::Weak<Sequence>> = const { RefCell::new(std::rc::Weak::new()) };
}

fn take_over(sequence: &Rc<Sequence>) {
    let previous = CURRENT.with(|current| current.replace(Rc::downgrade(sequence)));
    if let Some(previous) = previous.upgrade() {
        if !Rc::ptr_eq(&previous, sequence) {
            previous.finish();
        }
    }
}

pub(crate) struct Sequence {
    state: RefCell<State>,
    window: glib::WeakRef<MatrixClientWindow>,
    depth: Depth,
}

/// Starts the coach marks of `depth` after [`ARM_DELAY`], once layout and window focus settle.
pub(crate) fn arm(window: &MatrixClientWindow, depth: Depth) {
    arm_then(window, depth, start_now);
}

fn arm_then(
    window: &MatrixClientWindow,
    depth: Depth,
    start: impl FnOnce(&MatrixClientWindow, Depth) + 'static,
) {
    // The walk holds the surface during the wait. No tip shows then.
    crate::onboarding::set_running(Some(crate::onboarding::state::Surface::CoachMarks));
    let weak = window.downgrade();
    glib::timeout_add_local_once(ARM_DELAY, move || {
        crate::onboarding::clear_running(crate::onboarding::state::Surface::CoachMarks);
        if let Some(window) = weak.upgrade() {
            start(&window, depth);
        }
    });
}

/// Starts the coach marks of `depth` now, for the welcome card. A layout with none gets tour pages.
pub(crate) fn start_now(window: &MatrixClientWindow, depth: Depth) {
    let layout = read_layout(window);
    let steps = eligibility::eligible_steps(&layout, depth, false);
    if steps.is_empty() {
        // The pages stand in for the coach marks and teach the same parts. They don't open again
        // at the next start, even with a collapsed list.
        crate::settings::ONBOARDING_COACHMARKS_SEEN.set(true);
        crate::onboarding::present_tour_pages(window, &eligibility::pages_left(depth, &[]));
        return;
    }
    Sequence::start(window, steps, depth);
}

// Window state for [`eligibility::eligible_steps`]. Docked tabs count only for its own pane.
fn read_layout(window: &MatrixClientWindow) -> UiState {
    UiState {
        narrow: window.narrow(),
        list_collapsed: window.roster_view().is_list_collapsed(),
        chat: if window.covering_tabs() {
            ChatPlacement::Home
        } else if !window.has_docked_tabs() {
            ChatPlacement::Elsewhere
        } else {
            ChatPlacement::ThisWindow
        },
    }
}

impl Sequence {
    fn start(window: &MatrixClientWindow, steps: Vec<CoachStep>, depth: Depth) {
        let sequence = Rc::new(Self {
            state: RefCell::new(State {
                steps,
                index: 0,
                popover: None,
                unmap: None,
                shown: false,
                shown_steps: Vec::new(),
            }),
            window: window.downgrade(),
            depth,
        });
        take_over(&sequence);
        crate::onboarding::set_running(Some(crate::onboarding::state::Surface::CoachMarks));
        sequence.show_from(0);
    }

    fn target(&self, step: CoachStep) -> Option<gtk::Widget> {
        let window = self.window.upgrade()?;
        match step {
            CoachStep::BuddyList
            | CoachStep::IconStrip
            | CoachStep::IdentityHeader
            | CoachStep::RecoveryKey
            | CoachStep::Presence
            | CoachStep::SearchField
            | CoachStep::SortOrder
            | CoachStep::NewConversation => window.roster_view().onboarding_target(step),
            CoachStep::HomeSpaces | CoachStep::HomeWaiting | CoachStep::HomePeople => window
                .home_view()
                .and_then(|home| home.onboarding_target(step)),
            CoachStep::RoomSearch
            | CoachStep::PanelsButton
            | CoachStep::RoomMenu
            | CoachStep::Composer
            | CoachStep::ExpressionButton => window
                .embedded_chat()
                .and_then(|chat| chat.onboarding_target(step)),
            CoachStep::MainMenu => Some(window.main_menu_button().upcast())
                .filter(|widget: &gtk::Widget| widget.is_mapped() && widget.width() > 0),
        }
    }

    // Recomputed at every step: the user can change the layout between two coach marks.
    fn mapped_flags(&self) -> Vec<bool> {
        let steps = self.state.borrow().steps.clone();
        steps
            .into_iter()
            .map(|step| self.target(step).is_some())
            .collect()
    }

    fn show_from(self: &Rc<Self>, from: usize) {
        self.teardown();
        let flags = self.mapped_flags();
        let steps = self.state.borrow().steps.clone();
        let Some(index) = eligibility::advance(&steps, &flags, from) else {
            // Open the tour first. It takes over the surface, which keeps the First steps card from
            // flashing when the coach marks end. A sequence that showed nothing records nothing and
            // the next launch tries again. A full tour that the user asked for opens its pages.
            if self.state.borrow().shown || self.depth == Depth::Full {
                self.open_then_pages();
            }
            self.finish();
            return;
        };
        let step = steps[index];
        let Some(target) = self.target(step) else {
            self.finish();
            return;
        };
        let card = self.build_card(step, &flags, index);
        card::attach(&card, &target, preferred_position(step));
        if let Some(window) = self.window.upgrade() {
            dim_while_shown(&card.popover, &window, &target);
            // The card names the menu, so the first-run dot has done its job.
            if step == CoachStep::MainMenu {
                crate::window::main_menu_toured();
            }
        }
        card.popover.popup();
        // A target that leaves the screen ends the sequence. The handler is kept so `teardown`
        // removes it at the next step.
        let unmap = target.connect_unmap(weak!(self as sequence, move |_| {
            sequence.finish();
        }));
        let mut state = self.state.borrow_mut();
        state.index = index;
        state.popover = Some(card.popover);
        state.unmap = Some((target, unmap));
        state.shown = true;
        if !state.shown_steps.contains(&step) {
            state.shown_steps.push(step);
        }
    }

    fn build_card(self: &Rc<Self>, step: CoachStep, flags: &[bool], index: usize) -> Card {
        let copy = catalog::coach_copy();
        let entry = copy.iter().find(|entry| entry.step == step);
        let (position, total) = eligibility::progress(flags, index);
        let is_last = eligibility::advance(&self.state.borrow().steps, flags, index + 1).is_none();
        let card = card::build(&CardSpec {
            title: entry.map(|entry| entry.title.clone()).unwrap_or_default(),
            body: card_body(
                entry.map(|entry| entry.body.as_str()).unwrap_or_default(),
                is_last && self.depth == Depth::Quick,
            ),
            // A single coach mark has no sequence, so no count.
            progress: (total > 1).then(|| card::progress_label(position, total)),
            dismiss: Some(gettextrs::gettext("Skip")),
            back: eligibility::retreat(flags, index).is_some(),
            forward: next_label(is_last),
            action: (is_last && self.depth == Depth::Quick).then(|| card::CardAction {
                label: gettextrs::gettext("Start the Guided Tour"),
                action_name: None,
            }),
        });
        if let Some(action) = card.action.as_ref() {
            let sequence = Rc::clone(self);
            action.connect_clicked(move |_| {
                sequence.finish();
                if let Some(window) = sequence.window.upgrade() {
                    start_now(&window, Depth::Full);
                }
            });
        }

        if let Some(dismiss) = card.dismiss.as_ref() {
            let sequence = Rc::clone(self);
            dismiss.connect_clicked(move |_| sequence.finish());
        }
        if let Some(back) = card.back.as_ref() {
            let sequence = Rc::clone(self);
            back.connect_clicked(move |_| sequence.step_back());
        }
        let sequence = Rc::clone(self);
        card.forward.connect_clicked(move |_| {
            let from = sequence.state.borrow().index + 1;
            sequence.show_from(from);
        });
        card
    }

    fn step_back(self: &Rc<Self>) {
        let flags = self.mapped_flags();
        let index = self.state.borrow().index;
        if let Some(previous) = eligibility::retreat(&flags, index) {
            self.show_from(previous);
        }
    }

    // Unparents the card and removes the target's ring and `unmap` handler. Does nothing with no
    // card.
    fn teardown(&self) {
        let (popover, unmap) = {
            let mut state = self.state.borrow_mut();
            (state.popover.take(), state.unmap.take())
        };
        if let Some(popover) = popover {
            card::release(&popover);
        }
        if let Some((target, handler)) = unmap {
            target.disconnect(handler);
        }
        if let Some(window) = self.window.upgrade() {
            spotlight::hide(&window);
        }
    }

    // Records the walkthrough as seen only if a card showed. A slow first sync then retries later.
    fn finish(&self) {
        CURRENT.with(|current| {
            let is_self = std::ptr::eq(current.borrow().as_ptr(), self);
            if is_self {
                current.replace(std::rc::Weak::new());
            }
        });
        let record = self.records_on_finish();
        self.teardown();
        crate::onboarding::clear_running(crate::onboarding::state::Surface::CoachMarks);
        if record {
            crate::settings::ONBOARDING_COACHMARKS_SEEN.set(true);
        }
    }

    // Opens the tour on the pages no mark covered. Only the end calls it, and Skip means "no more".
    fn open_then_pages(&self) {
        // Without a window, the pages wait for the next launch.
        let Some(window) = self.window.upgrade() else {
            return;
        };
        // The pages stand in for the marks that didn't show and the walkthrough counts as seen.
        crate::settings::ONBOARDING_COACHMARKS_SEEN.set(true);
        let pages = eligibility::pages_left(self.depth, &self.state.borrow().shown_steps);
        crate::onboarding::present_tour_pages(&window, &pages);
    }

    fn records_on_finish(&self) -> bool {
        self.state.borrow().shown
    }
}

fn dim_while_shown(popover: &gtk::Popover, window: &MatrixClientWindow, target: &gtk::Widget) {
    popover.connect_map(glib::clone!(
        #[weak]
        window,
        #[weak]
        target,
        move |_| spotlight::show(&window, &target)
    ));
    popover.connect_unmap(weak!(window, move |_| spotlight::hide(&window)));
}

// The last card of a quick start also says the full tour covers the rest.
fn card_body(body: &str, ends_quick_start: bool) -> String {
    if ends_quick_start {
        format!(
            "{body}\n\n{}",
            gettextrs::gettext(
                "The Guided Tour also covers Home, tabs, reactions, threads, search, privacy, and \
                 appearance."
            )
        )
    } else {
        body.to_owned()
    }
}

fn next_label(is_last: bool) -> String {
    if is_last {
        gettextrs::gettext("Done")
    } else {
        gettextrs::gettext("Next")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onboarding::eligibility::ALL_STEPS;

    #[test]
    fn composer_card_goes_above() {
        for step in ALL_STEPS {
            let position = preferred_position(step);
            let at_the_bottom = matches!(step, CoachStep::Composer | CoachStep::ExpressionButton);
            assert_eq!(
                position == gtk::PositionType::Top,
                at_the_bottom,
                "{step:?}"
            );
        }
    }

    #[test]
    fn last_quick_card_says_more() {
        assert_eq!(card_body("Text.", false), "Text.");
        let last = card_body("Text.", true);
        assert!(last.starts_with("Text.\n\n"));
        assert!(last.len() > "Text.".len() + 20);
    }

    #[test]
    fn two_forward_labels_differ() {
        assert_ne!(next_label(true), next_label(false));
    }

    #[test]
    fn dim_layer_needs_card() {
        crate::test_support::on_x11_for_popups();
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        window.present();
        let target: gtk::Widget = window.roster_view().upcast();
        let card = card::build(&card::CardSpec {
            title: "A".to_owned(),
            body: "B".to_owned(),
            progress: None,
            dismiss: None,
            back: false,
            forward: "Next".to_owned(),
            action: None,
        });
        card::attach(&card, &target, gtk::PositionType::Bottom);
        dim_while_shown(&card.popover, &window, &target);
        assert!(!spotlight::is_shown(&window));
        card.popover.popup();
        assert!(crate::test_support::pump_until(|| card.popover.is_mapped()));
        assert!(spotlight::is_shown(&window));
        card.popover.popdown();
        assert!(crate::test_support::pump_until(|| !card
            .popover
            .is_mapped()));
        assert!(!spotlight::is_shown(&window), "dim layer removed");
        card::release(&card.popover);
        window.destroy();
    }

    #[gtk::test]
    fn armed_walk_holds_then_starts() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        let started = Rc::new(std::cell::Cell::new(None));
        let seen = started.clone();
        arm_then(&window, Depth::Full, move |_, depth| seen.set(Some(depth)));
        assert_eq!(
            crate::onboarding::running(),
            Some(crate::onboarding::state::Surface::CoachMarks)
        );
        assert_eq!(started.get(), None, "it waits");
        crate::test_support::pump_for(ARM_DELAY * 2);
        assert_eq!(started.get(), Some(Depth::Full));
        assert_eq!(crate::onboarding::running(), None, "the hold ends");

        arm_then(&window, Depth::Quick, |_, _| {});
        crate::onboarding::set_running(Some(crate::onboarding::state::Surface::Tour));
        crate::test_support::pump_for(ARM_DELAY * 2);
        assert_eq!(
            crate::onboarding::running(),
            Some(crate::onboarding::state::Surface::Tour)
        );
        window.destroy();
    }

    #[gtk::test]
    fn card_unparents_when_sequence_ends() {
        skip_without_gtk!();
        let button = gtk::Button::new();
        let popover = gtk::Popover::new();
        popover.set_parent(&button);
        assert!(popover.parent().is_some());
        let sequence = Sequence {
            state: RefCell::new(State {
                steps: vec![CoachStep::IdentityHeader],
                index: 0,
                popover: Some(popover.clone()),
                unmap: None,
                shown: true,
                shown_steps: Vec::new(),
            }),
            window: glib::WeakRef::new(),
            depth: Depth::Full,
        };
        sequence.teardown();
        assert!(popover.parent().is_none());
        sequence.teardown();
    }

    #[gtk::test]
    fn second_sequence_ends_first() {
        skip_without_gtk!();
        let sequence = |popover: Option<gtk::Popover>| {
            Rc::new(Sequence {
                state: RefCell::new(State {
                    steps: vec![CoachStep::IdentityHeader],
                    index: 0,
                    shown: popover.is_some(),
                    popover,
                    unmap: None,
                    shown_steps: Vec::new(),
                }),
                window: glib::WeakRef::new(),
                depth: Depth::Quick,
            })
        };
        let button = gtk::Button::new();
        let popover = gtk::Popover::new();
        popover.set_parent(&button);
        let first = sequence(Some(popover.clone()));
        take_over(&first);
        take_over(&first);
        assert!(first.state.borrow().popover.is_some());
        let second = sequence(None);
        take_over(&second);
        assert!(
            first.state.borrow().popover.is_none(),
            "the first card stayed"
        );
        assert!(popover.parent().is_none());
        drop(second);
        let third = sequence(None);
        take_over(&third);
    }

    #[gtk::test]
    fn sequence_without_target_ends_safely() {
        skip_without_gtk!();
        let sequence = Rc::new(Sequence {
            state: RefCell::new(State {
                steps: ALL_STEPS.to_vec(),
                index: 0,
                popover: None,
                unmap: None,
                shown: false,
                shown_steps: Vec::new(),
            }),
            window: glib::WeakRef::new(),
            depth: Depth::Full,
        });
        assert!(sequence.mapped_flags().iter().all(|mapped| !mapped));
        sequence.show_from(0);
        assert!(sequence.state.borrow().popover.is_none());
    }

    #[gtk::test]
    fn empty_sequence_records_nothing() {
        skip_without_gtk!();
        let unshown = Sequence {
            state: RefCell::new(State {
                steps: ALL_STEPS.to_vec(),
                index: 0,
                popover: None,
                unmap: None,
                shown: false,
                shown_steps: Vec::new(),
            }),
            window: glib::WeakRef::new(),
            depth: Depth::Full,
        };
        assert!(!unshown.records_on_finish(), "unshown walk not recorded");

        let shown = Sequence {
            state: RefCell::new(State {
                steps: ALL_STEPS.to_vec(),
                index: 0,
                popover: None,
                unmap: None,
                shown: true,
                shown_steps: Vec::new(),
            }),
            window: glib::WeakRef::new(),
            depth: Depth::Full,
        };
        assert!(shown.records_on_finish(), "shown walk recorded");
    }

    // Runs the real path over a window with none of its parts on screen. A quick start records and
    // opens nothing, but a full tour the user asked for opens its pages.
    #[gtk::test]
    fn empty_window_opens_tour_pages() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = crate::window::MatrixClientWindow::new(&app);
        let run = |depth: Depth| {
            crate::settings::ONBOARDING_COACHMARKS_SEEN.set(false);
            crate::onboarding::set_running(None);
            Sequence::start(&window, ALL_STEPS.to_vec(), depth);
            (
                crate::settings::ONBOARDING_COACHMARKS_SEEN.get(),
                crate::onboarding::running(),
            )
        };
        assert_eq!(
            run(Depth::Quick),
            (false, None),
            "nothing shown, nothing kept"
        );
        let (seen, running) = run(Depth::Full);
        assert!(seen, "pages replace marks");
        assert_eq!(running, Some(crate::onboarding::state::Surface::Tour));
    }
}
