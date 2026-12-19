//! Which coach marks can run, which comes next and which tour pages follow. The runner passes
//! on-screen flags to [`advance`] and the steps it showed to [`pages_left`].

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CoachStep {
    BuddyList,
    IconStrip,
    SearchField,
    SortOrder,
    NewConversation,
    IdentityHeader,
    /// Shows only while this device has no recovery key, and the mark skips itself after that.
    RecoveryKey,
    Presence,
    HomeSpaces,
    HomeWaiting,
    HomePeople,
    RoomSearch,
    PanelsButton,
    RoomMenu,
    Composer,
    ExpressionButton,
    MainMenu,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Depth {
    /// First things to find, plus the banner that creates a recovery key if this device has none.
    Quick,
    /// Each part of the window, then a page for each part that no coach mark covered.
    Full,
}

pub(crate) const QUICK_STEPS: [CoachStep; 6] = [
    CoachStep::BuddyList,
    CoachStep::NewConversation,
    CoachStep::SearchField,
    CoachStep::IdentityHeader,
    CoachStep::RecoveryKey,
    CoachStep::MainMenu,
];

pub(crate) const HOME_STEPS: [CoachStep; 3] = [
    CoachStep::HomeSpaces,
    CoachStep::HomeWaiting,
    CoachStep::HomePeople,
];

pub(crate) const CONVERSATION_STEPS: [CoachStep; 5] = [
    CoachStep::RoomSearch,
    CoachStep::PanelsButton,
    CoachStep::RoomMenu,
    CoachStep::Composer,
    CoachStep::ExpressionButton,
];

/// Every coach mark in full-tour order: the quick start, then the rest of the buddy list, Home and
/// a conversation.
pub(crate) const ALL_STEPS: [CoachStep; 17] = [
    CoachStep::BuddyList,
    CoachStep::NewConversation,
    CoachStep::SearchField,
    CoachStep::IdentityHeader,
    CoachStep::RecoveryKey,
    CoachStep::MainMenu,
    CoachStep::IconStrip,
    CoachStep::SortOrder,
    CoachStep::Presence,
    CoachStep::HomeSpaces,
    CoachStep::HomeWaiting,
    CoachStep::HomePeople,
    CoachStep::RoomSearch,
    CoachStep::PanelsButton,
    CoachStep::RoomMenu,
    CoachStep::Composer,
    CoachStep::ExpressionButton,
];

/// Tour chapters in order, one per part of Breve. Each has a catalog page after the overview.
pub(crate) const CHAPTERS: [&str; 21] = [
    "buddy-list",
    "rail",
    "fold",
    "account",
    "home",
    "start",
    "windows-and-tabs",
    "panels",
    "composer",
    "expression",
    "attachments",
    "reactions",
    "threads",
    "find",
    "people",
    "room-settings",
    "encryption",
    "notifications",
    "make-it-yours",
    "words",
    "help",
];

pub(crate) const OVERVIEW: &str = "overview";

impl Depth {
    pub(crate) fn steps(self) -> &'static [CoachStep] {
        match self {
            Self::Quick => &QUICK_STEPS,
            Self::Full => &ALL_STEPS,
        }
    }
}

/// What the page beside the buddy list shows: a conversation, Home, or neither. A docked
/// conversation has its own tab strip, which makes docked and tabbed the same case.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChatPlacement {
    ThisWindow,
    Home,
    /// The conversation is in a separate window, or nothing is open at all.
    Elsewhere,
}

pub(crate) struct UiState {
    pub(crate) narrow: bool,
    pub(crate) list_collapsed: bool,
    pub(crate) chat: ChatPlacement,
}

impl CoachStep {
    // Whether `ui` can show this coach mark. False is final for this launch. The runner also asks
    // the widget, as the layout can change.
    const fn fits(self, ui: &UiState) -> bool {
        match self {
            Self::BuddyList
            | Self::IdentityHeader
            | Self::RecoveryKey
            | Self::SearchField
            | Self::SortOrder
            | Self::Presence
            | Self::NewConversation => !ui.list_collapsed,
            // Each belongs to a conversation open in this window.
            Self::RoomSearch
            | Self::PanelsButton
            | Self::RoomMenu
            | Self::Composer
            | Self::ExpressionButton => matches!(ui.chat, ChatPlacement::ThisWindow),
            Self::HomeSpaces | Self::HomeWaiting | Self::HomePeople => {
                matches!(ui.chat, ChatPlacement::Home)
            }
            Self::IconStrip | Self::MainMenu => true,
        }
    }

    const fn tour_page(self) -> &'static str {
        match self {
            Self::BuddyList | Self::SearchField | Self::SortOrder => "buddy-list",
            Self::IconStrip => "rail",
            Self::NewConversation => "start",
            Self::IdentityHeader | Self::Presence => "account",
            Self::RecoveryKey => "encryption",
            Self::HomeSpaces | Self::HomeWaiting | Self::HomePeople => "home",
            Self::RoomSearch | Self::PanelsButton | Self::RoomMenu => "panels",
            Self::Composer => "composer",
            Self::ExpressionButton => "expression",
            Self::MainMenu => "help",
        }
    }
}

