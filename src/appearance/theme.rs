//! Structural sizes of the `gnome` theme that GTK CSS can't set, such as avatars and label widths.
//! Widgets read them here instead of using literals. A recolor alone is a skin (`src/skins/*.css`).

use crate::settings::{AvatarSize, Density, MessageStyle};

#[cfg(test)]
pub(crate) fn native_metrics() -> &'static ThemeMetrics {
    &GNOME_METRICS
}

/// Sizes in px of the identity avatar and the room avatar of the info line, which fits one row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct AvatarSizes {
    pub(crate) identity: i32,
    pub(crate) header: i32,
}

pub(crate) fn avatar_sizes(choice: AvatarSize) -> AvatarSizes {
    let native = native_avatar_sizes(choice);
    AvatarSizes {
        identity: super::scaled(native.identity),
        header: super::scaled(native.header),
    }
}

fn native_avatar_sizes(choice: AvatarSize) -> AvatarSizes {
    match choice {
        AvatarSize::Small => AvatarSizes {
            identity: 48,
            header: 20,
        },
        AvatarSize::Medium => AvatarSizes {
            identity: 56,
            header: 24,
        },
        AvatarSize::Large => AvatarSizes {
            identity: 64,
            header: 28,
        },
    }
}

/// Sizes and layout constants of a theme, in device-independent px unless a field says otherwise.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ThemeMetrics {
    /// Sender avatar and its gutter in a group room. A direct message uses the `*_direct` pair. See
    /// [`ThemeMetrics::chat_gutter`].
    pub(crate) avatar_chat: i32,
    pub(crate) gutter_chat: i32,
    pub(crate) avatar_chat_direct: i32,
    pub(crate) gutter_chat_direct: i32,
    /// Avatar in a buddy-list row, a Home card and the identity header.
    pub(crate) avatar_roster: i32,
    pub(crate) avatar_card: i32,
    pub(crate) avatar_identity: i32,
    /// Avatar in a tab header, a member row and an invite row. `*_tiny` is for the shrunk tab
    /// strip.
    pub(crate) avatar_tab: i32,
    pub(crate) avatar_tab_tiny: i32,
    pub(crate) avatar_member: i32,
    pub(crate) avatar_invite: i32,
    /// Avatar in the header of a space view, and the smaller room avatars.
    pub(crate) avatar_space: i32,
    pub(crate) avatar_space_small: i32,
    pub(crate) avatar_receipt: i32,
    /// Pixel size of the media play-overlay icon.
    pub(crate) icon_action: i32,
    pub(crate) reaction_spacing: i32,
    pub(crate) reaction_image: i32,
    /// Maximum width of the body label in characters, in rows and in bubbles.
    pub(crate) body_measure: i32,
    pub(crate) bubble_measure: i32,
    /// Maximum box of an inline image, in px. A narrower pane shrinks the image.
    pub(crate) image_max_w: i32,
    pub(crate) image_max_h: i32,
    /// Maximum box of a sticker, in px, kept smaller than an image's so it can't fill the timeline.
    pub(crate) sticker_max_w: i32,
    pub(crate) sticker_max_h: i32,
    /// Default density and message style. A user choice always wins.
    pub(crate) default_density: Density,
    pub(crate) default_message_style: MessageStyle,
    /// Avatar beside the name in the warm transcript, and the width of its time column.
    pub(crate) warm_avatar: i32,
    pub(crate) warm_time_column: i32,
    pub(crate) sender_ring: bool,
    /// Number of open tabs above which the tab strip shrinks (0 = never), and the default for
    /// identity color in the buddy list. A user choice takes precedence.
    pub(crate) default_tab_tiny_after: i32,
    pub(crate) default_roster_identity_colour: bool,
}

// Equals the literals in the templates.
const GNOME_METRICS: ThemeMetrics = ThemeMetrics {
    avatar_chat: 24,
    // Avatar + 6px. Fits the hover time.
    gutter_chat: 30,
    avatar_chat_direct: 24,
    gutter_chat_direct: 30,
    avatar_roster: 24,
    avatar_card: 40,
    avatar_identity: 48,
    avatar_tab: 32,
    avatar_tab_tiny: 24,
    avatar_member: 22,
    avatar_invite: 28,
    avatar_space: 44,
    avatar_space_small: 30,
    avatar_receipt: 10,
    icon_action: 28,
    reaction_spacing: 4,
    reaction_image: 18,
    body_measure: 66,
    bubble_measure: 48,
    image_max_w: 420,
    image_max_h: 340,
    sticker_max_w: 160,
    sticker_max_h: 160,
    default_density: Density::Compact,
    default_message_style: MessageStyle::Warm,
    warm_avatar: 18,
    // Fits "23:59" at caption size.
    warm_time_column: 40,
    sender_ring: false,
    default_tab_tiny_after: 10,
    default_roster_identity_colour: false,
};

impl ThemeMetrics {
    /// `(avatar, gutter)` pair for a room's timeline. A theme can enlarge direct-message avatars.
    pub(crate) fn chat_gutter(&self, direct: bool) -> (i32, i32) {
        if direct {
            (self.avatar_chat_direct, self.gutter_chat_direct)
        } else {
            (self.avatar_chat, self.gutter_chat)
        }
    }
}

