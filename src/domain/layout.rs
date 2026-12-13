#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Preset {
    #[default]
    Plain,
    Grouped,
    Home,
    Custom,
}

impl Preset {
    pub(crate) fn as_key(self) -> &'static str {
        match self {
            Preset::Plain => "plain",
            Preset::Grouped => "grouped",
            Preset::Home => "home",
            Preset::Custom => "custom",
        }
    }

    /// Unknown values give `Plain`.
    pub(crate) fn from_key(value: &str) -> Preset {
        match value {
            "grouped" => Preset::Grouped,
            "home" => Preset::Home,
            "custom" => Preset::Custom,
            _ => Preset::Plain,
        }
    }

    /// `None` for `Custom`.
    pub(crate) fn toggles(self) -> Option<Toggles> {
        match self {
            Preset::Plain => Some(Toggles::PLAIN),
            Preset::Grouped => Some(Toggles::GROUPED),
            Preset::Home => Some(Toggles::HOME),
            Preset::Custom => None,
        }
    }
}

// One bool per switch, and each maps to one GSettings boolean key.
#[expect(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Toggles {
    pub home_surface: bool,
    pub land_on_home: bool,
    pub group_by_space: bool,
    pub spaces_reorder: bool,
    pub tab_filter: bool,
    pub auto_scale: bool,
}

impl Toggles {
    pub(crate) const PLAIN: Toggles = Toggles {
        home_surface: false,
        land_on_home: false,
        group_by_space: false,
        spaces_reorder: false,
        tab_filter: false,
        auto_scale: false,
    };

    /// `group_by_space` stays off in every preset. The user chooses the spaces tree
    /// separately.
    pub(crate) const GROUPED: Toggles = Toggles {
        home_surface: true,
        land_on_home: false,
        group_by_space: false,
        spaces_reorder: true,
        tab_filter: true,
        auto_scale: true,
    };

    pub(crate) const HOME: Toggles = Toggles {
        home_surface: true,
        land_on_home: true,
        group_by_space: false,
        spaces_reorder: true,
        tab_filter: true,
        auto_scale: true,
    };

    pub(crate) fn with_list_choice(self, group_by_space: bool) -> Toggles {
        Toggles {
            group_by_space,
            ..self
        }
    }
}

/// Effect of the `group-rooms-by-space` toggle on the buddy list layout. On selects the
/// spaces tree, off restores the earlier layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LayoutChange {
    pub layout: crate::settings::RosterLayout,
    /// Layout to save as the earlier one; `None` keeps the saved one.
    pub remember: Option<crate::settings::RosterLayout>,
}

/// `None` when nothing changes. The caller then skips the settings write.
pub(crate) fn layout_for_group_toggle(
    enabled: bool,
    current: crate::settings::RosterLayout,
    remembered: Option<crate::settings::RosterLayout>,
) -> Option<LayoutChange> {
    match (enabled, current == crate::settings::RosterLayout::Tree) {
        (true, false) => Some(LayoutChange {
            layout: crate::settings::RosterLayout::Tree,
            remember: Some(current),
        }),
        (false, true) => Some(LayoutChange {
            layout: remembered
                .filter(|layout| *layout != crate::settings::RosterLayout::Tree)
                .unwrap_or_default(),
            remember: None,
        }),
        _ => None,
    }
}

/// Buddy list stages, in the order a divider drag steps through them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Collapse {
    #[default]
    List,
    Names,
    /// Avatars only, beside the icon strip.
    IconStrip,
    /// Buddy list hidden. The docked conversation fills the window.
    Away,
}

/// Measured widths that a divider drag is compared against. Zero or out-of-order values
/// mean "not measured", and nothing snaps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CollapseWidths {
    /// Width of the icon strip alone. [`Collapse::Away`] hides it too, so it is not a stage.
    pub icon_strip: i32,
    pub icons_min_width: i32,
    pub names_min_width: i32,
    pub list_min_width: i32,
}

impl CollapseWidths {
    fn measured(self) -> bool {
        self.icon_strip > 0
            && self.icons_min_width > self.icon_strip
            && self.names_min_width > self.icons_min_width
            && self.list_min_width > self.names_min_width
    }

