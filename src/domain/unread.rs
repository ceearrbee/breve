pub(crate) fn counted(unread: u32, mentions: u32, muted: bool) -> u32 {
    if muted {
        mentions
    } else {
        unread
    }
}

/// Each room is `(unread, mentions, muted)`.
pub(crate) fn total(rooms: impl IntoIterator<Item = (u32, u32, bool)>) -> u32 {
    rooms.into_iter().fold(0, |sum, (unread, mentions, muted)| {
        sum.saturating_add(counted(unread, mentions, muted))
    })
}

/// `None` at 0, and "99+" above 99.
pub(crate) fn badge(count: u32) -> Option<String> {
    match count {
        0 => None,
        1..=99 => Some(count.to_string()),
        _ => Some("99+".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::{badge, total};

    #[test]
    fn muted_counts_only_mentions() {
        assert_eq!(total([(5, 0, false), (7, 1, true), (3, 3, false)]), 9);
        assert_eq!(total([]), 0);
        assert_eq!(total([(u32::MAX, 0, false), (1, 0, false)]), u32::MAX);
    }

    #[test]
    fn badge_empty_zero_caps_99() {
        assert_eq!(badge(0), None);
        assert_eq!(badge(7).as_deref(), Some("7"));
        assert_eq!(badge(100).as_deref(), Some("99+"));
    }
}
