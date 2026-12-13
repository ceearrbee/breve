//! Selection state for dialogs that pick several items, in selection order with one entry per key.
//! It has no GTK dependency.

/// Two items with the same key count as the same item.
pub(crate) trait Chosen {
    fn key(&self) -> &str;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChoiceSet<T> {
    items: Vec<T>,
}

impl<T> Default for ChoiceSet<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T: Chosen> ChoiceSet<T> {
    /// Returns `false` if an item with the same key is already present.
    pub(crate) fn add(&mut self, item: T) -> bool {
        if self.contains(item.key()) {
            return false;
        }
        self.items.push(item);
        true
    }

    /// Returns `false` if the key was absent.
    pub(crate) fn remove(&mut self, key: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.key() != key);
        self.items.len() != before
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.items.iter().any(|item| item.key() == key)
    }

    pub(crate) fn items(&self) -> &[T] {
        &self.items
    }

    /// After a send, the failed items stay selected.
    pub(crate) fn keep_only(&mut self, keys: &[String]) {
        self.items
            .retain(|item| keys.iter().any(|key| key == item.key()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Item(&'static str);

    impl Chosen for Item {
        fn key(&self) -> &str {
            self.0
        }
    }

    fn set_of(keys: &[&'static str]) -> ChoiceSet<Item> {
        let mut set = ChoiceSet::default();
        for &key in keys {
            set.add(Item(key));
        }
        set
    }

    #[test]
    fn adding_twice_keeps_one() {
        let mut set = ChoiceSet::default();
        assert!(set.add(Item("a")));
        assert!(!set.add(Item("a")), "second add ignored");
        assert_eq!(set.items(), [Item("a")]);
    }

    #[test]
    fn items_keep_selection_order() {
        let set = set_of(&["c", "a", "b"]);
        assert_eq!(set.items(), [Item("c"), Item("a"), Item("b")]);
    }

    #[test]
    fn remove_reports_removal() {
        let mut set = set_of(&["a", "b"]);
        assert!(set.remove("a"));
        assert!(!set.remove("a"), "second remove ignored");
        assert!(!set.remove("z"), "unknown key");
        assert_eq!(set.items(), [Item("b")]);
        assert!(!set.contains("a"));
        assert!(set.contains("b"));
    }

    #[test]
    fn item_readded_after_removal() {
        let mut set = set_of(&["a"]);
        set.remove("a");
        assert!(set.items().is_empty());
        assert!(set.add(Item("a")));
    }

    #[test]
    fn keep_only_drops_unlisted_keys() {
        let mut set = set_of(&["a", "b", "c"]);
        set.keep_only(&["b".to_owned(), "z".to_owned()]);
        assert_eq!(set.items(), [Item("b")], "unknown keys are ignored");
        set.keep_only(&[]);
        assert!(set.items().is_empty());
    }
}