/// The coach marks to run, in order. Empty after the user has seen them, and in a narrow window
/// where the buddy list collapses. A coach mark at a zero-width widget is worse than none.
pub(crate) fn eligible_steps(ui: &UiState, depth: Depth, seen: bool) -> Vec<CoachStep> {
    if seen || ui.narrow {
        return Vec::new();
    }
    depth
        .steps()
        .iter()
        .copied()
        .filter(|step| step.fits(ui))
        .collect()
}

/// Tour pages after the coach marks of `depth` end. A quick start gets a page for each quick mark
/// that didn't show, except the recovery key, whose banner is absent while recovery is on. A full
/// tour gets each chapter no mark covered, or the overview if none showed.
pub(crate) fn pages_left(depth: Depth, shown: &[CoachStep]) -> Vec<&'static str> {
    let covered: Vec<&str> = shown.iter().map(|step| step.tour_page()).collect();
    let mut pages: Vec<&'static str> = Vec::new();
    match depth {
        Depth::Quick => {
            let taught = QUICK_STEPS
                .iter()
                .filter(|step| **step != CoachStep::RecoveryKey);
            for page in taught.map(|step| step.tour_page()) {
                if !covered.contains(&page) && !pages.contains(&page) {
                    pages.push(page);
                }
            }
        }
        Depth::Full => {
            if shown.is_empty() {
                pages.push(OVERVIEW);
            }
            pages.extend(CHAPTERS.iter().filter(|page| !covered.contains(page)));
        }
    }
    pages
}

/// Index of the next coach mark at or after `from` whose widget is on screen, or `None`.
/// `mapped[i]` says whether the widget of `steps[i]` is on screen, and steps past the end of
/// `mapped` count as off screen.
pub(crate) fn advance(steps: &[CoachStep], mapped: &[bool], from: usize) -> Option<usize> {
    (from..steps.len()).find(|index| mapped.get(*index).copied().unwrap_or(false))
}

/// Index of the last coach mark before `from` whose widget is on screen, or `None`.
pub(crate) fn retreat(mapped: &[bool], from: usize) -> Option<usize> {
    (0..from)
        .rev()
        .find(|index| mapped.get(*index).copied().unwrap_or(false))
}