    // `None` for a stage with no column of its own.
    const fn min_width_of(self, collapse: Collapse) -> Option<i32> {
        match collapse {
            Collapse::List => Some(self.list_min_width),
            Collapse::Names => Some(self.names_min_width),
            Collapse::IconStrip => Some(self.icons_min_width),
            Collapse::Away => None,
        }
    }
}

impl Collapse {
    // Higher shows more of the list.
    const fn rank(self) -> u8 {
        match self {
            Collapse::Away => 0,
            Collapse::IconStrip => 1,
            Collapse::Names => 2,
            Collapse::List => 3,
        }
    }

    const fn narrower(self) -> Option<Collapse> {
        match self {
            Collapse::List => Some(Collapse::Names),
            Collapse::Names => Some(Collapse::IconStrip),
            Collapse::IconStrip => Some(Collapse::Away),
            Collapse::Away => None,
        }
    }

    const fn wider(self) -> Option<Collapse> {
        match self {
            Collapse::Away => Some(Collapse::IconStrip),
            Collapse::IconStrip => Some(Collapse::Names),
            Collapse::Names => Some(Collapse::List),
            Collapse::List => None,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Collapse::List => "list",
            Collapse::Names => "names",
            Collapse::IconStrip => "rail",
            Collapse::Away => "away",
        }
    }

    pub(crate) fn of_name(name: &str) -> Option<Collapse> {
        match name {
            "list" => Some(Collapse::List),
            "names" => Some(Collapse::Names),
            "rail" => Some(Collapse::IconStrip),
            "away" => Some(Collapse::Away),
            _ => None,
        }
    }

    /// True for `List`, `Names` and `IconStrip`. The last two use the same column at a
    /// smaller width.
    pub(crate) fn is_showing_list(self) -> bool {
        matches!(self, Collapse::List | Collapse::Names | Collapse::IconStrip)
    }

    /// True if this stage shows less of the buddy list than `other`.
    /// The direction sets the order in which the GTK widgets and the divider move.
    pub(crate) fn is_narrower_than(self, other: Collapse) -> bool {
        self.rank() < other.rank()
    }

    /// Keeps the window from going blank when no conversation is docked.
    pub(crate) fn at_least_icon_strip(self) -> Collapse {
        if self.is_narrower_than(Collapse::IconStrip) {
            Collapse::IconStrip
        } else {
            self
        }
    }

    fn at_most(self, ceiling: Collapse) -> Collapse {
        if self.rank() > ceiling.rank() {
            ceiling
        } else {
            self
        }
    }
}

// Pixels above a minimum width where a stage gives way. A `Gtk.Paned` never allocates its
// child below the minimum, which puts the trigger above it.
const ICON_STRIP_GRAB: i32 = 24;

// Pixels beyond `ICON_STRIP_GRAB` needed to bring a stage back. The gap adds hysteresis.
// No position both collapses and expands.
const ICON_STRIP_RELEASE: i32 = 16;

// Pixels inside the icon strip a drag must go to hide the buddy list.
const AWAY_GRAB: i32 = 16;

/// Collapse requested by a divider at `position`, given the measured `widths`.
///
/// Walks every stage the position crosses. One drag can pass several stages at once.
/// A stage narrows inside the grab range above its minimum and widens only past the
/// release range.
pub(crate) fn snap_collapse(position: i32, widths: CollapseWidths, current: Collapse) -> Collapse {
    if !widths.measured() {
        return current;
    }
    let mut collapse = current;
    // Inside the grab range the next stage down wins, whatever the release ranges say.
    while let Some(narrower) = collapse.narrower() {
        if position >= grab_edge(collapse, widths) {
            break;
        }
        collapse = narrower;
    }
    while let Some(wider) = collapse.wider() {
        if position < release_edge(wider, widths) {
            break;
        }
        collapse = wider;
    }
    collapse
}

