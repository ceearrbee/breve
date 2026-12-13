//! A widget opens over the log, beside it, in the side panel, or in a window.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Surface {
    /// Over the log, like the room's pinned widgets.
    Strip,
    /// Beside the log, with a pop-out.
    Pane,
    SideTab,
    Window,
}

impl Surface {
    pub(crate) const ALL: [Self; 4] = [Self::Strip, Self::Pane, Self::SideTab, Self::Window];

    /// Value stored in the `widget-surface` key.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Strip => "strip",
            Self::Pane => "pane",
            Self::SideTab => "side",
            Self::Window => "window",
        }
    }

    /// `None` for `auto` and for a value this build does not know.
    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|surface| surface.key() == key)
    }
}

/// See `onboarding::layouts`.
#[cfg(any(test, feature = "web-embed"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WindowLayout {
    /// A window for each conversation, beside the buddy list.
    BuddyList,
    Docked,
}

/// Below this tab width, in sp, nothing fits beside the log and the side panel overlays it
/// (`room_tab::panels::SIDE_BESIDE_SP`).
#[cfg(any(test, feature = "web-embed"))]
pub(crate) const BESIDE_SP: f64 = 600.0;

/// From this tab width, in sp, a docked widget and a readable log fit side by side.
#[cfg(any(test, feature = "web-embed"))]
pub(crate) const PANE_SP: f64 = 1000.0;

/// The user's choice (`chosen`, from the widget's menu or the `widget-surface` key) wins.
/// Otherwise a narrow tab gives a window, a wide docked tab a pane beside the log, and any
/// other tab the side panel. A `layout` of `None` (no entry matches) counts as a window for
/// each conversation.
#[cfg(any(test, feature = "web-embed"))]
pub(crate) fn widget_surface(
    layout: Option<WindowLayout>,
    width: f64,
    chosen: Option<Surface>,
) -> Surface {
    if let Some(chosen) = chosen {
        return chosen;
    }
    if width < BESIDE_SP {
        return Surface::Window;
    }
    match layout {
        Some(WindowLayout::Docked) if width >= PANE_SP => Surface::Pane,
        _ => Surface::SideTab,
    }
}

/// Percent of the tab the widgets over the log take when neither the user nor the room sets
/// one. A share stays within `STRIP_MIN..=STRIP_MAX` to keep the log usable.
#[cfg(any(test, feature = "web-embed"))]
pub(crate) const STRIP_DEFAULT: u32 = 30;
#[cfg(any(test, feature = "web-embed"))]
const STRIP_MIN: u32 = 10;
#[cfg(any(test, feature = "web-embed"))]
const STRIP_MAX: u32 = 80;

/// Height in px of the widgets over the log. Uses the share the user `kept` on this device,
/// else the share from the room `layout`.
#[cfg(any(test, feature = "web-embed"))]
pub(crate) fn strip_height(kept: Option<u32>, layout: Option<u32>, tab_height: i32) -> i32 {
    let percent = kept
        .or(layout)
        .unwrap_or(STRIP_DEFAULT)
        .clamp(STRIP_MIN, STRIP_MAX);
    let percent = i32::try_from(percent).unwrap_or(30);
    tab_height.max(0) * percent / 100
}

/// Share to store after the divider moves to `position` px; `None` before the tab has a
/// height.
#[cfg(any(test, feature = "web-embed"))]
pub(crate) fn strip_percent(position: i32, tab_height: i32) -> Option<u32> {
    if tab_height <= 0 {
        return None;
    }
    let percent = position.max(0).saturating_mul(100) / tab_height;
    Some(
        u32::try_from(percent)
            .unwrap_or(0)
            .clamp(STRIP_MIN, STRIP_MAX),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_height_kept_then_room() {
        assert_eq!(strip_height(Some(50), Some(20), 1000), 500);
        assert_eq!(strip_height(None, Some(20), 1000), 200);
        assert_eq!(strip_height(None, None, 1000), 300);
        assert_eq!(strip_height(Some(100), None, 1000), 800, "log keeps a part");
        assert_eq!(strip_height(Some(1), None, 1000), 100);
        assert_eq!(strip_height(None, None, 0), 0);
        assert_eq!(strip_height(None, None, -5), 0);
    }

    #[test]
    fn divider_share_clamped_to_range() {
        assert_eq!(strip_percent(250, 1000), Some(25));
        assert_eq!(strip_percent(0, 1000), Some(10));
        assert_eq!(strip_percent(990, 1000), Some(80));
        assert_eq!(strip_percent(100, 0), None);
        assert_eq!(strip_percent(-4, 100), Some(10));
    }

    #[test]
    fn default_follows_layout_and_width() {
        use Surface::{Pane, SideTab, Window};
        use WindowLayout::{BuddyList, Docked};
        let table = [
            (Some(Docked), 1400.0, Pane),
            (Some(Docked), PANE_SP, Pane),
            (Some(Docked), PANE_SP - 1.0, SideTab),
            (Some(Docked), BESIDE_SP, SideTab),
            (Some(Docked), BESIDE_SP - 1.0, Window),
            (Some(BuddyList), 1400.0, SideTab),
            (Some(BuddyList), BESIDE_SP, SideTab),
            (Some(BuddyList), 320.0, Window),
            (None, 1400.0, SideTab),
            (None, 320.0, Window),
            (Some(Docked), 0.0, Window),
        ];
        for (layout, width, surface) in table {
            assert_eq!(
                widget_surface(layout, width, None),
                surface,
                "{layout:?} {width}"
            );
        }
    }

    #[test]
    fn chosen_surface_wins_every_width() {
        for chosen in Surface::ALL {
            for layout in [
                None,
                Some(WindowLayout::BuddyList),
                Some(WindowLayout::Docked),
            ] {
                for width in [0.0, BESIDE_SP, PANE_SP, 2000.0] {
                    assert_eq!(widget_surface(layout, width, Some(chosen)), chosen);
                }
            }
        }
    }

    #[test]
    fn surface_key_round_trips() {
        for surface in Surface::ALL {
            assert_eq!(Surface::from_key(surface.key()), Some(surface));
        }
        assert_eq!(Surface::from_key("auto"), None);
        assert_eq!(Surface::from_key("Pane"), None);
        assert_eq!(Surface::from_key(""), None);
    }
}
