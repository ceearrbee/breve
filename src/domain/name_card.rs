//! Name card of a sender: its text lines and buttons.

use crate::domain::profile_header::{pill_name, profile_header, Membership, Profile};
use crate::matrix::{MemberProfile, ProfileField};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Buttons {
    pub message: bool,
    pub mention: bool,
    pub profile: bool,
}

/// Message needs another user; Mention needs a joined room to write in.
pub(crate) fn buttons(own: bool, joined: bool) -> Buttons {
    Buttons {
        message: !own,
        mention: joined,
        profile: true,
    }
}

/// The user ID shows beside these lines, unchanged.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Lines {
    pub name: String,
    pub role: Option<String>,
    pub status: Option<String>,
    pub time: Option<String>,
}

/// The name comes from the room profile for a member, else from the account profile.
pub(crate) fn card_lines(
    member: Option<&MemberProfile>,
    account: &Profile,
    fields: &[ProfileField],
    user_id: &str,
) -> Lines {
    let account = (account.name.is_some() || account.avatar_url.is_some()).then_some(account);
    let header = profile_header(
        account,
        member.map(|member| (member.membership, &member.profile)),
        None,
    );
    let name = header
        .header_name
        .unwrap_or_else(|| pill_name(None, user_id));
    let role = member
        .filter(|member| member.membership == Membership::Join)
        .map(|member| crate::domain::roles::label(member.role));
    let status = fields
        .iter()
        .find(|field| crate::matrix::is_status_field(&field.key))
        .map(|field| field.value.clone());
    let time = fields
        .iter()
        .find(|field| field.key == "m.tz")
        .and_then(|field| crate::support::time::time_in_zone(&field.value))
        .map(|time| gettextrs::gettext("Local time {time}").replace("{time}", &time));
    Lines {
        name,
        role,
        status,
        time,
    }
}

#[cfg(test)]
mod tests {
    use super::{buttons, card_lines};
    use crate::domain::profile_header::{Membership, Profile};
    use crate::matrix::power::Role;

    fn member(membership: Membership, name: &str) -> crate::matrix::MemberProfile {
        crate::matrix::MemberProfile {
            membership,
            profile: Profile {
                name: Some(name.to_owned()),
                avatar_url: None,
            },
            role: Role::Moderator,
            since_ms: None,
        }
    }

    #[test]
    fn member_shows_room_name_role() {
        let account = Profile {
            name: Some("Alice".to_owned()),
            avatar_url: None,
        };
        let lines = card_lines(
            Some(&member(Membership::Join, "Alice (work)")),
            &account,
            &[],
            "@alice:example.org",
        );
        assert_eq!(lines.name, "Alice (work)");
        assert_eq!(lines.role.as_deref(), Some("Moderator"));
        assert_eq!(lines.time, None);
    }

    #[test]
    fn left_member_account_no_role() {
        let account = Profile {
            name: Some("Alice".to_owned()),
            avatar_url: None,
        };
        let lines = card_lines(
            Some(&member(Membership::Leave, "Old")),
            &account,
            &[],
            "@alice:example.org",
        );
        assert_eq!(lines.name, "Alice");
        assert_eq!(lines.role, None);
    }

    #[test]
    fn nothing_known_shows_local_part() {
        let lines = card_lines(None, &Profile::default(), &[], "@alice:example.org");
        assert_eq!(lines.name, "alice");
        assert_eq!(lines.role, None);
        assert_eq!(lines.status, None);
    }

    fn field(key: &str, value: &str) -> crate::matrix::ProfileField {
        crate::matrix::ProfileField {
            key: key.to_owned(),
            label: key.to_owned(),
            value: value.to_owned(),
        }
    }

    #[test]
    fn status_reads_stable_unstable_key() {
        for key in ["m.status", "org.matrix.msc4426.status"] {
            let fields = [field(key, "Out for lunch")];
            let lines = card_lines(None, &Profile::default(), &fields, "@alice:example.org");
            assert_eq!(lines.status.as_deref(), Some("Out for lunch"), "{key}");
        }
        let other = [field("m.tz", "Europe/Berlin")];
        let lines = card_lines(None, &Profile::default(), &other, "@alice:example.org");
        assert_eq!(lines.status, None);
    }

    #[test]
    fn zone_local_time_or_none() {
        let good = [field("m.tz", "Europe/Berlin")];
        let lines = card_lines(None, &Profile::default(), &good, "@alice:example.org");
        assert!(lines.time.is_some());
        let bad = [field("m.tz", "Mars/Olympus")];
        let lines = card_lines(None, &Profile::default(), &bad, "@alice:example.org");
        assert_eq!(lines.time, None);
    }

    #[test]
    fn own_card_no_message_button() {
        assert!(!buttons(true, true).message);
        assert!(buttons(false, true).message);
    }

    #[test]
    fn mention_needs_joined_room() {
        assert!(buttons(false, true).mention);
        assert!(!buttons(false, false).mention);
    }

    #[test]
    fn full_profile_is_always_there() {
        for (own, joined) in [(true, true), (true, false), (false, true), (false, false)] {
            assert!(buttons(own, joined).profile);
        }
    }
}
