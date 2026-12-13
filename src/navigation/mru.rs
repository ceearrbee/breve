//! Capped list of recently visited room IDs, newest first, without duplicates. Device-local.
//! It gives the quick switcher its default order.

use std::collections::VecDeque;

pub(crate) const MRU_CAP: usize = 50;

#[derive(Debug)]
pub(crate) struct MruList {
    cap: usize,
    ids: VecDeque<String>,
}

impl Default for MruList {
    fn default() -> Self {
        Self::new(MRU_CAP)
    }
}

impl MruList {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            ids: VecDeque::new(),
        }
    }

    pub(crate) fn record(&mut self, room_id: &str) {
        self.ids.retain(|id| id != room_id);
        self.ids.push_front(room_id.to_owned());
        while self.ids.len() > self.cap {
            self.ids.pop_back();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.ids.clear();
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = &str> {
        self.ids.iter().map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::MruList;

    fn snapshot(list: &MruList) -> Vec<String> {
        list.entries().map(str::to_owned).collect()
    }

    #[test]
    fn record_moves_to_front_dedupes() {
        let mut mru = MruList::new(10);
        mru.record("!a");
        mru.record("!b");
        mru.record("!c");
        assert_eq!(snapshot(&mru), ["!c", "!b", "!a"]);
        mru.record("!a");
        assert_eq!(snapshot(&mru), ["!a", "!c", "!b"]);
    }

    #[test]
    fn cap_drops_oldest() {
        let mut mru = MruList::new(2);
        mru.record("!a");
        mru.record("!b");
        mru.record("!c");
        assert_eq!(snapshot(&mru), ["!c", "!b"]);
    }

    #[test]
    fn mru_clear_forgets_visits() {
        let mut mru = MruList::new(3);
        mru.record("!a");
        mru.record("!b");
        mru.clear();
        assert!(snapshot(&mru).is_empty());
        mru.record("!c");
        assert_eq!(snapshot(&mru), ["!c"]);
    }

    #[test]
    fn empty_list_is_fine() {
        let mru = MruList::new(5);
        assert!(snapshot(&mru).is_empty());
    }
}
