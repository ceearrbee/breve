//! Sort orders of the catch-up page and their `GSettings` values, with no GTK.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum HomeSort {
    Attention,
    Activity,
    Name,
}

/// In the order the page's control lists them. The first is the default.
pub(crate) const MODES: [HomeSort; 3] = [HomeSort::Attention, HomeSort::Activity, HomeSort::Name];

impl HomeSort {
    pub(crate) fn as_key(self) -> &'static str {
        match self {
            HomeSort::Attention => "attention",
            HomeSort::Activity => "activity",
            HomeSort::Name => "name",
        }
    }

    pub(crate) fn title(self) -> String {
        match self {
            HomeSort::Attention => gettextrs::gettext("Attention First"),
            HomeSort::Activity => gettextrs::gettext("Recent Activity"),
            HomeSort::Name => gettextrs::gettext("Name"),
        }
    }
}

/// An unknown value returns the default.
pub(crate) fn from_key(value: &str) -> HomeSort {
    MODES
        .into_iter()
        .find(|mode| mode.as_key() == value)
        .unwrap_or(MODES[0])
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SortKey {
    pub id: String,
    pub name: String,
    pub last_ts: u64,
    pub has_mention: bool,
}

/// The ID breaks ties.
pub(crate) fn compare(mode: HomeSort, a: &SortKey, b: &SortKey) -> std::cmp::Ordering {
    let tie = || a.id.cmp(&b.id);
    match mode {
        HomeSort::Attention => b
            .has_mention
            .cmp(&a.has_mention)
            .then_with(|| b.last_ts.cmp(&a.last_ts))
            .then_with(tie),
        HomeSort::Activity => b.last_ts.cmp(&a.last_ts).then_with(tie),
        HomeSort::Name => a.name.cmp(&b.name).then_with(tie),
    }
}

pub(crate) fn order_by<T>(rows: &mut Vec<T>, mode: HomeSort, key: impl Fn(&T) -> SortKey) {
    let mut keyed: Vec<(SortKey, T)> = rows.drain(..).map(|row| (key(&row), row)).collect();
    keyed.sort_by(|a, b| compare(mode, &a.0, &b.0));
    rows.extend(keyed.into_iter().map(|(_, row)| row));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str, name: &str, last_ts: u64, has_mention: bool) -> SortKey {
        SortKey {
            id: id.to_string(),
            name: name.to_lowercase(),
            last_ts,
            has_mention,
        }
    }

    #[test]
    fn sort_key_round_trips_fallback() {
        for mode in MODES {
            assert_eq!(from_key(mode.as_key()), mode);
        }
        // Values of sort orders that were removed with the panes.
        assert_eq!(from_key("unread"), HomeSort::Attention);
        assert_eq!(from_key("custom"), HomeSort::Attention);
        assert_eq!(from_key(""), HomeSort::Attention);
    }

    #[test]
    fn attention_ranks_mention_first() {
        let mention = key("b", "Beta", 100, true);
        let newer = key("a", "Alpha", 900, false);
        let mut rows = vec![newer.clone(), mention.clone()];
        rows.sort_by(|a, b| compare(HomeSort::Attention, a, b));
        assert_eq!(rows, vec![mention, newer]);
    }

    #[test]
    fn activity_is_newest_first() {
        let old_mention = key("a", "Alpha", 100, true);
        let new_quiet = key("b", "Beta", 900, false);
        let mut rows = vec![old_mention.clone(), new_quiet.clone()];
        rows.sort_by(|a, b| compare(HomeSort::Activity, a, b));
        assert_eq!(rows, vec![new_quiet, old_mention]);
    }

    #[test]
    fn name_sort_ignores_case() {
        let mut rows = [
            key("a", "zebra", 900, false),
            key("b", "Apple", 100, false),
            key("c", "banana", 500, false),
        ];
        rows.sort_by(|a, b| compare(HomeSort::Name, a, b));
        let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec!["apple", "banana", "zebra"]);
    }

    #[test]
    fn id_breaks_every_tie() {
        for mode in MODES {
            let mut rows = [key("z", "Same", 500, true), key("a", "Same", 500, true)];
            rows.sort_by(|a, b| compare(mode, a, b));
            let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
            assert_eq!(ids, vec!["a", "z"], "{mode:?} shuffles a tie");
        }
    }
}
