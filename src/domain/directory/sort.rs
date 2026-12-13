use super::{Context, PublicRoom};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sort {
    #[default]
    MostMembers,
    Name,
    JoinedFirst,
}

impl Sort {
    pub(crate) const ALL: [Self; 3] = [Self::MostMembers, Self::Name, Self::JoinedFirst];

    pub(crate) fn label(self) -> String {
        match self {
            Self::MostMembers => gettextrs::gettext("Most Members"),
            Self::Name => gettextrs::gettext("Name"),
            Self::JoinedFirst => gettextrs::gettext("Joined First"),
        }
    }

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::MostMembers => "members",
            Self::Name => "name",
            Self::JoinedFirst => "joined",
        }
    }

    /// An unknown name gives the default sort.
    pub(crate) fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|sort| sort.id() == id)
            .unwrap_or_default()
    }
}

/// Orders `kept` (positions in `rooms`) by `sort`.
pub(crate) fn order(sort: Sort, rooms: &[(PublicRoom, Context)], kept: &mut [usize]) {
    match sort {
        Sort::MostMembers => {}
        Sort::Name => {
            kept.sort_by_cached_key(|at| crate::support::casefold::key(&rooms[*at].0.display_name));
        }
        Sort::JoinedFirst => kept.sort_by_key(|at| !rooms[*at].1.joined),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Context, PublicRoom};
    use super::{order, Sort};

    fn rooms() -> Vec<(PublicRoom, Context)> {
        ["Zebra", "apple", "Mango", "apple"]
            .into_iter()
            .enumerate()
            .map(|(at, name)| {
                let mut room =
                    PublicRoom::bare(format!("!{at}:hs").as_str().try_into().expect("an ID"));
                room.display_name = name.to_owned();
                let context = Context {
                    joined: at % 2 == 1,
                    ..Context::default()
                };
                (room, context)
            })
            .collect()
    }

    fn sorted(sort: Sort) -> Vec<usize> {
        let mut kept = vec![0, 1, 2, 3];
        order(sort, &rooms(), &mut kept);
        kept
    }

    #[test]
    fn most_members_uses_homeserver_order() {
        assert_eq!(sorted(Sort::MostMembers), [0, 1, 2, 3]);
    }

    #[test]
    fn name_sort_ignores_case_ties() {
        assert_eq!(sorted(Sort::Name), [1, 3, 2, 0]);
    }

    #[test]
    fn joined_first_stable_within_parts() {
        assert_eq!(sorted(Sort::JoinedFirst), [1, 3, 0, 2]);
    }

    #[test]
    fn partial_sort_touches_own_part() {
        let mut kept = vec![2, 0];
        order(Sort::Name, &rooms(), &mut kept);
        assert_eq!(kept, [2, 0]);
        let mut none: Vec<usize> = Vec::new();
        order(Sort::Name, &rooms(), &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn each_sort_id_round_trips() {
        for sort in Sort::ALL {
            assert_eq!(Sort::from_id(sort.id()), sort);
            assert!(!sort.label().is_empty());
        }
        assert_eq!(Sort::from_id("nonsense"), Sort::MostMembers);
    }
}
