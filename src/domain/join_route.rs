//! Where a room alias or ID goes, for a `matrix:` link, a `matrix.to` link and `/join`. A room the
//! account holds opens. Any other room asks first, on the sheet before a join.

use crate::domain::directory::Membership;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    /// The room opens. An invite shows its own prompt, which leads to the sheet.
    Open,
    Sheet,
}

/// `held` is `None` for a room the store doesn't know.
pub(crate) fn route(held: Option<Membership>) -> Route {
    match held {
        Some(Membership::Join | Membership::Invite) => Route::Open,
        // A room that the account left, was banned from or knocked on isn't a conversation.
        Some(Membership::Knock | Membership::Leave | Membership::Ban) | None => Route::Sheet,
    }
}

#[cfg(test)]
mod tests {
    use super::{route, Route};
    use crate::domain::directory::Membership;

    #[test]
    fn joined_room_opens() {
        assert_eq!(route(Some(Membership::Join)), Route::Open);
    }

    #[test]
    fn invite_opens_prompt_not_join() {
        assert_eq!(route(Some(Membership::Invite)), Route::Open);
    }

    #[test]
    fn unknown_room_shows_sheet() {
        assert_eq!(route(None), Route::Sheet);
    }

    #[test]
    fn left_banned_knocked_opens_sheet() {
        for held in [Membership::Leave, Membership::Ban, Membership::Knock] {
            assert_eq!(route(Some(held)), Route::Sheet, "{held:?}");
        }
    }
}