// Divider width below which `collapse` gives way. The avatars stage gives way only past
// the icon strip, which keeps a short drag from hiding the buddy list. Never below 1.
fn grab_edge(collapse: Collapse, widths: CollapseWidths) -> i32 {
    match collapse {
        Collapse::IconStrip => (widths.icon_strip - AWAY_GRAB).max(1),
        _ => widths
            .min_width_of(collapse)
            .map_or(1, |min_width| min_width + ICON_STRIP_GRAB),
    }
}

// Divider width at which `collapse` comes back. The icon strip returns once the pointer
// is as wide as the strip.
fn release_edge(collapse: Collapse, widths: CollapseWidths) -> i32 {
    match collapse {
        Collapse::IconStrip => widths.icon_strip,
        _ => widths.min_width_of(collapse).map_or(i32::MAX, |min_width| {
            min_width + ICON_STRIP_GRAB + ICON_STRIP_RELEASE
        }),
    }
}

/// Divider position for `collapse` with the pointer at `position`. List and names follow
/// the pointer. Avatars follow it outward and hold their width against an inward drag.
/// Away has no width.
pub(crate) fn drag_divider(collapse: Collapse, widths: CollapseWidths, position: i32) -> i32 {
    match collapse {
        Collapse::List | Collapse::Names => position,
        Collapse::IconStrip => position.max(widths.icons_min_width),
        Collapse::Away => 0,
    }
}

/// With `auto_scale` on, a narrow window shows no more than the names and a wider window
/// restores `choice`. Window width never sets or clears [`Collapse::Away`].
pub(crate) fn collapse_for_width(choice: Collapse, narrow: bool, auto_scale: bool) -> Collapse {
    if choice == Collapse::Away || !(narrow && auto_scale) {
        return choice;
    }
    choice.at_most(Collapse::Names)
}

/// Migration for installs without the `roster-collapse` key. `hidden` wins, and the names
/// stage has no equivalent.
pub(crate) fn collapse_of_settings(collapsed: bool, hidden: bool) -> Collapse {
    match (hidden, collapsed) {
        (true, _) => Collapse::Away,
        (false, true) => Collapse::IconStrip,
        (false, false) => Collapse::List,
    }
}

/// Returns `(collapsed, hidden)`, the older switches kept in sync with `roster-collapse`
/// for older installs.
pub(crate) fn settings_of_collapse(collapse: Collapse) -> (bool, bool) {
    match collapse {
        Collapse::List => (false, false),
        Collapse::Names | Collapse::IconStrip => (true, false),
        Collapse::Away => (true, true),
    }
}

/// `saved` is the last buddy list width, and only the list stage reads it. Each stage sits
/// clear of its grab range, and the avatars stage sits at its minimum width.
pub(crate) fn divider_for(collapse: Collapse, widths: CollapseWidths, saved: i32) -> i32 {
    match collapse {
        Collapse::List => expanded_position(saved, widths.list_min_width),
        Collapse::Names => min_width_position(widths.names_min_width),
        Collapse::IconStrip => widths.icons_min_width,
        Collapse::Away => 0,
    }
}

// Saved width, clamped out of the range that collapses the list.
fn expanded_position(saved: i32, min_width: i32) -> i32 {
    saved.max(min_width + ICON_STRIP_GRAB + ICON_STRIP_RELEASE)
}

fn min_width_position(min_width: i32) -> i32 {
    min_width + ICON_STRIP_GRAB + ICON_STRIP_RELEASE
}

#[cfg(test)]
mod tests {
    use super::{
        collapse_for_width, collapse_of_settings, layout_for_group_toggle, settings_of_collapse,
        snap_collapse, Collapse, CollapseWidths, Preset, Toggles,
    };

    // Widths of a real window, in pixels.
    const MIN_WIDTH: i32 = 310;
    const NAMES: i32 = 170;
    const ICONS: i32 = 100;
    const ICON_STRIP: i32 = 50;
    const WIDTHS: CollapseWidths = CollapseWidths {
        icon_strip: ICON_STRIP,
        icons_min_width: ICONS,
        names_min_width: NAMES,
        list_min_width: MIN_WIDTH,
    };

    const LADDER: [Collapse; 4] = [
        Collapse::List,
        Collapse::Names,
        Collapse::IconStrip,
        Collapse::Away,
    ];

