//! Which join rules each room version supports. Knock needs room version 7, joining through
//! a space (`restricted`) needs 8, and both together (`knock_restricted`) need 10.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JoinKind {
    Invite,
    Knock,
    /// Members of the listed spaces can join. Others need an invite.
    Space,
    /// Members of the listed spaces can join. Others can knock.
    KnockOrSpace,
    Public,
}

impl JoinKind {
    /// The first room version that supports this rule. `None` if every version supports it.
    pub(crate) fn first_version(self) -> Option<u32> {
        match self {
            Self::Invite | Self::Public => None,
            Self::Knock => Some(7),
            Self::Space => Some(8),
            Self::KnockOrSpace => Some(10),
        }
    }

    pub(crate) fn uses_spaces(self) -> bool {
        matches!(self, Self::Space | Self::KnockOrSpace)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Support {
    Yes,
    /// The room must upgrade to this version first.
    NeedsUpgrade(String),
    No,
}

// A stable room version is a number. Other strings are draft versions, whose rules Breve
// doesn't know.
fn number(version: &str) -> Option<u32> {
    version.parse().ok()
}

/// Whether a room of `version` supports `kind`. If not, returns the version to upgrade to.
/// `available` and `recommended` come from the homeserver's capabilities. The recommended
/// version wins if it's new enough.
pub(crate) fn support(
    kind: JoinKind,
    version: Option<&str>,
    available: &[String],
    recommended: Option<&str>,
) -> Support {
    let Some(first) = kind.first_version() else {
        return Support::Yes;
    };
    if version.and_then(number).is_some_and(|now| now >= first) {
        return Support::Yes;
    }
    if let Some(recommended) = recommended.filter(|r| number(r).is_some_and(|n| n >= first)) {
        return Support::NeedsUpgrade(recommended.to_owned());
    }
    available
        .iter()
        .filter_map(|v| number(v).filter(|n| *n >= first))
        .min()
        .map_or(Support::No, |n| Support::NeedsUpgrade(n.to_string()))
}

/// A rule that lists spaces needs at least one space. An empty list lets nobody in without
/// an invite, which acts like the invite rule but isn't the same rule.
pub(crate) fn allow_list_ok(kind: JoinKind, spaces: &[String]) -> bool {
    !kind.uses_spaces() || !spaces.is_empty()
}

/// The spaces to offer: the room's parents first, then the other joined spaces, then the IDs
/// the rule already lists that the user hasn't joined. No space appears twice.
pub(crate) fn space_choices(
    parents: &[String],
    joined: &[String],
    listed: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in parents.iter().chain(joined).chain(listed) {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{allow_list_ok, space_choices, support, JoinKind, Support};

    fn versions(list: &[&str]) -> Vec<String> {
        list.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn invite_public_need_no_version() {
        assert_eq!(
            support(JoinKind::Invite, Some("1"), &[], None),
            Support::Yes
        );
        assert_eq!(support(JoinKind::Public, None, &[], None), Support::Yes);
    }

    #[test]
    fn each_rule_starts_at_version() {
        let all = versions(&["6", "7", "8", "9", "10", "11", "12"]);
        assert_eq!(
            support(JoinKind::Knock, Some("7"), &all, None),
            Support::Yes
        );
        assert_eq!(
            support(JoinKind::Space, Some("8"), &all, None),
            Support::Yes
        );
        assert_eq!(
            support(JoinKind::KnockOrSpace, Some("10"), &all, None),
            Support::Yes
        );
        assert_eq!(
            support(JoinKind::KnockOrSpace, Some("12"), &all, None),
            Support::Yes
        );
    }

    #[test]
    fn old_room_needs_recommended_version() {
        let all = versions(&["6", "9", "10", "11"]);
        assert_eq!(
            support(JoinKind::Space, Some("6"), &all, Some("10")),
            Support::NeedsUpgrade("10".to_owned())
        );
    }

    #[test]
    fn lowest_new_enough_replaces_recommended() {
        let all = versions(&["6", "9", "10", "11"]);
        assert_eq!(
            support(JoinKind::KnockOrSpace, Some("6"), &all, Some("9")),
            Support::NeedsUpgrade("10".to_owned())
        );
    }

    #[test]
    fn no_new_enough_is_unsupported() {
        let all = versions(&["5", "6"]);
        assert_eq!(
            support(JoinKind::Knock, Some("5"), &all, Some("6")),
            Support::No
        );
        assert_eq!(support(JoinKind::Knock, Some("5"), &[], None), Support::No);
    }

    #[test]
    fn draft_version_too_old() {
        let all = versions(&["org.matrix.msc9999", "11"]);
        assert_eq!(
            support(
                JoinKind::Space,
                Some("org.matrix.msc9999"),
                &all,
                Some("org.matrix.msc9999")
            ),
            Support::NeedsUpgrade("11".to_owned())
        );
        assert_eq!(support(JoinKind::Knock, None, &[], None), Support::No);
    }

    #[test]
    fn space_rule_needs_space() {
        assert!(!allow_list_ok(JoinKind::Space, &[]));
        assert!(!allow_list_ok(JoinKind::KnockOrSpace, &[]));
        assert!(allow_list_ok(
            JoinKind::Space,
            &versions(&["!s:example.org"])
        ));
        assert!(allow_list_ok(JoinKind::Invite, &[]));
    }

    #[test]
    fn spaces_list_parents_first_once() {
        let got = space_choices(
            &versions(&["!parent:example.org"]),
            &versions(&["!other:example.org", "!parent:example.org"]),
            &versions(&["!gone:example.org", "!other:example.org"]),
        );
        assert_eq!(
            got,
            versions(&[
                "!parent:example.org",
                "!other:example.org",
                "!gone:example.org"
            ])
        );
    }
}
