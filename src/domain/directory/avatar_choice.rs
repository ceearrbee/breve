//! Whether Join a Room fetches a room's avatar. It follows Show Media (MSC4278). A room anyone
//! can join counts as public.

use super::super::media_preview::MediaPolicy;
use super::JoinRule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AvatarChoice {
    /// Fetch it from the homeserver, using authenticated media.
    Fetch,
    Letter,
}

/// `policy` is `None` while the settings are unknown; Breve then sends no request.
pub(crate) fn choice_for(
    policy: Option<MediaPolicy>,
    join_rule: JoinRule,
    has_url: bool,
) -> AvatarChoice {
    if !has_url {
        return AvatarChoice::Letter;
    }
    let private = matches!(join_rule, JoinRule::Invite | JoinRule::Knock);
    match policy {
        Some(MediaPolicy::Always) => AvatarChoice::Fetch,
        Some(MediaPolicy::Private) if private => AvatarChoice::Fetch,
        _ => AvatarChoice::Letter,
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::media_preview::MediaPolicy;
    use super::super::JoinRule;
    use super::{choice_for, AvatarChoice};

    #[test]
    fn always_fetches_never_skips() {
        assert_eq!(
            choice_for(Some(MediaPolicy::Always), JoinRule::Public, true),
            AvatarChoice::Fetch
        );
        assert_eq!(
            choice_for(Some(MediaPolicy::Never), JoinRule::Invite, true),
            AvatarChoice::Letter
        );
    }

    #[test]
    fn private_policy_fetches_invite_knock() {
        assert_eq!(
            choice_for(Some(MediaPolicy::Private), JoinRule::Public, true),
            AvatarChoice::Letter
        );
        assert_eq!(
            choice_for(Some(MediaPolicy::Private), JoinRule::Restricted, true),
            AvatarChoice::Letter
        );
        assert_eq!(
            choice_for(Some(MediaPolicy::Private), JoinRule::Knock, true),
            AvatarChoice::Fetch
        );
        assert_eq!(
            choice_for(Some(MediaPolicy::Private), JoinRule::Invite, true),
            AvatarChoice::Fetch
        );
    }

    #[test]
    fn missing_setting_url_skips_fetch() {
        assert_eq!(
            choice_for(None, JoinRule::Public, true),
            AvatarChoice::Letter
        );
        assert_eq!(
            choice_for(Some(MediaPolicy::Always), JoinRule::Public, false),
            AvatarChoice::Letter
        );
    }
}