    #[test]
    fn drag_in_snaps_to_names() {
        assert_eq!(snap_collapse(600, WIDTHS, Collapse::List), Collapse::List);
        assert_eq!(
            snap_collapse(MIN_WIDTH + 60, WIDTHS, Collapse::List),
            Collapse::List,
            "60px still a list"
        );
        assert_eq!(
            snap_collapse(MIN_WIDTH, WIDTHS, Collapse::List),
            Collapse::Names
        );
        assert_eq!(
            snap_collapse(MIN_WIDTH + 10, WIDTHS, Collapse::List),
            Collapse::Names
        );
        // The same position does not expand the names.
        assert_eq!(
            snap_collapse(MIN_WIDTH + 39, WIDTHS, Collapse::Names),
            Collapse::Names
        );
        assert_eq!(
            snap_collapse(MIN_WIDTH + 40, WIDTHS, Collapse::Names),
            Collapse::List
        );
        assert_eq!(snap_collapse(600, WIDTHS, Collapse::Names), Collapse::List);
    }

    #[test]
    fn far_drag_walks_each_stage() {
        assert_eq!(
            snap_collapse(MIN_WIDTH, WIDTHS, Collapse::List),
            Collapse::Names
        );
        assert_eq!(
            snap_collapse(NAMES, WIDTHS, Collapse::List),
            Collapse::IconStrip
        );
        assert_eq!(
            snap_collapse(ICON_STRIP - 30, WIDTHS, Collapse::List),
            Collapse::Away
        );
        assert_eq!(snap_collapse(0, WIDTHS, Collapse::Names), Collapse::Away);
        assert_eq!(snap_collapse(900, WIDTHS, Collapse::Away), Collapse::List);
        assert_eq!(
            snap_collapse(NAMES + 40, WIDTHS, Collapse::Away),
            Collapse::Names
        );
        assert_eq!(
            snap_collapse(MIN_WIDTH + 40, WIDTHS, Collapse::IconStrip),
            Collapse::List
        );
    }

    #[test]
    fn icon_strip_holds_until_away() {
        assert_eq!(
            snap_collapse(ICONS, WIDTHS, Collapse::IconStrip),
            Collapse::IconStrip
        );
        assert_eq!(
            snap_collapse(ICON_STRIP + 10, WIDTHS, Collapse::IconStrip),
            Collapse::IconStrip
        );
        assert_eq!(
            snap_collapse(ICON_STRIP - 30, WIDTHS, Collapse::IconStrip),
            Collapse::Away
        );
        assert_eq!(
            snap_collapse(ICON_STRIP - 1, WIDTHS, Collapse::Away),
            Collapse::Away
        );
        assert_eq!(
            snap_collapse(ICON_STRIP, WIDTHS, Collapse::Away),
            Collapse::IconStrip
        );
    }

    #[test]
    fn away_drag_back_walks_stages() {
        assert_eq!(
            snap_collapse(ICON_STRIP - 30, WIDTHS, Collapse::IconStrip),
            Collapse::Away
        );
        assert_eq!(
            snap_collapse(0, WIDTHS, Collapse::IconStrip),
            Collapse::Away
        );
        assert_eq!(
            snap_collapse(ICON_STRIP, WIDTHS, Collapse::IconStrip),
            Collapse::IconStrip
        );
        assert_eq!(
            snap_collapse(ICON_STRIP - 20, WIDTHS, Collapse::Away),
            Collapse::Away
        );
        assert_eq!(
            snap_collapse(ICON_STRIP + 20, WIDTHS, Collapse::Away),
            Collapse::IconStrip
        );
        assert_eq!(
            snap_collapse(NAMES + 39, WIDTHS, Collapse::IconStrip),
            Collapse::IconStrip
        );
        assert_eq!(
            snap_collapse(NAMES + 40, WIDTHS, Collapse::IconStrip),
            Collapse::Names
        );
        assert_eq!(snap_collapse(900, WIDTHS, Collapse::Names), Collapse::List);
    }

