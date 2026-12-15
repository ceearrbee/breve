//! Home & Layout page: the four layouts with a preview of the selected one, then its rows.
//! Tab rows the layout doesn't use are hidden. Open Home stays but is turned off.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::onboarding::layout_choice::LayoutChoice;
use crate::onboarding::layouts::{self, LAYOUTS};
use crate::settings::{self, ChatNavigation, RosterLayout, StoredChoice as _};
use crate::support::widgets::{connect_combo_row, connect_key_row};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shown {
    tabs: bool,
    windows: bool,
    home: bool,
}

fn shown(single_window: bool, navigation: ChatNavigation, home: bool) -> Shown {
    Shown {
        tabs: !single_window || navigation == ChatNavigation::Tabs,
        windows: !single_window,
        home,
    }
}

impl super::imp::Preferences {
    pub(super) fn setup_layout_page(&self) {
        let choice = LayoutChoice::new();
        choice.set_selected(current_layout());
        self.layout_group.add(choice.widget());
        choice.connect_selected(weak!(self as this, move |index| this.choose_layout(index)));
        self.layout_choice.replace(Some(choice));

        // The spaces list is also Home's "group by space" toggle.
        connect_combo_row(
            &self.roster_layout_row,
            settings::roster_layout(),
            |value| {
                settings::set_roster_layout(value);
                settings::set_layout_toggles(
                    settings::layout_toggles().with_list_choice(value == RosterLayout::Tree),
                );
            },
        );
        self.roster_layout_row
            .set_subtitle(&list_words(settings::roster_layout()));
        self.roster_layout_row.connect_selected_notify(|row| {
            if let Some(value) = RosterLayout::at(row.selected()) {
                row.set_subtitle(&list_words(value));
            }
        });
        connect_combo_row(
            &self.tab_grouping_row,
            settings::tab_grouping(),
            settings::set_tab_grouping,
        );
        for (row, key) in self.layout_switches() {
            connect_key_row(row, key);
        }
        connect_key_row(&self.roster_on_right_row, settings::ROSTER_ON_RIGHT);
        connect_key_row(&self.icon_strip_on_right_row, settings::ICON_STRIP_ON_RIGHT);
        connect_key_row(&self.reopen_rooms_row, settings::REOPEN_ROOMS);
        connect_key_row(&self.tab_avatars_row, settings::TAB_ROOM_AVATARS);
        self.show_rows_of_layout();
    }

    fn layout_switches(&self) -> [(&adw::SwitchRow, settings::Key<bool>); 4] {
        [
            (&self.spaces_reorder_row, settings::SPACES_REORDER),
            (&self.auto_scale_row, settings::AUTO_SCALE_TO_WINDOW),
            (&self.tab_filter_row, settings::TAB_FILTER),
            (&self.land_on_home_row, settings::LAND_ON_HOME),
        ]
    }

    fn choose_layout(&self, index: usize) {
        let Some(layout) = LAYOUTS.get(index) else {
            return;
        };
        let moved = settings::single_window_enabled() != layout.single_window;
        match self
            .obj()
            .transient_for()
            .and_downcast::<crate::window::MatrixClientWindow>()
        {
            Some(window) => layout.apply_to(&window),
            None => layout.apply(),
        }
        // A layout sets these switches, and their rows follow.
        for (row, key) in self.layout_switches() {
            row.set_active(key.get());
        }
        self.show_rows_of_layout();
        if moved {
            // An open conversation stays. `open_room()` reads the key.
            self.toasts
                .add_toast(crate::support::widgets::plain_toast(&gettextrs::gettext(
                    "Applies to the next room you open",
                )));
        }
    }

    fn show_rows_of_layout(&self) {
        let shown = shown(
            settings::single_window_enabled(),
            settings::chat_navigation(),
            settings::layout_toggles().home_surface,
        );
        self.tabs_group.set_visible(shown.tabs);
        self.tab_grouping_row.set_visible(shown.windows);
        // The list has a window of its own there.
        self.roster_on_right_row.set_visible(!shown.windows);
        // Keep the row visible so a user who looks for it sees why it's off.
        self.land_on_home_row.set_sensitive(shown.home);
        self.land_on_home_row
            .set_subtitle(&land_on_home_words(shown.home));
    }
}

fn land_on_home_words(home_layout: bool) -> String {
    if home_layout {
        gettextrs::gettext("Start on Home instead of the last conversation")
    } else {
        gettextrs::gettext("Only in the Home layout. Choose it on the Layout page.")
    }
}

fn list_words(layout: RosterLayout) -> String {
    match layout {
        RosterLayout::Sections => {
            gettextrs::gettext("Direct messages and rooms in separate sections")
        }
        RosterLayout::Unified => gettextrs::gettext(
            "Group conversation by type (direct message, \
                                                     room), space, or none",
        ),
        RosterLayout::Tree => gettextrs::gettext("Spaces with their rooms"),
    }
}

/// `None` when the settings match no layout.
fn current_layout() -> Option<usize> {
    layouts::current(
        settings::single_window_enabled(),
        settings::chat_navigation(),
        settings::layout_preset(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_rows_hide_without_tabs() {
        assert!(shown(true, ChatNavigation::Tabs, false).tabs);
        assert!(!shown(true, ChatNavigation::Roster, false).tabs);
        // The Classic layout's windows hold tabs, whatever the key says.
        assert!(shown(false, ChatNavigation::Roster, false).tabs);
    }

    #[test]
    fn only_separate_windows_place_chats() {
        assert!(shown(false, ChatNavigation::Tabs, false).windows);
        assert!(!shown(true, ChatNavigation::Tabs, false).windows);
    }

    #[test]
    fn home_rows_follow_home() {
        assert!(shown(true, ChatNavigation::Tabs, true).home);
        assert!(!shown(true, ChatNavigation::Tabs, false).home);
    }

    #[test]
    fn open_home_hint_names_layout() {
        assert_ne!(land_on_home_words(true), land_on_home_words(false));
        assert!(land_on_home_words(false).contains("Home layout"));
    }

    #[gtk::test]
    fn page_marks_stored_layout() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        let selected = prefs
            .imp()
            .layout_choice
            .borrow()
            .as_ref()
            .and_then(LayoutChoice::selected);
        assert_eq!(selected, current_layout());
    }
}
