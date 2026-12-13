//! Pure rules of the buddy list: row mode and empty states, from unread state and tags.

/// `Full` is two lines, `Rest` one dim line, `Names` the name alone, `Icons` the avatar alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Full,
    Rest,
    Names,
    Icons,
}

/// `Full` for an unread, favorite or open room, else `Rest`. Age doesn't set the
/// size. The collapse stage wins over every signal.
pub(super) fn row_mode(
    stage: RowStage,
    has_unread: bool,
    is_favourite: bool,
    is_open: bool,
) -> Mode {
    match stage {
        RowStage::Icons => Mode::Icons,
        RowStage::Names => Mode::Names,
        RowStage::Rows if has_unread || is_favourite || is_open => Mode::Full,
        RowStage::Rows => Mode::Rest,
    }
}

pub(super) fn is_preview_visible(stage: RowStage, resting: bool, preview: &str) -> bool {
    stage == RowStage::Rows && !resting && !preview.is_empty()
}

pub(super) fn is_second_line_visible(preview: bool, badge: bool, mute_below: bool) -> bool {
    preview || badge || mute_below
}

pub(super) fn mute_on_first_line(mode: Mode) -> bool {
    mode == Mode::Rest
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum RowStage {
    #[default]
    Rows,
    Names,
    Icons,
}

thread_local! {
    // Read by each row at bind. One value covers the whole list and rows get no signal.
    static ROW_STAGE: std::cell::Cell<RowStage> = const { std::cell::Cell::new(RowStage::Rows) };
}

pub(super) fn stage() -> RowStage {
    ROW_STAGE.with(std::cell::Cell::get)
}

pub(super) fn set_row_stage(stage: RowStage) {
    ROW_STAGE.with(|held| held.set(stage));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RosterEmptiness {
    Populated,
    /// Room list not loaded yet, so don't greet the account as new.
    Loading,
    FirstRun,
    FilteredEmpty,
}

/// `FirstRun` applies only with no filter, which keeps the welcome page from hiding a filtered
/// list.
pub(super) fn roster_emptiness(
    total_items: u32,
    search_active: bool,
    showing_all: bool,
    list_loaded: bool,
) -> RosterEmptiness {
    if total_items > 0 {
        RosterEmptiness::Populated
    } else if search_active || !showing_all {
        RosterEmptiness::FilteredEmpty
    } else if list_loaded {
        RosterEmptiness::FirstRun
    } else {
        RosterEmptiness::Loading
    }
}

/// Only the sections layout counts invites, while unified and tree leave them to Requests.
pub(super) fn listed_total(
    layout: crate::settings::RosterLayout,
    invites: u32,
    unified: u32,
    sections: u32,
) -> u32 {
    use crate::settings::RosterLayout;
    match layout {
        RosterLayout::Sections => invites + sections,
        RosterLayout::Unified => unified,
        RosterLayout::Tree => sections,
    }
}

pub(super) fn first_run_description(requests: u32) -> String {
    if requests == 0 {
        gettextrs::gettext("Start a conversation or find a room. Your conversations appear here.")
    } else {
        crate::support::i18n::ngettext(
            "You have a request waiting. Open Requests to answer it.",
            "You have {n} requests waiting. Open Requests to answer them.",
            requests,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_layout_alone_counts_invites() {
        use crate::settings::RosterLayout::{Sections, Tree, Unified};
        assert_eq!(listed_total(Sections, 1, 0, 0), 1);
        assert_eq!(
            listed_total(Unified, 1, 0, 0),
            0,
            "invite alone counts zero"
        );
        assert_eq!(listed_total(Tree, 1, 0, 0), 0);
        assert_eq!(listed_total(Unified, 1, 4, 3), 4);
        assert_eq!(listed_total(Tree, 2, 4, 3), 3);
    }

    #[test]
    fn first_run_text_names_requests() {
        assert!(!first_run_description(0).contains("Requests"));
        assert!(first_run_description(1).contains("Open Requests"));
        assert!(first_run_description(3).contains("3 requests"));
    }

    #[test]
    fn second_line_appears_while_marked() {
        assert!(!is_second_line_visible(false, false, false));
        assert!(is_second_line_visible(true, false, false));
        assert!(
            is_second_line_visible(false, true, false),
            "names stage keeps badge"
        );
        assert!(is_second_line_visible(false, false, true));
    }

    #[test]
    fn resting_row_mute_beside_name() {
        assert!(mute_on_first_line(Mode::Rest));
        for mode in [Mode::Full, Mode::Names, Mode::Icons] {
            assert!(!mute_on_first_line(mode), "{mode:?}");
        }
    }

    #[test]
    fn emptiness_splits_first_run_filtered() {
        assert_eq!(
            roster_emptiness(3, false, true, true),
            RosterEmptiness::Populated
        );
        assert_eq!(
            roster_emptiness(1, true, false, false),
            RosterEmptiness::Populated
        );
        assert_eq!(
            roster_emptiness(0, false, true, true),
            RosterEmptiness::FirstRun
        );
        assert_eq!(
            roster_emptiness(0, true, true, true),
            RosterEmptiness::FilteredEmpty
        );
        assert_eq!(
            roster_emptiness(0, false, false, true),
            RosterEmptiness::FilteredEmpty
        );
    }

    #[test]
    fn empty_list_before_load_loading() {
        assert_eq!(
            roster_emptiness(0, false, true, false),
            RosterEmptiness::Loading
        );
        assert_eq!(
            roster_emptiness(0, true, true, false),
            RosterEmptiness::FilteredEmpty
        );
    }

    #[test]
    fn full_mode_only_for_attention() {
        assert_eq!(row_mode(RowStage::Rows, true, false, false), Mode::Full); // unread
        assert_eq!(row_mode(RowStage::Rows, false, true, false), Mode::Full); // favorite
        assert_eq!(row_mode(RowStage::Rows, false, false, true), Mode::Full); // open
        assert_eq!(row_mode(RowStage::Rows, false, false, false), Mode::Rest); // read, closed
    }

    #[test]
    fn preview_only_in_full_row() {
        assert!(is_preview_visible(RowStage::Rows, false, "a: b"));
        assert!(!is_preview_visible(RowStage::Rows, false, ""));
        assert!(!is_preview_visible(RowStage::Rows, true, "a: b"));
        assert!(!is_preview_visible(RowStage::Names, false, "a: b"));
        assert!(!is_preview_visible(RowStage::Icons, false, "a: b"));
    }

    #[test]
    fn names_stage_beats_every_signal() {
        assert_eq!(row_mode(RowStage::Names, true, true, true), Mode::Names);
        assert_eq!(row_mode(RowStage::Names, false, false, false), Mode::Names);
    }

    #[test]
    fn avatars_stage_overrides_all_signals() {
        assert_eq!(row_mode(RowStage::Icons, true, true, true), Mode::Icons);
        assert_eq!(row_mode(RowStage::Icons, false, false, false), Mode::Icons);
    }
}
