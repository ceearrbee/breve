//! Picks the page of a loading list (loading, failed, empty, no match or the list) so a slow
//! homeserver doesn't read as an empty room. Stacks name their pages with [`Page::name`].

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Phase {
    #[default]
    Loading,
    Loaded,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    List,
    Loading,
    Failed,
    Empty,
    NoMatch,
}

impl Page {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Loading => "loading",
            Self::Failed => "failed",
            Self::Empty => "empty",
            Self::NoMatch => "nomatch",
        }
    }
}

/// Rows on screen always win. A reload that runs or fails keeps the visible rows.
pub(crate) fn page(phase: Phase, visible: u32, searching: bool) -> Page {
    if visible > 0 {
        return Page::List;
    }
    match phase {
        Phase::Loading => Page::Loading,
        Phase::Failed => Page::Failed,
        Phase::Loaded if searching => Page::NoMatch,
        Phase::Loaded => Page::Empty,
    }
}

pub(crate) fn show(stack: &gtk::Stack, phase: Phase, visible: u32, searching: bool) {
    stack.set_visible_child_name(page(phase, visible, searching).name());
}

#[cfg(test)]
mod tests {
    use super::{page, Page, Phase};

    #[test]
    fn visible_row_shows_list() {
        for phase in [Phase::Loading, Phase::Loaded, Phase::Failed] {
            assert_eq!(page(phase, 1, false), Page::List);
            assert_eq!(page(phase, 3, true), Page::List);
        }
    }

    #[test]
    fn loading_list_not_empty() {
        assert_eq!(page(Phase::Loading, 0, false), Page::Loading);
        assert_eq!(page(Phase::Loading, 0, true), Page::Loading);
    }

    #[test]
    fn failure_is_not_empty_room() {
        assert_eq!(page(Phase::Failed, 0, false), Page::Failed);
    }

    #[test]
    fn unmatched_search_not_empty() {
        assert_eq!(page(Phase::Loaded, 0, true), Page::NoMatch);
        assert_eq!(page(Phase::Loaded, 0, false), Page::Empty);
    }

    #[test]
    fn pages_have_own_names() {
        let names = [
            Page::List,
            Page::Loading,
            Page::Failed,
            Page::Empty,
            Page::NoMatch,
        ]
        .map(Page::name);
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
    }
}
