//! The four layouts and the settings each one writes, shared by the welcome card and the Home &
//! Layout page, which keeps the first run and the settings from disagreeing.

use gtk::prelude::*;

use crate::domain::layout::Preset;
use crate::support::i18n::N_;

/// Docked-chat window size. Wider than the narrow breakpoint, which lets coach marks run after
/// the choice.
pub(crate) const DOCKED_SIZE: (i32, i32) = (1100, 760);

pub(crate) const LIST_SIZE: (i32, i32) = (420, 720);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FirstRunLayout {
    pub(crate) id: &'static str,
    /// A docked chat beside the buddy list, or one window per conversation.
    pub(crate) single_window: bool,
    /// The buddy list switches conversations, and no tab strip shows.
    pub(crate) roster_navigation: bool,
    pub(crate) preset: Preset,
}

/// Index in [`LAYOUTS`] of a fresh install's layout: Home.
pub(crate) const DEFAULT: usize = 3;

pub(crate) const LAYOUTS: [FirstRunLayout; 4] = [
    FirstRunLayout {
        id: "layout-buddy-list",
        single_window: false,
        roster_navigation: false,
        preset: Preset::Plain,
    },
    FirstRunLayout {
        id: "layout-one-window",
        single_window: true,
        roster_navigation: false,
        preset: Preset::Plain,
    },
    FirstRunLayout {
        id: "layout-list-switches",
        single_window: true,
        roster_navigation: true,
        preset: Preset::Plain,
    },
    FirstRunLayout {
        id: "layout-home",
        single_window: true,
        roster_navigation: false,
        preset: Preset::Home,
    },
];

impl FirstRunLayout {
    pub(crate) const fn chat_navigation(self) -> crate::settings::ChatNavigation {
        if self.roster_navigation {
            crate::settings::ChatNavigation::Roster
        } else {
            crate::settings::ChatNavigation::Tabs
        }
    }

    pub(crate) const fn window_size(self) -> (i32, i32) {
        if self.single_window {
            DOCKED_SIZE
        } else {
            LIST_SIZE
        }
    }

    pub(crate) fn title(self) -> String {
        gettextrs::gettext(match self.id {
            "layout-buddy-list" => N_("Classic"),
            "layout-one-window" => N_("Tabs"),
            "layout-list-switches" => N_("No tabs"),
            _ => N_("Home"),
        })
    }

    pub(crate) fn body(self) -> String {
        gettextrs::gettext(match self.id {
            "layout-buddy-list" => N_("Conversations open as tabs in a second window."),
            "layout-one-window" => N_("One window with a tab for each conversation."),
            "layout-list-switches" => N_("One window showing one conversation at a time."),
            _ => N_("One window that opens on your spaces and unread messages."),
        })
    }

    /// Writes this layout but leaves the spaces tree alone, as it belongs to the buddy list.
    pub(crate) fn apply(self) {
        crate::settings::SINGLE_WINDOW.set(self.single_window);
        crate::settings::set_chat_navigation(self.chat_navigation());
        crate::settings::set_layout_preset(self.preset);
        if let Some(toggles) = self.preset.toggles() {
            let tree = crate::settings::layout_toggles().group_by_space;
            crate::settings::set_layout_toggles(toggles.with_list_choice(tree));
        }
    }

    /// Writes this layout, and if the window mode changes, `window` takes its size unless
    /// maximized.
    pub(crate) fn apply_to(self, window: &impl IsA<gtk::Window>) {
        let screen = crate::support::platform::screen_of(window.upcast_ref());
        self.apply_on(window, screen);
    }

    // [`Self::apply_to`] for a window on `screen`. The layout's size is cut to fit that screen.
    fn apply_on(self, window: &impl IsA<gtk::Window>, screen: Option<(i32, i32)>) {
        let moved = crate::settings::single_window_enabled() != self.single_window;
        self.apply();
        if moved && !window.is_maximized() {
            let size = self.window_size();
            let (width, height) = screen.map_or(size, |screen| {
                crate::support::platform::fitted_size(size, screen)
            });
            window.set_default_size(width, height);
        }
    }
}