    #[test]
    fn no_position_gives_two_answers() {
        for start in LADDER {
            for position in 0..=800 {
                let once = snap_collapse(position, WIDTHS, start);
                let twice = snap_collapse(position, WIDTHS, once);
                assert_eq!(twice, once, "{position} from {start:?} is not still");
            }
        }
    }

    #[test]
    fn drag_divider_follows_pointer() {
        assert_eq!(super::drag_divider(Collapse::List, WIDTHS, 420), 420);
        assert_eq!(
            super::drag_divider(Collapse::Names, WIDTHS, NAMES + 50),
            NAMES + 50
        );
        assert_eq!(
            super::drag_divider(Collapse::IconStrip, WIDTHS, NAMES),
            NAMES
        );
        assert_eq!(
            super::drag_divider(Collapse::IconStrip, WIDTHS, ICONS + 1),
            ICONS + 1
        );
        assert_eq!(
            super::drag_divider(Collapse::IconStrip, WIDTHS, ICONS - 20),
            ICONS
        );
        assert_eq!(
            super::drag_divider(Collapse::Away, WIDTHS, ICON_STRIP - 30),
            0
        );
    }

    #[test]
    fn away_clamps_to_icon_strip() {
        assert_eq!(Collapse::Away.at_least_icon_strip(), Collapse::IconStrip);
        assert_eq!(
            Collapse::IconStrip.at_least_icon_strip(),
            Collapse::IconStrip
        );
        assert_eq!(Collapse::Names.at_least_icon_strip(), Collapse::Names);
        assert_eq!(Collapse::List.at_least_icon_strip(), Collapse::List);
    }

    #[test]
    fn unmeasured_width_collapses_nothing() {
        let unmeasured = [
            CollapseWidths {
                icon_strip: 0,
                ..WIDTHS
            },
            CollapseWidths {
                names_min_width: ICON_STRIP - 1,
                ..WIDTHS
            },
            CollapseWidths {
                list_min_width: NAMES - 1,
                ..WIDTHS
            },
            CollapseWidths::default(),
        ];
        for start in LADDER {
            for widths in unmeasured {
                assert_eq!(snap_collapse(100, widths, start), start, "{widths:?}");
            }
        }
    }

    #[test]
    fn restored_position_clears_collapse_range() {
        let position = super::expanded_position(340, MIN_WIDTH);
        assert_eq!(
            snap_collapse(position, WIDTHS, Collapse::List),
            Collapse::List
        );
        assert_eq!(super::expanded_position(700, MIN_WIDTH), 700);
        let names = super::min_width_position(NAMES);
        assert_eq!(
            snap_collapse(names, WIDTHS, Collapse::Names),
            Collapse::Names
        );
    }

    #[test]
    fn stage_names_parse_exactly() {
        for collapse in LADDER {
            assert_eq!(
                Collapse::of_name(collapse.name()),
                Some(collapse),
                "{collapse:?}"
            );
        }
        assert_eq!(Collapse::of_name(""), None);
        assert_eq!(Collapse::of_name("icons"), None);
    }

    #[test]
    fn plain_bundle_is_all_false() {
        let t = Toggles::PLAIN;
        assert!(!t.home_surface && !t.land_on_home);
        assert!(!t.group_by_space && !t.spaces_reorder && !t.tab_filter && !t.auto_scale);
    }

    #[test]
    fn home_bundle_enables_all() {
        let t = Toggles::HOME;
        assert!(t.home_surface && t.land_on_home);
        assert!(t.spaces_reorder && t.tab_filter && t.auto_scale);
    }

    #[test]
    fn no_preset_forces_spaces_tree() {
        for preset in [Preset::Plain, Preset::Grouped, Preset::Home] {
            let toggles = preset.toggles().expect("named preset has a bundle");
            assert!(!toggles.group_by_space, "{preset:?} forces the tree");
            assert!(toggles.with_list_choice(true).group_by_space);
        }
    }

    #[test]
    fn grouped_differs_only_by_landing() {
        let grouped = Toggles::GROUPED;
        let home = Toggles::HOME;
        assert!(!grouped.land_on_home);
        assert_eq!(
            Toggles {
                land_on_home: true,
                ..grouped
            },
            home
        );
    }