/// Position and total of the coach mark at `index` among those on screen, counting from one.
/// A coach mark that the layout removes leaves no gap in the numbers.
pub(crate) fn progress(mapped: &[bool], index: usize) -> (usize, usize) {
    let total = mapped.iter().filter(|on_screen| **on_screen).count();
    let position = mapped
        .iter()
        .take(index + 1)
        .filter(|on_screen| **on_screen)
        .count();
    (position, total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(chat: ChatPlacement) -> UiState {
        UiState {
            narrow: false,
            list_collapsed: false,
            chat,
        }
    }

    #[test]
    fn advance_skips_unmapped_widget() {
        let steps = ALL_STEPS.to_vec();
        let mapped = [true, false, true, true];
        assert_eq!(advance(&steps, &mapped, 0), Some(0));
        assert_eq!(advance(&steps, &mapped, 1), Some(2));
    }

    #[test]
    fn advance_stops_when_none_mapped() {
        let steps = ALL_STEPS.to_vec();
        assert_eq!(advance(&steps, &[true, false, false, false], 1), None);
    }

    #[test]
    fn advance_past_last_stops() {
        let steps = ALL_STEPS.to_vec();
        assert_eq!(advance(&steps, &[true; 16], steps.len()), None);
    }

    #[test]
    fn advance_short_flags_stops() {
        let steps = ALL_STEPS.to_vec();
        assert_eq!(advance(&steps, &[], 0), None);
        assert_eq!(advance(&steps, &[true], 1), None);
    }

    #[test]
    fn retreat_skips_unmapped_widget() {
        let mapped = [true, false, true, true];
        assert_eq!(retreat(&mapped, 3), Some(2));
        assert_eq!(retreat(&mapped, 2), Some(0));
    }

    #[test]
    fn retreat_from_first_stops() {
        assert_eq!(retreat(&[true, true], 0), None);
        assert_eq!(retreat(&[false, true], 1), None);
    }

    #[test]
    fn progress_counts_on_screen_steps() {
        let mapped = [true, false, true, true];
        assert_eq!(progress(&mapped, 0), (1, 3));
        assert_eq!(progress(&mapped, 2), (2, 3));
        assert_eq!(progress(&mapped, 3), (3, 3));
    }

    #[test]
    fn single_step_counts_one() {
        assert_eq!(progress(&[false, true, false], 1), (1, 1));
    }

    #[test]
    fn full_tour_begins_quick_start() {
        assert_eq!(&ALL_STEPS[..QUICK_STEPS.len()], &QUICK_STEPS);
    }

    #[test]
    fn quick_start_same_everywhere() {
        for chat in [
            ChatPlacement::ThisWindow,
            ChatPlacement::Home,
            ChatPlacement::Elsewhere,
        ] {
            assert_eq!(
                eligible_steps(&with(chat), Depth::Quick, false),
                QUICK_STEPS.to_vec()
            );
        }
    }

    #[test]
    fn conversation_adds_steps_hides_home() {
        let steps = eligible_steps(&with(ChatPlacement::ThisWindow), Depth::Full, false);
        for step in CONVERSATION_STEPS {
            assert!(steps.contains(&step), "{step:?}");
        }
        assert!(!steps.contains(&CoachStep::HomeWaiting));
    }

    #[test]
    fn full_tour_has_home_conversation() {
        let at = |step| ALL_STEPS.iter().position(|s| *s == step);
        for walk in [&HOME_STEPS[..], &CONVERSATION_STEPS[..]] {
            let places: Vec<_> = walk.iter().map(|step| at(*step)).collect();
            assert!(places.iter().all(Option::is_some), "{walk:?}");
            assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{walk:?}");
        }
    }

    #[test]
    fn home_adds_steps_hides_conversation() {
        let steps = eligible_steps(&with(ChatPlacement::Home), Depth::Full, false);
        assert!(steps.contains(&CoachStep::HomeSpaces));
        assert!(steps.contains(&CoachStep::HomeWaiting));
        assert!(steps.contains(&CoachStep::HomePeople));
        assert!(!steps.contains(&CoachStep::Composer));
    }

    #[test]
    fn collapsed_list_offers_strip_and_menu() {
        let mut ui = with(ChatPlacement::Elsewhere);
        ui.list_collapsed = true;
        assert_eq!(
            eligible_steps(&ui, Depth::Full, false),
            vec![CoachStep::MainMenu, CoachStep::IconStrip]
        );
        assert_eq!(
            eligible_steps(&ui, Depth::Quick, false),
            vec![CoachStep::MainMenu]
        );
    }

    #[test]
    fn narrow_window_no_coach_marks() {
        let mut ui = with(ChatPlacement::ThisWindow);
        ui.narrow = true;
        assert!(eligible_steps(&ui, Depth::Full, false).is_empty());
    }

    #[test]
    fn sequence_runs_only_once() {
        assert!(eligible_steps(&with(ChatPlacement::ThisWindow), Depth::Full, true).is_empty());
    }

    #[test]
    fn every_step_names_chapter() {
        for step in ALL_STEPS {
            assert!(CHAPTERS.contains(&step.tour_page()), "{step:?}");
        }
    }

    #[test]
    fn quick_all_shown_no_page() {
        assert!(pages_left(Depth::Quick, &QUICK_STEPS).is_empty());
    }

    // The recovery key adds no page: where recovery is on, it has nothing to teach.
    #[test]
    fn quick_unseen_opens_four_pages() {
        assert_eq!(
            pages_left(Depth::Quick, &[]),
            vec!["buddy-list", "start", "account", "help"]
        );
    }

    #[test]
    fn skipped_recovery_adds_no_page() {
        let shown: Vec<_> = QUICK_STEPS
            .into_iter()
            .filter(|step| *step != CoachStep::RecoveryKey)
            .collect();
        assert!(pages_left(Depth::Quick, &shown).is_empty());
    }

    #[test]
    fn recovery_needs_only_buddy_list() {
        for chat in [
            ChatPlacement::ThisWindow,
            ChatPlacement::Home,
            ChatPlacement::Elsewhere,
        ] {
            let steps = eligible_steps(&with(chat), Depth::Quick, false);
            assert!(steps.contains(&CoachStep::RecoveryKey), "{chat:?}");
        }
        let mut ui = with(ChatPlacement::Home);
        ui.list_collapsed = true;
        assert!(!eligible_steps(&ui, Depth::Full, false).contains(&CoachStep::RecoveryKey));
        assert_eq!(CoachStep::RecoveryKey.tour_page(), "encryption");
    }

    #[test]
    fn full_unseen_opens_all_pages() {
        let pages = pages_left(Depth::Full, &[]);
        assert_eq!(pages[0], OVERVIEW);
        assert_eq!(&pages[1..], &CHAPTERS);
    }

    #[test]
    fn full_tour_skips_covered_chapters() {
        let shown = [
            CoachStep::BuddyList,
            CoachStep::SearchField,
            CoachStep::HomeWaiting,
            CoachStep::MainMenu,
        ];
        let pages = pages_left(Depth::Full, &shown);
        for page in ["buddy-list", "home", "help", OVERVIEW] {
            assert!(!pages.contains(&page), "{page}");
        }
        for page in ["fold", "reactions", "find", "make-it-yours", "words"] {
            assert!(pages.contains(&page), "{page}");
        }
    }
}
