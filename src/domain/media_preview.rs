//! Media preview setting: whether other users' images and videos show at once or behind a button.
//! Account data (MSC4278) stores the choice, so every client on the account follows it.

use matrix_sdk::ruma::events::media_preview_config::{
    InviteAvatars, MediaPreviewConfigEventContent, MediaPreviews,
};
use matrix_sdk::ruma::events::room::join_rules::JoinRule;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MediaPolicy {
    #[default]
    Always,
    Private,
    /// A click reveals one item.
    Never,
}

impl MediaPolicy {
    pub(crate) const ALL: [Self; 3] = [Self::Always, Self::Private, Self::Never];

    /// An unknown value gives the default, as the MSC requires.
    pub(crate) fn from_previews(previews: &MediaPreviews) -> Self {
        match previews {
            MediaPreviews::Off => Self::Never,
            MediaPreviews::Private => Self::Private,
            _ => Self::Always,
        }
    }

    pub(crate) fn to_previews(self) -> MediaPreviews {
        match self {
            Self::Always => MediaPreviews::On,
            Self::Private => MediaPreviews::Private,
            Self::Never => MediaPreviews::Off,
        }
    }

    pub(crate) fn index(self) -> u32 {
        match self {
            Self::Always => 0,
            Self::Private => 1,
            Self::Never => 2,
        }
    }

    /// Index into [`Self::ALL`]. An index out of range gives the default.
    pub(crate) fn from_index(index: u32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|index| Self::ALL.get(index))
            .copied()
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Config {
    pub(crate) media: MediaPolicy,
    pub(crate) invite_avatars: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            media: MediaPolicy::default(),
            invite_avatars: true,
        }
    }
}

impl Config {
    /// A field the event leaves out takes its default.
    pub(crate) fn from_content(content: &MediaPreviewConfigEventContent) -> Self {
        let default = Self::default();
        Self {
            media: content
                .media_previews
                .as_ref()
                .map_or(default.media, MediaPolicy::from_previews),
            invite_avatars: content
                .invite_avatars
                .as_ref()
                .map_or(default.invite_avatars, |value| {
                    !matches!(value, InviteAvatars::Off)
                }),
        }
    }
}

/// Your own media always shows.
pub(crate) fn should_preview(
    policy: MediaPolicy,
    room_is_private: bool,
    sender_is_self: bool,
) -> bool {
    sender_is_self
        || match policy {
            MediaPolicy::Always => true,
            MediaPolicy::Private => room_is_private,
            MediaPolicy::Never => false,
        }
}

/// What a row does with hideable media, from the result of [`should_preview`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// Settings not known yet, so nothing loads or plays.
    Waiting,
    Open,
    NeedsShow,
}

impl Gate {
    /// `verdict` is `None` while the settings are unknown.
    pub(crate) fn of(verdict: Option<bool>) -> Self {
        match verdict {
            None => Self::Waiting,
            Some(true) => Self::Open,
            Some(false) => Self::NeedsShow,
        }
    }
}

/// Hideable video plays only when the gate is open, while media such as audio has no gate.
pub(crate) fn video_may_play(hideable: bool, gate: Gate) -> bool {
    !hideable || gate == Gate::Open
}

/// True while a hideable video waits for the settings. Its controls stay insensitive until
/// they arrive, then the row binds again.
pub(crate) fn video_waits(hideable: bool, gate: Gate) -> bool {
    hideable && gate == Gate::Waiting
}