    #[test]
    fn custom_has_no_bundle() {
        assert_eq!(Preset::Custom.toggles(), None);
    }

    #[test]
    fn unknown_key_defaults_to_plain() {
        assert_eq!(Preset::from_key("nonsense"), Preset::Plain);
        assert_eq!(Preset::from_key(""), Preset::Plain);
    }

    #[test]
    fn preset_key_restores_preset() {
        for preset in [Preset::Plain, Preset::Grouped, Preset::Home, Preset::Custom] {
            assert_eq!(Preset::from_key(preset.as_key()), preset);
        }
    }

    #[test]
    fn group_toggle_tree_remembers_list() {
        let change = layout_for_group_toggle(true, crate::settings::RosterLayout::Unified, None)
            .expect("a change");
        assert_eq!(change.layout, crate::settings::RosterLayout::Tree);
        assert_eq!(
            change.remember,
            Some(crate::settings::RosterLayout::Unified)
        );
    }

    #[test]
    fn disabling_group_toggle_restores_remembered() {
        let change = layout_for_group_toggle(
            false,
            crate::settings::RosterLayout::Tree,
            Some(crate::settings::RosterLayout::Unified),
        )
        .expect("a change");
        assert_eq!(change.layout, crate::settings::RosterLayout::Unified);
        assert_eq!(change.remember, None);
    }

    #[test]
    fn disabling_group_no_memory_sections() {
        for remembered in [None, Some(crate::settings::RosterLayout::Tree)] {
            let change =
                layout_for_group_toggle(false, crate::settings::RosterLayout::Tree, remembered)
                    .expect("a change");
            assert_eq!(change.layout, crate::settings::RosterLayout::Sections);
        }
    }

    #[test]
    fn matching_group_toggle_returns_none() {
        assert_eq!(
            layout_for_group_toggle(
                true,
                crate::settings::RosterLayout::Tree,
                Some(crate::settings::RosterLayout::Unified)
            ),
            None
        );
        assert_eq!(
            layout_for_group_toggle(false, crate::settings::RosterLayout::Unified, None),
            None
        );
        assert_eq!(
            layout_for_group_toggle(false, crate::settings::RosterLayout::Sections, None),
            None
        );
    }

    #[test]
    fn collapse_only_with_auto_scale() {
        assert_eq!(
            collapse_for_width(Collapse::List, true, true),
            Collapse::Names
        );
        assert_eq!(
            collapse_for_width(Collapse::List, true, false),
            Collapse::List
        );
    }

    #[test]
    fn widening_restores_user_collapse() {
        assert_eq!(
            collapse_for_width(Collapse::IconStrip, false, true),
            Collapse::IconStrip
        );
        assert_eq!(
            collapse_for_width(Collapse::List, false, true),
            Collapse::List
        );
    }

    #[test]
    fn narrow_window_never_changes_away() {
        assert_eq!(
            collapse_for_width(Collapse::Away, true, true),
            Collapse::Away
        );
        assert_eq!(
            collapse_for_width(Collapse::Away, false, true),
            Collapse::Away
        );
        assert_eq!(
            collapse_for_width(Collapse::IconStrip, true, true),
            Collapse::IconStrip
        );
        assert_eq!(
            collapse_for_width(Collapse::Names, true, true),
            Collapse::Names
        );
    }

    #[test]
    fn settings_pair_maps_both_ways() {
        for collapse in [Collapse::List, Collapse::IconStrip, Collapse::Away] {
            let (collapsed, hidden) = settings_of_collapse(collapse);
            assert_eq!(
                collapse_of_settings(collapsed, hidden),
                collapse,
                "{collapse:?}"
            );
        }
        assert_eq!(collapse_of_settings(false, true), Collapse::Away);
        assert!(settings_of_collapse(Collapse::Away).0, "the rail is kept");
    }

    #[test]
    fn defaults_are_plain() {
        assert_eq!(Preset::default(), Preset::Plain);
        assert_eq!(Toggles::default(), Toggles::PLAIN);
    }
}
