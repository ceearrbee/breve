use gtk::subclass::prelude::*;
use matrix_sdk::Room;

use super::RoomObject;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum AvatarChange {
    /// URL unchanged, or the first one seen.
    Keep,
    Fetch,
    /// The room has no avatar now. Show the initials, or the other user's avatar in a DM.
    Drop,
}

/// Compares the held avatar URL with the current one. `seen` is false before the first sync pass.
pub(super) fn avatar_change(seen: bool, held: Option<&str>, now: Option<&str>) -> AvatarChange {
    if !seen || held == now {
        AvatarChange::Keep
    } else if now.is_some() {
        AvatarChange::Fetch
    } else {
        AvatarChange::Drop
    }
}

/// The room's own avatar URL, else the other user's in a DM.
pub(super) fn watched_avatar_url(
    room_url: Option<String>,
    partner_url: Option<String>,
) -> Option<String> {
    room_url.or(partner_url)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum InviteAvatarAction {
    /// Not an invite, or the settings aren't known yet.
    Keep,
    Fetch,
    /// The settings hide it, so show the initials.
    Drop,
}

/// `allowed` is `None` while the settings are unknown, and no request is sent then.
pub(super) fn invite_avatar_action(invite: bool, allowed: Option<bool>) -> InviteAvatarAction {
    match (invite, allowed) {
        (true, Some(true)) => InviteAvatarAction::Fetch,
        (true, Some(false)) => InviteAvatarAction::Drop,
        _ => InviteAvatarAction::Keep,
    }
}

impl RoomObject {
    /// The settings hide this invite's avatar, or aren't known yet. No request is sent then.
    pub(super) fn invite_avatar_hidden(&self) -> bool {
        self.is_invite() && crate::matrix::media_preview::invite_avatars_allowed() != Some(true)
    }

    pub(crate) fn follow_invite_avatar_setting(&self) {
        match invite_avatar_action(
            self.is_invite(),
            crate::matrix::media_preview::invite_avatars_allowed(),
        ) {
            InviteAvatarAction::Keep => {}
            InviteAvatarAction::Fetch => self.reload_avatar(),
            InviteAvatarAction::Drop => {
                if self.avatar().is_some() {
                    self.set_avatar(None::<gtk::gdk::Paintable>);
                }
            }
        }
    }

    /// A DM with no avatar of its own follows the other user's avatar.
    pub(super) fn follow_avatar_url(&self, room: &Room) {
        let own = room.avatar_url().map(|url| url.to_string());
        let partner = (own.is_none() && room.is_dm())
            .then(|| super::avatar::partner_avatar_url(room))
            .flatten()
            .map(|url| url.to_string());
        let now = watched_avatar_url(own, partner);
        let imp = self.imp();
        let seen = imp.avatar_url_seen.replace(true);
        let change = avatar_change(seen, imp.avatar_url.borrow().as_deref(), now.as_deref());
        imp.avatar_url.replace(now);
        if change == AvatarChange::Keep {
            return;
        }
        imp.avatar_attempts.set(0);
        imp.avatar_defer_rounds.set(0);
        if change == AvatarChange::Drop {
            self.set_avatar(None::<gtk::gdk::Paintable>);
        }
        self.fetch_avatar();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        avatar_change, invite_avatar_action, watched_avatar_url, AvatarChange, InviteAvatarAction,
    };

    #[test]
    fn dm_follows_other_person_picture() {
        let own = || Some("mxc://hs/room".to_owned());
        let partner = |n: u8| Some(format!("mxc://hs/ana{n}"));
        assert_eq!(
            watched_avatar_url(own(), partner(1)),
            own(),
            "the room picture wins"
        );
        assert_eq!(watched_avatar_url(None, partner(1)), partner(1));
        assert_eq!(watched_avatar_url(None, None), None);
        let held = watched_avatar_url(None, partner(1));
        let now = watched_avatar_url(None, partner(2));
        assert_eq!(
            avatar_change(true, held.as_deref(), now.as_deref()),
            AvatarChange::Fetch
        );
    }

    #[test]
    fn invite_picture_follows_setting() {
        assert_eq!(
            invite_avatar_action(true, Some(true)),
            InviteAvatarAction::Fetch
        );
        assert_eq!(
            invite_avatar_action(true, Some(false)),
            InviteAvatarAction::Drop
        );
    }

    #[test]
    fn invite_picture_waits_for_setting() {
        assert_eq!(invite_avatar_action(true, None), InviteAvatarAction::Keep);
    }

    #[test]
    fn non_invite_ignores_invite_setting() {
        for allowed in [None, Some(true), Some(false)] {
            assert_eq!(
                invite_avatar_action(false, allowed),
                InviteAvatarAction::Keep
            );
        }
    }

    #[test]
    fn first_seen_url_is_no_change() {
        assert_eq!(
            avatar_change(false, None, Some("mxc://a/1")),
            AvatarChange::Keep
        );
        assert_eq!(avatar_change(false, None, None), AvatarChange::Keep);
    }

    #[test]
    fn new_url_fetches_missing_drops() {
        let held = Some("mxc://a/1");
        assert_eq!(
            avatar_change(true, held, Some("mxc://a/1")),
            AvatarChange::Keep
        );
        assert_eq!(
            avatar_change(true, held, Some("mxc://a/2")),
            AvatarChange::Fetch
        );
        assert_eq!(avatar_change(true, held, None), AvatarChange::Drop);
        assert_eq!(
            avatar_change(true, None, Some("mxc://a/1")),
            AvatarChange::Fetch,
            "a first picture"
        );
        assert_eq!(avatar_change(true, None, None), AvatarChange::Keep);
    }
}
