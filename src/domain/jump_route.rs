//! How the timeline reaches a requested message. It scrolls to a loaded row, opens a timeline
//! view at the message, or walks back through older history.

use crate::domain::error_text::Reason;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// The row is loaded and visible in the timeline.
    Scroll,
    /// Open a timeline view at the message, using events from the homeserver.
    Focus,
    /// Load older history one page at a time in the open timeline.
    Walk,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Target {
    /// The row is loaded, but its event kind isn't shown in the timeline.
    pub hidden: bool,
    pub message: bool,
    /// The view shows a room's main timeline.
    pub can_focus: bool,
}

pub(crate) fn route(loaded: bool, target: Target) -> Route {
    if loaded {
        Route::Scroll
    } else if !target.hidden && target.message && target.can_focus {
        Route::Focus
    } else {
        Route::Walk
    }
}

/// The timeline stays as it was when a message view can't open.
pub(crate) fn focus_failure(reason: Option<Reason>) -> String {
    match reason {
        Some(Reason::NotFound) => {
            gettextrs::gettext("Your homeserver can't find that message. It may have been deleted.")
        }
        Some(Reason::Forbidden | Reason::ReadRefused) => {
            gettextrs::gettext("You can't read that part of this conversation's history.")
        }
        _ => gettextrs::gettext("Couldn't load that message right now. Try again."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loaded_row_scrolls() {
        assert_eq!(
            route(
                true,
                Target {
                    hidden: false,
                    message: true,
                    can_focus: true
                }
            ),
            Route::Scroll
        );
        assert_eq!(
            route(
                true,
                Target {
                    hidden: false,
                    message: false,
                    can_focus: false
                }
            ),
            Route::Scroll
        );
    }

    #[test]
    fn unloaded_message_opens_view() {
        assert_eq!(
            route(
                false,
                Target {
                    hidden: false,
                    message: true,
                    can_focus: true
                }
            ),
            Route::Focus
        );
    }

    #[test]
    fn hidden_kind_walks() {
        // The walk finds the hidden kind right away, without a request.
        assert_eq!(
            route(
                false,
                Target {
                    hidden: true,
                    message: true,
                    can_focus: true
                }
            ),
            Route::Walk
        );
    }

    #[test]
    fn saved_or_unfocusable_target_walks() {
        // A saved position stays in the open timeline.
        assert_eq!(
            route(
                false,
                Target {
                    hidden: false,
                    message: false,
                    can_focus: true
                }
            ),
            Route::Walk
        );
        // A thread, or a view with no room, walks.
        assert_eq!(
            route(
                false,
                Target {
                    hidden: false,
                    message: true,
                    can_focus: false
                }
            ),
            Route::Walk
        );
    }

    #[test]
    fn view_failure_says_why() {
        let missing = focus_failure(Some(Reason::NotFound));
        assert!(missing.contains("can't find"), "{missing}");
        let refused = focus_failure(Some(Reason::Forbidden));
        assert!(refused.contains("can't read"), "{refused}");
        let other = focus_failure(None);
        assert!(other.contains("Try again"), "{other}");
        assert_ne!(missing, refused);
        assert_ne!(missing, other);
    }
}
