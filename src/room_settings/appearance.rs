//! Appearance page of Room Settings: how one room looks on this device. It holds the text size row.
//! [`crate::dialogs::room_appearance`] builds the rows for color, background image and skin.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{RoomObject, RoomSettingsWindow};

impl RoomSettingsWindow {
    /// Reuses the window already open for this room.
    pub(crate) fn present_appearance(&self, parent: &impl IsA<gtk::Widget>, room: &RoomObject) {
        let shown = self.open(parent, room);
        shown.select_page(&shown.imp().appearance_page.get());
    }

    pub(super) fn show_zoom(&self, room_id: &str) {
        let scale = crate::settings::room_text_scale(room_id).unwrap_or(1.0);
        self.imp().text_zoom_row.set_value(scale * 100.0);
    }

    pub(super) fn apply_text_zoom(&self, percent: f64) {
        if self.imp().populating.get() {
            return;
        }
        let Some(room) = self.imp().room.borrow().as_ref().map(RoomObject::room_id) else {
            return;
        };
        let scale = crate::appearance::clamp_room_scale(percent / 100.0);
        crate::settings::set_room_text_scale(&room, Some(scale));
        crate::appearance::set_room_zoom(&crate::appearance::room_zoom_class(&room), scale);
        let Some(app) = gtk::gio::Application::default().and_downcast::<gtk::Application>() else {
            return;
        };
        for window in app.windows() {
            for tab in crate::chat_window::room_tabs_of(&window) {
                if tab.room_id() == room {
                    tab.apply_zoom(scale);
                }
            }
        }
    }

    pub(super) fn select_page(&self, page: &adw::PreferencesPage) {
        let imp = self.imp();
        let wanted = crate::dialogs::sidebar_window::visible_pages(&imp.stack)
            .into_iter()
            .position(|candidate| candidate.child().eq(page.upcast_ref::<gtk::Widget>()));
        let Some(index) = wanted.and_then(|index| i32::try_from(index).ok()) else {
            return;
        };
        if let Some(row) = imp.sidebar_list.row_at_index(index) {
            imp.sidebar_list.select_row(Some(&row));
        }
    }

    /// Safe to call again, as it removes the old groups first.
    pub(super) fn build_appearance_page(&self, room: &RoomObject) {
        let page = self.imp().appearance_page.get();
        for group in self.imp().appearance_groups.take() {
            page.remove(&group);
        }
        // Insert right after Text size, before the reading groups.
        let groups = crate::dialogs::room_appearance::groups(room);
        for (offset, group) in groups.iter().enumerate() {
            page.insert(group, 1 + i32::try_from(offset).unwrap_or(0));
        }
        self.imp().appearance_groups.replace(groups);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_size_steps_by_ten() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let adjustment = window.imp().text_zoom_row.adjustment();
        assert!((adjustment.step_increment() - 10.0).abs() < f64::EPSILON);
    }

    #[test]
    fn look_groups_precede_reading_groups() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let imp = window.imp();
        let page = imp
            .link_previews_row
            .get()
            .ancestor(adw::PreferencesPage::static_type());
        let appearance: gtk::Widget = imp.appearance_page.get().upcast();
        assert_eq!(page, Some(appearance));
        let look = adw::PreferencesGroup::new();
        imp.appearance_page.insert(&look, 1);
        let reading = imp.event_choices_group.get();
        let at =
            |group: &adw::PreferencesGroup| super::super::group_index(&imp.appearance_page, group);
        assert!(at(&look) < at(&reading), "look groups come first");
    }
}