/// Private means joining needs an invite or moderator approval. Public rooms and rooms
/// restricted to space members are not private, nor is a room with no known join rule.
pub(crate) fn room_is_private(rule: Option<&JoinRule>) -> bool {
    matches!(
        rule,
        Some(JoinRule::Invite | JoinRule::Knock | JoinRule::KnockRestricted(_) | JoinRule::Private)
    )
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::join_rules::Restricted;

    use super::*;

    #[test]
    fn video_waits_until_settings_known() {
        assert!(video_waits(true, Gate::Waiting));
        assert!(!video_waits(true, Gate::Open));
        assert!(
            !video_waits(true, Gate::NeedsShow),
            "the Show button stands"
        );
        assert!(!video_waits(false, Gate::Waiting), "audio has no gate");
    }

    #[test]
    fn always_shows_in_each_room() {
        for private in [false, true] {
            assert!(should_preview(MediaPolicy::Always, private, false));
        }
    }

    #[test]
    fn private_shows_only_in_private() {
        assert!(should_preview(MediaPolicy::Private, true, false));
        assert!(!should_preview(MediaPolicy::Private, false, false));
    }

    #[test]
    fn never_shows_others_media() {
        for private in [false, true] {
            assert!(!should_preview(MediaPolicy::Never, private, false));
        }
    }

    #[test]
    fn own_media_previews_every_policy() {
        for policy in MediaPolicy::ALL {
            for private in [false, true] {
                assert!(should_preview(policy, private, true));
            }
        }
    }

    #[test]
    fn verdict_gives_its_gate() {
        assert_eq!(Gate::of(None), Gate::Waiting);
        assert_eq!(Gate::of(Some(true)), Gate::Open);
        assert_eq!(Gate::of(Some(false)), Gate::NeedsShow);
    }

    #[test]
    fn hidden_video_plays_after_show() {
        let play = |policy: MediaPolicy, private: bool, own: bool| {
            video_may_play(true, Gate::of(Some(should_preview(policy, private, own))))
        };
        assert!(play(MediaPolicy::Always, false, false));
        assert!(!play(MediaPolicy::Never, false, false));
        assert!(!play(MediaPolicy::Never, true, false));
        assert!(play(MediaPolicy::Private, true, false));
        assert!(!play(MediaPolicy::Private, false, false));
        assert!(play(MediaPolicy::Never, false, true), "your own video");
    }

    #[test]
    fn video_plays_only_when_open() {
        assert!(!video_may_play(true, Gate::Waiting));
        assert!(!video_may_play(true, Gate::NeedsShow));
        assert!(video_may_play(true, Gate::Open));
    }

    #[test]
    fn media_without_gate_plays_always() {
        for gate in [Gate::Waiting, Gate::Open, Gate::NeedsShow] {
            assert!(video_may_play(false, gate), "{gate:?}");
        }
    }

    #[test]
    fn approval_join_rule_is_private() {
        for rule in [
            JoinRule::Invite,
            JoinRule::Knock,
            JoinRule::KnockRestricted(Restricted::default()),
            JoinRule::Private,
        ] {
            assert!(room_is_private(Some(&rule)), "{rule:?}");
        }
    }

    #[test]
    fn open_unknown_room_not_private() {
        for rule in [
            JoinRule::Public,
            JoinRule::Restricted(Restricted::default()),
        ] {
            assert!(!room_is_private(Some(&rule)), "{rule:?}");
        }
        assert!(!room_is_private(None), "join rule unknown");
    }

    #[test]
    fn value_of_event_round_trips() {
        for policy in MediaPolicy::ALL {
            assert_eq!(MediaPolicy::from_previews(&policy.to_previews()), policy);
        }
    }

    #[test]
    fn unknown_preview_value_gives_default() {
        let custom = MediaPreviews::from("something-new");
        assert_eq!(MediaPolicy::from_previews(&custom), MediaPolicy::Always);
    }

    #[test]
    fn policy_index_is_choice_position() {
        for (place, policy) in MediaPolicy::ALL.into_iter().enumerate() {
            assert_eq!(usize::try_from(policy.index()).ok(), Some(place));
            assert_eq!(MediaPolicy::from_index(policy.index()), policy);
        }
        assert_eq!(MediaPolicy::from_index(99), MediaPolicy::Always);
    }

    #[test]
    fn empty_event_gives_defaults() {
        let config = Config::from_content(&MediaPreviewConfigEventContent::new());
        assert_eq!(config, Config::default());
        assert_eq!(config.media, MediaPolicy::Always);
        assert!(config.invite_avatars);
    }

    #[test]
    fn event_sets_each_choice() {
        let content = MediaPreviewConfigEventContent::new()
            .media_previews(Some(MediaPreviews::Private))
            .invite_avatars(Some(InviteAvatars::Off));
        let config = Config::from_content(&content);
        assert_eq!(config.media, MediaPolicy::Private);
        assert!(!config.invite_avatars);
    }

    #[test]
    fn one_choice_leaves_other_default() {
        let content =
            MediaPreviewConfigEventContent::new().invite_avatars(Some(InviteAvatars::Off));
        let config = Config::from_content(&content);
        assert_eq!(config.media, MediaPolicy::Always);
        assert!(!config.invite_avatars);
    }
}
