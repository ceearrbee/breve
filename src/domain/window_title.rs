/// Formats `"Room (3)"`. A count of 0 gives `base`, and a count above 99 gives `"99+"`.
pub(crate) fn counted_title(base: &str, count: u32) -> String {
    match super::unread::badge(count) {
        Some(badge) => format!("{base} ({badge})"),
        None => base.to_owned(),
    }
}

/// The name of the conversation on screen, else the app name with the count of
/// conversations that have unread messages (`unread`).
pub(crate) fn window_title(room: Option<&str>, unread: u32) -> String {
    let app = crate::profile::shown_name();
    match room.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => format!("{name} — {app}"),
        None => counted_title(&app, unread),
    }
}

#[cfg(test)]
mod tests {
    use super::{counted_title, window_title};

    #[test]
    fn tab_title_appends_unread_count() {
        assert_eq!(counted_title("Room", 0), "Room");
        assert_eq!(counted_title("Room", 3), "Room (3)");
        assert_eq!(counted_title("Room", 99), "Room (99)");
        assert_eq!(counted_title("Room", 250), "Room (99+)");
    }

    #[test]
    fn open_conversation_names_window() {
        assert_eq!(window_title(Some("Rust"), 4), "Rust — Breve");
        assert_eq!(
            window_title(Some("Thread · Rust"), 0),
            "Thread · Rust — Breve"
        );
    }

    #[test]
    fn no_conversation_title_counts_unread() {
        assert_eq!(window_title(None, 0), "Breve");
        assert_eq!(window_title(None, 3), "Breve (3)");
        assert_eq!(window_title(None, 120), "Breve (99+)");
    }

    #[test]
    fn blank_conversation_name_is_ignored() {
        assert_eq!(window_title(Some(""), 2), "Breve (2)");
        assert_eq!(window_title(Some("  "), 0), "Breve");
    }
}
