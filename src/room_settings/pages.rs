//! Each room has one window, and opening its settings again raises the window already open.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomSettingsWindow;

/// `open` pairs each open window with its room ID. Returns the first match, and an empty
/// `room_id` matches nothing.
pub(super) fn window_for<T: Clone>(open: &[(String, T)], room_id: &str) -> Option<T> {
    if room_id.is_empty() {
        return None;
    }
    open.iter()
        .find(|(id, _)| id == room_id)
        .map(|(_, window)| window.clone())
}

pub(super) fn open_window(
    room_id: &str,
    except: &RoomSettingsWindow,
) -> Option<RoomSettingsWindow> {
    let toplevels = gtk::Window::toplevels();
    let open: Vec<(String, RoomSettingsWindow)> = (0..toplevels.n_items())
        .filter_map(|index| toplevels.item(index))
        .filter_map(|item| item.downcast::<RoomSettingsWindow>().ok())
        .filter(|window| window != except && window.is_visible())
        .filter_map(|window| {
            let id = window.imp().room.borrow().as_ref()?.room_id();
            Some((id, window))
        })
        .collect();
    window_for(&open, room_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER: [&str; 5] = [
        "General",
        "Access and Moderation",
        "Notifications",
        "Look and Reading",
        "People and Permissions",
    ];

    #[test]
    fn window_for_finds_open_room() {
        let open = vec![
            ("!a:example.org".to_owned(), 1),
            ("!b:example.org".to_owned(), 2),
        ];
        assert_eq!(window_for(&open, "!b:example.org"), Some(2));
        assert_eq!(window_for(&open, "!c:example.org"), None);
    }

    #[test]
    fn empty_room_id_finds_nothing() {
        let open = vec![(String::new(), 1)];
        assert_eq!(window_for(&open, ""), None);
        assert_eq!(window_for::<i32>(&[], "!a:example.org"), None);
    }

    #[test]
    fn duplicate_room_windows_return_first() {
        let open = vec![
            ("!a:example.org".to_owned(), 1),
            ("!a:example.org".to_owned(), 2),
        ];
        assert_eq!(window_for(&open, "!a:example.org"), Some(1));
    }

    #[test]
    fn pages_in_design_order() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let pages = window.imp().stack.pages();
        let titles: Vec<String> = (0..pages.n_items())
            .filter_map(|index| pages.item(index))
            .filter_map(|page| page.downcast::<adw::ViewStackPage>().ok())
            .map(|page| page.title().unwrap_or_default().to_string())
            .collect();
        assert_eq!(titles, ORDER);
    }

    #[test]
    fn first_group_title_differs() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        assert_eq!(window.imp().name_group.title(), "Name and topic");
        assert_ne!(window.imp().name_group.title(), ORDER[0]);
    }
}
