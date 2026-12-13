/// Rows added per page. A large space or room can have thousands.
pub(crate) const PAGE: usize = 100;

pub(crate) fn page_end(from: usize, len: usize) -> usize {
    from.saturating_add(PAGE).min(len)
}

#[cfg(test)]
mod tests {
    use super::{page_end, PAGE};

    #[test]
    fn page_stops_at_list_end() {
        assert_eq!(page_end(0, 250), PAGE);
        assert_eq!(page_end(PAGE, 250), 2 * PAGE);
        assert_eq!(page_end(2 * PAGE, 250), 250);
        assert_eq!(page_end(0, 0), 0);
        assert_eq!(page_end(300, 250), 250);
        assert_eq!(page_end(usize::MAX, 250), 250);
    }
}
