//! Values of each setting stored as one of a fixed set of strings. Each `ALL` follows the
//! order of its control's rows, and an unknown string reads as `Default`.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ColorScheme {
    /// Follows the system and is stored as `default`.
    #[default]
    System,
    Light,
    Dark,
}

stored_choice!(ColorScheme { System => "default", Light => "light", Dark => "dark" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LineWidth {
    /// The theme's reading measure, about 66 characters under GNOME.
    Comfortable,
    Wide,
    #[default]
    Full,
}

stored_choice!(LineWidth { Comfortable => "comfortable", Wide => "wide", Full => "full" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Density {
    Dense,
    /// Spacing of the base stylesheet.
    #[default]
    Compact,
    Comfortable,
}

stored_choice!(Density { Dense => "dense", Compact => "compact", Comfortable => "comfortable" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MessageStyle {
    Rows,
    /// Transcript: time at the left, then a small avatar and the colored name over each run
    /// of one sender.
    #[default]
    Warm,
    Bubbles,
    /// One line per message, with time and nick in the gutter.
    Irc,
}

stored_choice!(MessageStyle { Rows => "rows", Warm => "warm", Bubbles => "bubbles", Irc => "irc" });

/// English catalog that names rooms, spaces, direct messages and homeservers. Read once
/// at start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Wording {
    #[default]
    Matrix,
    Discord,
    Slack,
    Classic,
}

stored_choice!(Wording {
    Matrix => "matrix",
    Discord => "discord",
    Slack => "slack",
    Classic => "classic",
});

/// Size of the user avatar and the room header avatar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum AvatarSize {
    Small,
    Medium,
    #[default]
    Large,
}

stored_choice!(AvatarSize { Small => "small", Medium => "medium", Large => "large" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TabPosition {
    /// Under the conversation header.
    #[default]
    Top,
    /// Under the composer.
    Bottom,
}

stored_choice!(TabPosition { Top => "top", Bottom => "bottom" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TabGrouping {
    /// Every room is a tab in one window.
    #[default]
    Single,
    BySpace,
    /// One window per room.
    Floating,
}

stored_choice!(TabGrouping { Single => "single", BySpace => "by-space", Floating => "floating" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RosterLayout {
    /// One section for direct messages, one for rooms.
    #[default]
    Sections,
    /// One list in order of last activity.
    Unified,
    /// Spaces, then their rooms, then the threads of each room.
    Tree,
}

stored_choice!(RosterLayout { Sections => "sections", Unified => "unified", Tree => "tree" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ChatNavigation {
    #[default]
    Tabs,
    /// The buddy list switches rooms and no tab strip is shown.
    Roster,
}

stored_choice!(ChatNavigation { Tabs => "tabs", Roster => "roster" });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PerformanceMode {
    /// On where the machine is slow, judged from cores, memory and renderer.
    #[default]
    Automatic,
    On,
    Off,
}

stored_choice!(PerformanceMode { Automatic => "automatic", On => "on", Off => "off" });

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::StoredChoice;

    // `rows` is the stored strings in control-row order. Each value must round-trip through
    // its string and row index, and an unknown string must read as `fallback`.
    fn check<C: StoredChoice + Default + std::fmt::Debug>(rows: &[&str], fallback: C) {
        let stored: Vec<&str> = C::ALL.iter().map(|value| value.as_str()).collect();
        assert_eq!(stored, rows, "control order");
        for (row, value) in C::ALL.iter().copied().enumerate() {
            let row = u32::try_from(row).expect("a small row");
            assert_eq!(C::parse(value.as_str()), Some(value), "{value:?}");
            assert_eq!(value.index(), row, "{value:?}");
            assert_eq!(C::at(row), Some(value), "{value:?}");
        }
        assert_eq!(C::at(u32::try_from(rows.len()).expect("a small row")), None);
        for unknown in ["", "unknown", "Rows"] {
            assert_eq!(C::parse(unknown), None, "{unknown}");
        }
        assert_eq!(C::default(), fallback);
    }

    #[test]
    fn color_scheme_defaults_to_system() {
        check(&["default", "light", "dark"], ColorScheme::System);
    }

    #[test]
    fn line_width_defaults_to_full() {
        check(&["comfortable", "wide", "full"], LineWidth::Full);
    }

    #[test]
    fn density_is_compact_by_default() {
        check(&["dense", "compact", "comfortable"], Density::Compact);
    }

    #[test]
    fn message_style_defaults_warm() {
        check(&["rows", "warm", "bubbles", "irc"], MessageStyle::Warm);
    }

    #[test]
    fn wording_is_matrix_by_default() {
        check(&["matrix", "discord", "slack", "classic"], Wording::Matrix);
    }

    #[test]
    fn picture_size_defaults_large() {
        check(&["small", "medium", "large"], AvatarSize::Large);
    }

    #[test]
    fn tabs_default_to_top() {
        check(&["top", "bottom"], TabPosition::Top);
    }

    #[test]
    fn new_room_opens_one_window() {
        check(&["single", "by-space", "floating"], TabGrouping::Single);
    }

    #[test]
    fn roster_layout_defaults_sections() {
        check(&["sections", "unified", "tree"], RosterLayout::Sections);
    }

    #[test]
    fn chat_navigation_defaults_tabs() {
        check(&["tabs", "roster"], ChatNavigation::Tabs);
    }

    #[test]
    fn performance_mode_defaults_automatic() {
        check(&["automatic", "on", "off"], PerformanceMode::Automatic);
    }
}
