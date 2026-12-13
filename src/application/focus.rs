//! Finds the room the user is looking at, in a chat window or the buddy-list window's pane.

use super::*;

/// `None` for Home or a tab that isn't a room.
pub(super) fn selected_room_of(window: &gtk::Window) -> Option<String> {
    if let Some(chat) = window.downcast_ref::<ChatWindow>() {
        chat.selected_room_id()
    } else if let Some(roster) = window.downcast_ref::<MatrixClientWindow>() {
        roster.selected_room_id()
    } else {
        None
    }
}

impl MatrixClientApplication {
    /// The room in the active window's selected tab. The new-message sound is suppressed for it.
    pub(super) fn focused_room_id(&self) -> Option<String> {
        self.windows()
            .into_iter()
            .filter(GtkWindowExt::is_active)
            .find_map(|window| selected_room_of(&window))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docked_room_is_focused() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = MatrixClientWindow::new(&app);
        let room = crate::test_support::room_object("!a:example.org", "Room A");
        window.open_room_embedded(&room, crate::chat_window::Raise::Now);
        assert_eq!(
            selected_room_of(window.upcast_ref()).as_deref(),
            Some("!a:example.org")
        );

        window.select_home();
        assert_eq!(selected_room_of(window.upcast_ref()), None);
    }

    #[test]
    fn tabless_window_has_no_room() {
        skip_without_gtk!();
        assert_eq!(selected_room_of(&gtk::Window::new()), None);
    }
}
