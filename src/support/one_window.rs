//! One window per key: opening a key again raises the existing window. Keys are `settings`,
//! `about`, `join-room`, `manage-rooms`, `requests` and `profile:<user ID>:<room ID or none>`.

use std::cell::RefCell;

use gtk::prelude::*;

thread_local! {
    static OPEN: RefCell<Vec<(String, glib::WeakRef<gtk::Window>)>> =
        const { RefCell::new(Vec::new()) };
}

/// Key of the profile window of `user_id`, opened from `room_id` or from no room. A profile
/// opened from a room has that room's pages, and one from another room is a separate window.
pub(crate) fn profile_key(user_id: &str, room_id: Option<&str>) -> String {
    format!("profile:{user_id}:{}", room_id.unwrap_or("none"))
}

// Position of the first entry of `key` for which `alive` holds. An empty key
// matches nothing.
fn position<T>(entries: &[(String, T)], key: &str, alive: impl Fn(&T) -> bool) -> Option<usize> {
    if key.is_empty() {
        return None;
    }
    entries
        .iter()
        .position(|(entry, value)| entry == key && alive(value))
}

/// The open window for `key`, as `W`. A closed window doesn't count.
pub(crate) fn find<W: IsA<gtk::Window>>(key: &str) -> Option<W> {
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        open.retain(|(_, weak)| weak.upgrade().is_some_and(|window| window.is_visible()));
        let at = position(&open, key, |_| true)?;
        open[at].1.upgrade().and_downcast::<W>()
    })
}

/// `None` if no window is open for `key`.
pub(crate) fn raise<W: IsA<gtk::Window>>(key: &str) -> Option<W> {
    let window = find::<W>(key)?;
    window.present();
    Some(window)
}

pub(crate) fn remember(key: &str, window: &impl IsA<gtk::Window>) {
    if key.is_empty() {
        return;
    }
    let weak = window.upcast_ref::<gtk::Window>().downgrade();
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        open.retain(|(entry, _)| entry != key);
        open.push((key.to_owned(), weak));
    });
}

// Whether the window of `key` shows one account's data. Settings closes its own
// account pages, and Join a Room closes itself.
fn of_session(key: &str) -> bool {
    key == "requests" || key == "manage-rooms" || key.starts_with("profile:")
}

pub(crate) fn close_of_session() {
    let windows: Vec<gtk::Window> = OPEN.with(|open| {
        let mut open = open.borrow_mut();
        let (ended, kept) = std::mem::take(&mut *open)
            .into_iter()
            .partition(|(key, _)| of_session(key));
        *open = kept;
        ended
            .into_iter()
            .filter_map(|(_, weak): (String, glib::WeakRef<gtk::Window>)| weak.upgrade())
            .collect()
    });
    // After the borrow ends: a close handler can open or find another window.
    for window in windows {
        window.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_windows_close_with_session() {
        skip_without_gtk!();
        let keys = [
            profile_key("@alice:example.org", None),
            "requests".to_owned(),
            "manage-rooms".to_owned(),
            "about".to_owned(),
        ];
        let windows: Vec<gtk::Window> = keys
            .iter()
            .map(|key| {
                let window = gtk::Window::new();
                window.present();
                remember(key, &window);
                window
            })
            .collect();
        close_of_session();
        for (key, window) in keys.iter().zip(&windows) {
            assert_eq!(find::<gtk::Window>(key).is_some(), key == "about", "{key}");
            assert_eq!(window.is_visible(), key == "about", "{key}");
        }
        windows[3].destroy();
    }

    #[test]
    fn key_finds_first_live_entry() {
        let entries = vec![
            ("settings".to_owned(), false),
            ("settings".to_owned(), true),
            ("account".to_owned(), true),
        ];
        assert_eq!(position(&entries, "settings", |alive| *alive), Some(1));
        assert_eq!(position(&entries, "account", |alive| *alive), Some(2));
        assert_eq!(position(&entries, "requests", |alive| *alive), None);
    }

    #[test]
    fn empty_key_finds_nothing() {
        let entries = vec![(String::new(), true)];
        assert_eq!(position(&entries, "", |alive| *alive), None);
        assert_eq!(position::<bool>(&[], "settings", |alive| *alive), None);
    }

    #[test]
    fn each_user_has_own_key() {
        assert_ne!(
            profile_key("@alice:example.org", None),
            profile_key("@bob:example.org", None)
        );
        assert_ne!(profile_key("@alice:example.org", None), "settings");
        assert_ne!(
            profile_key("@alice:example.org", Some("!a:example.org")),
            profile_key("@alice:example.org", Some("!b:example.org"))
        );
        assert_ne!(
            profile_key("@alice:example.org", Some("!a:example.org")),
            profile_key("@alice:example.org", None)
        );
        assert_eq!(
            profile_key("@alice:example.org", None),
            "profile:@alice:example.org:none"
        );
    }

    #[test]
    fn reopen_finds_open_window() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        remember("one-window-test", &window);
        assert!(
            find::<gtk::Window>("one-window-test").is_none(),
            "hidden window not found"
        );
        window.present();
        remember("one-window-test", &window);
        assert_eq!(
            find::<gtk::Window>("one-window-test").as_ref(),
            Some(&window)
        );
        window.close();
        assert!(find::<gtk::Window>("one-window-test").is_none());
    }
}
