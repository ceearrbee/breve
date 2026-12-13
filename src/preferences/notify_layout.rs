//! Group on the Notifications page for the sender avatar, room name and space name that a
//! notification shows. It comes after "Messages and calls".

use adw::prelude::*;

impl super::imp::Preferences {
    pub(super) fn build_notify_layout_rows(&self) {
        let group = &self.notify_layout_group;
        group.set_title(&gettextrs::gettext("Notification content"));
        for (row, title, subtitle) in [
            (
                &self.notification_sender_avatar_row,
                gettextrs::gettext("Show sender pictures"),
                String::new(),
            ),
            (
                &self.notification_room_name_row,
                gettextrs::gettext("Show room names"),
                gettextrs::gettext("Include the room name and picture"),
            ),
            (
                &self.notification_space_name_row,
                gettextrs::gettext("Show space names"),
                gettextrs::gettext("Show the room's space after the room name"),
            ),
        ] {
            row.set_title(&title);
            row.set_subtitle(&subtitle);
            group.add(row);
        }
        let at = (0u32..)
            .map_while(|index| self.notifications_page.group(index).map(|g| (index, g)))
            .find(|(_, g)| *g == *self.notifications_group)
            .and_then(|(index, _)| i32::try_from(index + 1).ok());
        match at {
            Some(at) => self.notifications_page.insert(group, at),
            None => self.notifications_page.add(group),
        }
    }
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;
    use adw::subclass::prelude::*;

    #[test]
    fn parts_group_follows_messages_calls() {
        skip_without_gtk!();
        let window = super::super::Preferences::default();
        let imp = window.imp();
        let page = &imp.notifications_page;
        let index = |group: &adw::PreferencesGroup| {
            (0u32..)
                .map_while(|i| page.group(i).map(|g| (i, g)))
                .find(|(_, g)| g == group)
                .map(|(i, _)| i)
        };
        let messages = index(&imp.notifications_group).expect("Messages and calls");
        assert_eq!(index(&imp.notify_layout_group), Some(messages + 1));
        assert_eq!(imp.notification_room_name_row.title(), "Show room names");
    }
}