pub(crate) fn current_or_default() -> usize {
    current(
        crate::settings::single_window_enabled(),
        crate::settings::chat_navigation(),
        crate::settings::layout_preset(),
    )
    .unwrap_or(DEFAULT)
}

/// Window layout a Matrix widget opens in (`domain::widget_surface`). `None` if no entry matches.
#[cfg(feature = "web-embed")]
pub(crate) fn widget_layout() -> Option<crate::domain::widget_surface::WindowLayout> {
    use crate::domain::widget_surface::WindowLayout;
    let index = current(
        crate::settings::single_window_enabled(),
        crate::settings::chat_navigation(),
        crate::settings::layout_preset(),
    )?;
    Some(if LAYOUTS[index].single_window {
        WindowLayout::Docked
    } else {
        WindowLayout::BuddyList
    })
}

/// The layout matching the stored settings, for the card to mark. No match marks none.
pub(crate) fn current(
    single_window: bool,
    chat_navigation: crate::settings::ChatNavigation,
    preset: Preset,
) -> Option<usize> {
    LAYOUTS.iter().position(|layout| {
        layout.single_window == single_window
            && (!single_window || layout.chat_navigation() == chat_navigation)
            && layout.preset == preset
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_has_title_body() {
        let mut titles: Vec<String> = LAYOUTS.iter().map(|l| l.title()).collect();
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), LAYOUTS.len());
        assert!(LAYOUTS.iter().all(|l| !l.body().is_empty()));
    }

    // Skipping and choosing the `DEFAULT` layout must leave the same window.
    #[test]
    fn default_layout_matches_fresh_install() {
        assert_eq!(
            current(
                crate::settings::SINGLE_WINDOW.default,
                crate::settings::ChatNavigation::default(),
                Preset::from_key(crate::settings::LAYOUT_PRESET.default)
            ),
            Some(DEFAULT)
        );
    }

    #[test]
    fn fresh_install_has_home_layout() {
        use crate::settings as s;
        assert_eq!(LAYOUTS[DEFAULT].preset, Preset::Home);
        let home = crate::domain::layout::Toggles::HOME;
        assert_eq!(s::HOME_SURFACE.default, home.home_surface);
        assert_eq!(s::LAND_ON_HOME.default, home.land_on_home);
        assert_eq!(s::SPACES_REORDER.default, home.spaces_reorder);
        assert_eq!(s::TAB_FILTER.default, home.tab_filter);
        assert_eq!(s::AUTO_SCALE_TO_WINDOW.default, home.auto_scale);
    }

    // A fresh install has the docked layout and Classic is the one that changes the window mode.
    #[test]
    fn switch_fits_window_to_screen() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        LAYOUTS[0].apply_on(&window, Some((300, 300)));
        assert_eq!(window.default_size(), (270, 270), "cut to 90%");
    }

    #[test]
    fn unknown_screen_uses_layout_size() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        LAYOUTS[0].apply_on(&window, None);
        assert_eq!(window.default_size(), LIST_SIZE);
    }

    #[test]
    fn docked_layout_wider_than_narrow() {
        for layout in LAYOUTS.iter().filter(|l| l.single_window) {
            assert!(layout.window_size().0 > crate::window::NARROW_WIDTH);
        }
        assert!(LAYOUTS[0].window_size().0 < crate::window::NARROW_WIDTH);
    }

    #[test]
    fn stored_settings_find_their_layout() {
        for (index, layout) in LAYOUTS.iter().enumerate() {
            assert_eq!(
                current(
                    layout.single_window,
                    layout.chat_navigation(),
                    layout.preset
                ),
                Some(index),
                "{}",
                layout.id
            );
        }
    }

    #[test]
    fn separate_windows_ignore_chat_navigation() {
        assert_eq!(
            current(
                false,
                crate::settings::ChatNavigation::Roster,
                Preset::Plain
            ),
            Some(0)
        );
    }

    #[test]
    fn unmatched_settings_mark_no_layout() {
        assert_eq!(
            current(
                false,
                crate::settings::ChatNavigation::Tabs,
                Preset::Grouped
            ),
            None
        );
        assert_eq!(
            current(true, crate::settings::ChatNavigation::Roster, Preset::Home),
            None
        );
    }
}