impl ThemeMetrics {
    /// Scales each px size by `scale`. Measures in characters, counts and defaults stay unchanged.
    pub(crate) fn at_scale(&self, scale: f64) -> Self {
        let px = |value| super::scale_px(value, scale);
        Self {
            avatar_chat: px(self.avatar_chat),
            gutter_chat: px(self.gutter_chat),
            avatar_chat_direct: px(self.avatar_chat_direct),
            gutter_chat_direct: px(self.gutter_chat_direct),
            avatar_roster: px(self.avatar_roster),
            avatar_card: px(self.avatar_card),
            avatar_identity: px(self.avatar_identity),
            avatar_tab: px(self.avatar_tab),
            avatar_tab_tiny: px(self.avatar_tab_tiny),
            avatar_member: px(self.avatar_member),
            avatar_invite: px(self.avatar_invite),
            avatar_space: px(self.avatar_space),
            avatar_space_small: px(self.avatar_space_small),
            avatar_receipt: px(self.avatar_receipt),
            icon_action: px(self.icon_action),
            reaction_spacing: px(self.reaction_spacing),
            reaction_image: px(self.reaction_image),
            image_max_w: px(self.image_max_w),
            image_max_h: px(self.image_max_h),
            sticker_max_w: px(self.sticker_max_w),
            sticker_max_h: px(self.sticker_max_h),
            warm_avatar: px(self.warm_avatar),
            warm_time_column: px(self.warm_time_column),
            ..*self
        }
    }
}

pub(crate) fn metrics() -> ThemeMetrics {
    GNOME_METRICS.at_scale(super::interface_scale())
}

#[cfg(test)]
mod picture_tests {
    use super::{avatar_sizes, AvatarSize};

    #[test]
    fn default_image_box_matches_theme() {
        let metrics = super::native_metrics();
        let theme_box = (
            u32::try_from(metrics.image_max_w).expect("a size"),
            u32::try_from(metrics.image_max_h).expect("a size"),
        );
        assert_eq!(crate::models::DEFAULT_IMAGE_BOX, theme_box);
    }

    #[test]
    fn picture_sizes_increase_with_size() {
        let (small, medium, large) = (
            avatar_sizes(AvatarSize::Small),
            avatar_sizes(AvatarSize::Medium),
            avatar_sizes(AvatarSize::Large),
        );
        assert!(small.identity < medium.identity && medium.identity < large.identity);
        assert!(small.header < medium.header && medium.header < large.header);
        assert_eq!((small.identity, small.header), (48, 20));
        assert_eq!((large.identity, large.header), (64, 28));
    }

    #[test]
    fn native_scale_matches_plain_sizes() {
        let large = super::native_avatar_sizes(AvatarSize::Large);
        assert_eq!(large, avatar_sizes(AvatarSize::Large));
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;

    #[test]
    fn metrics_grow_with_interface_size() {
        let native = native_metrics();
        let large = native.at_scale(1.5);
        assert_eq!(large.avatar_chat, 36);
        assert_eq!(large.gutter_chat, 45);
        assert_eq!(large.image_max_w, 630);
        assert_eq!(large.warm_time_column, 60);
        // A measure in characters already follows the text.
        assert_eq!(large.body_measure, native.body_measure);
        assert_eq!(large.default_tab_tiny_after, native.default_tab_tiny_after);
        assert_eq!(native.at_scale(1.0), *native);
    }

    #[test]
    fn avatar_fits_gutter_each_scale() {
        let native = native_metrics();
        for step in 5..=30 {
            let m = native.at_scale(f64::from(step) / 10.0);
            assert!(m.gutter_chat > m.avatar_chat, "at {step}");
            assert!(m.warm_time_column > m.gutter_chat, "at {step}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_defaults_are_usable() {
        let m = native_metrics();
        assert!(m.avatar_tab_tiny < m.avatar_tab, "tiny tab not smaller");
        // 0 is "never shrink". A user can select it, but as a default the strip overflows.
        assert!(m.default_tab_tiny_after >= 4, "shrinks too eagerly");
        // The avatar must always fit its gutter, or alignment within a run breaks.
        assert!(m.gutter_chat > m.avatar_chat);
        assert!(m.gutter_chat_direct > m.avatar_chat_direct);
        assert!((40..=100).contains(&m.body_measure));
        assert!(m.bubble_measure < m.body_measure);
        assert!(m.warm_avatar < m.avatar_chat);
        assert!(m.warm_time_column > m.gutter_chat);
    }

    #[test]
    fn chat_gutter_pair_is_coherent() {
        let m = native_metrics();
        assert_eq!(m.chat_gutter(true), m.chat_gutter(false));
        let (group, group_gutter) = m.chat_gutter(false);
        let (direct, direct_gutter) = m.chat_gutter(true);
        assert_eq!((group, group_gutter), (m.avatar_chat, m.gutter_chat));
        assert_eq!(
            (direct, direct_gutter),
            (m.avatar_chat_direct, m.gutter_chat_direct)
        );
        assert!(group_gutter > group, "avatar fits gutter");
        assert!(direct_gutter > direct);
    }
}
