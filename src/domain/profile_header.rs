//! Picks the name and avatar a profile shows, from the room's member event, the account profile
//! and the nickname. Names arrive cleaned by `matrix::names::shown_name`.

/// Membership in the room the profile was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Membership {
    Join,
    Invite,
    Knock,
    Leave,
    Ban,
}

impl Membership {
    // Join and knock events carry the name and avatar the user chose here. The inviter
    // writes an invite event, and a leave or ban event can keep an old profile, or none.
    fn has_room_profile(self) -> bool {
        matches!(self, Self::Join | Self::Knock)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Profile {
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Caption {
    None,
    InThisRoom,
    YourName,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProfileHeader {
    /// `None` when no name is known, in which case the caller shows the localpart.
    pub header_name: Option<String>,
    /// `None` shows initials.
    pub header_avatar: Option<String>,
    pub caption: Caption,
    /// The name in the room. It is set only when the header shows a nickname instead.
    pub room_name_row: Option<String>,
    /// Set when the account profile differs from the header. Its avatar is `None` if the
    /// account has none.
    pub account_row: Option<Profile>,
}

/// `account` is `None` when the homeserver did not return the profile. `member` is `None`
/// when the room has no member event for the user.
pub(crate) fn profile_header(
    account: Option<&Profile>,
    member: Option<(Membership, &Profile)>,
    nickname: Option<&str>,
) -> ProfileHeader {
    let room = member
        .filter(|(membership, _)| membership.has_room_profile())
        .map(|(_, profile)| profile);
    let main = room.or(account);
    let header_avatar = main.and_then(|profile| profile.avatar_url.clone());
    let main_name = main.and_then(|profile| profile.name.clone());
    let nickname = nickname.map(str::trim).filter(|name| !name.is_empty());
    let header_name = nickname
        .map(ToOwned::to_owned)
        .or_else(|| main_name.clone());

    let account_row = account
        .filter(|account| account.name != header_name || account.avatar_url != header_avatar)
        .filter(|account| account.name.is_some() || account.avatar_url.is_some())
        .cloned();
    let room_name_row = room
        .and(nickname)
        .and(room.and_then(|profile| profile.name.clone()))
        .filter(|name| Some(name) != account.and_then(|profile| profile.name.as_ref()))
        .filter(|name| Some(name.as_str()) != nickname);
    let caption = if nickname.is_some() {
        Caption::YourName
    } else if account_row.is_some() && room.is_some() {
        Caption::InThisRoom
    } else {
        Caption::None
    };
    ProfileHeader {
        header_name,
        header_avatar,
        caption,
        room_name_row,
        account_row,
    }
}

/// Uses the name chosen in this room, else the localpart of the user ID. Never the
/// nickname, which only the local user sees.
pub(crate) fn pill_name(member: Option<(Membership, &Profile)>, user_id: &str) -> String {
    member
        .filter(|(membership, _)| membership.has_room_profile())
        .and_then(|(_, profile)| profile.name.clone())
        .unwrap_or_else(|| {
            let local = user_id.strip_prefix('@').unwrap_or(user_id);
            local
                .split_once(':')
                .map_or(local, |(local, _)| local)
                .to_owned()
        })
}

#[cfg(test)]
mod tests {
    use super::{pill_name, profile_header, Caption, Membership, Profile};

    #[test]
    fn pill_name_room_then_localpart() {
        let member = profile(Some("Alice (work)"), None);
        assert_eq!(
            pill_name(Some((Membership::Join, &member)), "@alice:example.org"),
            "Alice (work)"
        );
        assert_eq!(
            pill_name(Some((Membership::Invite, &member)), "@alice:example.org"),
            "alice",
            "inviter wrote invite name"
        );
        assert_eq!(
            pill_name(
                Some((Membership::Join, &profile(None, None))),
                "@alice:example.org"
            ),
            "alice"
        );
        assert_eq!(pill_name(None, "@alice:example.org"), "alice");
    }

    fn profile(name: Option<&str>, avatar: Option<&str>) -> Profile {
        Profile {
            name: name.map(ToOwned::to_owned),
            avatar_url: avatar.map(ToOwned::to_owned),
        }
    }

    #[test]
    fn same_room_profile_one_header() {
        let account = profile(Some("Alice"), Some("mxc://a/1"));
        let got = profile_header(Some(&account), Some((Membership::Join, &account)), None);
        assert_eq!(got.header_name.as_deref(), Some("Alice"));
        assert_eq!(got.header_avatar.as_deref(), Some("mxc://a/1"));
        assert_eq!(got.account_row, None);
        assert_eq!(got.caption, Caption::None);
    }

    #[test]
    fn room_name_heads_account_below() {
        let account = profile(Some("Alice"), Some("mxc://a/1"));
        let member = profile(Some("Alice (work)"), Some("mxc://a/1"));
        let got = profile_header(Some(&account), Some((Membership::Join, &member)), None);
        assert_eq!(got.header_name.as_deref(), Some("Alice (work)"));
        assert_eq!(got.account_row, Some(account));
        assert_eq!(got.caption, Caption::InThisRoom);
    }

    #[test]
    fn room_avatar_heads_account_below() {
        let account = profile(Some("Alice"), Some("mxc://a/1"));
        let member = profile(Some("Alice"), Some("mxc://a/2"));
        let got = profile_header(Some(&account), Some((Membership::Join, &member)), None);
        assert_eq!(got.header_avatar.as_deref(), Some("mxc://a/2"));
        assert_eq!(
            got.account_row.and_then(|row| row.avatar_url).as_deref(),
            Some("mxc://a/1")
        );
    }

    #[test]
    fn no_room_avatar_shows_initials() {
        let account = profile(Some("Alice"), Some("mxc://a/1"));
        let member = profile(Some("Alice"), None);
        let got = profile_header(Some(&account), Some((Membership::Join, &member)), None);
        assert_eq!(got.header_avatar, None);
        assert_eq!(
            got.account_row.and_then(|row| row.avatar_url).as_deref(),
            Some("mxc://a/1")
        );
    }

    #[test]
    fn avatarless_account_gives_avatarless_row() {
        let account = profile(Some("Alice"), None);
        let member = profile(Some("Alice (work)"), Some("mxc://a/2"));
        let row = profile_header(Some(&account), Some((Membership::Join, &member)), None)
            .account_row
            .expect("the names differ");
        assert_eq!(row.avatar_url, None);
        assert_eq!(row.name.as_deref(), Some("Alice"));
    }

    #[test]
    fn knock_has_room_profile() {
        let account = profile(Some("Alice"), None);
        let member = profile(Some("Alice (bridge)"), None);
        let got = profile_header(Some(&account), Some((Membership::Knock, &member)), None);
        assert_eq!(got.header_name.as_deref(), Some("Alice (bridge)"));
    }

    // The inviter writes the invite event. Its name can be anything.
    #[test]
    fn invite_ignores_forged_name() {
        let account = profile(Some("Alice"), None);
        let forged = profile(Some("Admin"), None);
        let got = profile_header(Some(&account), Some((Membership::Invite, &forged)), None);
        assert_eq!(got.header_name.as_deref(), Some("Alice"));
    }

    #[test]
    fn left_or_banned_header_from_account() {
        let account = profile(Some("Alice"), Some("mxc://a/1"));
        let stale = profile(Some("Old name"), None);
        for membership in [Membership::Leave, Membership::Ban] {
            let got = profile_header(Some(&account), Some((membership, &stale)), None);
            assert_eq!(got.header_name.as_deref(), Some("Alice"));
            assert_eq!(got.header_avatar.as_deref(), Some("mxc://a/1"));
            assert_eq!(got.account_row, None);
        }
    }

    #[test]
    fn no_member_event_uses_account() {
        let account = profile(Some("Alice"), Some("mxc://a/1"));
        let got = profile_header(Some(&account), None, None);
        assert_eq!(got.header_name.as_deref(), Some("Alice"));
        assert_eq!(got.account_row, None);
    }

    #[test]
    fn nickname_heads_others_below() {
        let account = profile(Some("Alice"), None);
        let member = profile(Some("Alice (work)"), None);
        let got = profile_header(
            Some(&account),
            Some((Membership::Join, &member)),
            Some("Mum"),
        );
        assert_eq!(got.header_name.as_deref(), Some("Mum"));
        assert_eq!(got.caption, Caption::YourName);
        assert_eq!(got.room_name_row.as_deref(), Some("Alice (work)"));
        assert_eq!(
            got.account_row.and_then(|row| row.name).as_deref(),
            Some("Alice")
        );
    }

    #[test]
    fn nickname_no_room_row() {
        let account = profile(Some("Alice"), None);
        let got = profile_header(
            Some(&account),
            Some((Membership::Join, &account)),
            Some("Mum"),
        );
        assert_eq!(got.room_name_row, None);
        assert!(got.account_row.is_some(), "nickname hides account name");
    }

    #[test]
    fn blank_nickname_counts_as_none() {
        let account = profile(Some("Alice"), None);
        let got = profile_header(Some(&account), None, Some("  "));
        assert_eq!(got.header_name.as_deref(), Some("Alice"));
        assert_eq!(got.caption, Caption::None);
    }

    #[test]
    fn failed_account_uses_room_profile() {
        let member = profile(Some("Alice (work)"), Some("mxc://a/2"));
        let got = profile_header(None, Some((Membership::Join, &member)), None);
        assert_eq!(got.header_name.as_deref(), Some("Alice (work)"));
        assert_eq!(got.account_row, None);
        assert_eq!(got.caption, Caption::None);
    }

    #[test]
    fn empty_account_gives_no_row() {
        let member = profile(Some("Alice (work)"), None);
        let got = profile_header(
            Some(&Profile::default()),
            Some((Membership::Join, &member)),
            None,
        );
        assert_eq!(got.account_row, None);
    }

    #[test]
    fn nothing_known_has_no_name() {
        let got = profile_header(None, None, None);
        assert_eq!(got.header_name, None);
        assert_eq!(got.header_avatar, None);
        assert_eq!(got.caption, Caption::None);
    }
}
