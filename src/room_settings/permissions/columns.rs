//! Columns of the "Who can change each setting" table, one per role level in use. An action sits
//! in the column of the lowest role that can do it, and other levels are Custom. Pure logic.

use crate::matrix::power::{ADMIN, MODERATOR};

/// Room version 12 and later give creators full power. Element gives an added owner this level.
pub(super) const OWNER: i64 = 150;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Column {
    Member,
    Moderator,
    Admin,
    Owner,
}

impl Column {
    pub(super) fn label(self) -> String {
        match self {
            Self::Member => gettextrs::gettext("Member"),
            Self::Moderator => gettextrs::gettext("Moderator"),
            Self::Admin => gettextrs::gettext("Admin"),
            Self::Owner => gettextrs::gettext("Owner"),
        }
    }
}

/// Only a room with owners has an Owner column. A role at the default level has no column of its
/// own, as Member covers it.
pub(super) fn columns(default: i64, has_owners: bool) -> Vec<(Column, i64)> {
    let mut columns = vec![(Column::Member, default)];
    let roles = [(Column::Moderator, MODERATOR), (Column::Admin, ADMIN)];
    let owner = has_owners.then_some((Column::Owner, OWNER));
    for role in roles.into_iter().chain(owner) {
        if role.1 != default {
            columns.push(role);
        }
    }
    columns
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    Column(usize),
    /// A level that matches no column. A row of rules at different levels shows the highest, the
    /// only level that allows the whole action.
    Custom(i64),
}

/// A row with no rules selects no column.
pub(super) fn held(levels: &[i64], columns: &[(Column, i64)]) -> Held {
    let Some(highest) = levels.iter().copied().max() else {
        return Held::Custom(0);
    };
    if levels.iter().any(|level| *level != highest) {
        return Held::Custom(highest);
    }
    columns
        .iter()
        .position(|(_, level)| *level == highest)
        .map_or(Held::Custom(highest), Held::Column)
}

pub(super) fn level_of(held: Held, columns: &[(Column, i64)]) -> i64 {
    match held {
        Held::Column(index) => columns.get(index).map_or(0, |(_, level)| *level),
        Held::Custom(level) => level,
    }
}

/// A column or row above the user's level `own` can't be picked, and nothing can when `read_only`.
pub(super) fn can_pick(column: i64, row: i64, own: i64, read_only: bool) -> bool {
    !read_only && column <= own && row <= own
}

pub(super) fn held_label(held: Held, columns: &[(Column, i64)]) -> String {
    match held {
        Held::Column(index) => columns
            .get(index)
            .map(|(column, _)| column.label())
            .unwrap_or_default(),
        Held::Custom(level) => custom_label(level),
    }
}

pub(super) fn custom_label(level: i64) -> String {
    gettextrs::gettext("Custom · {level}").replace("{level}", &level.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_owner_room_three_columns() {
        let three = columns(0, false);
        assert_eq!(
            three,
            [
                (Column::Member, 0),
                (Column::Moderator, 50),
                (Column::Admin, 100)
            ]
        );
        assert_eq!(columns(0, true).last(), Some(&(Column::Owner, OWNER)));
    }

    #[test]
    fn matching_level_selects_column() {
        let cols = columns(0, true);
        assert_eq!(held(&[0], &cols), Held::Column(0));
        assert_eq!(held(&[50], &cols), Held::Column(1));
        assert_eq!(held(&[100, 100, 100], &cols), Held::Column(2));
        assert_eq!(held(&[OWNER], &cols), Held::Column(3));
    }

    #[test]
    fn unmatched_level_is_custom() {
        let cols = columns(0, false);
        assert_eq!(held(&[75], &cols), Held::Custom(75));
        assert_eq!(held(&[-1], &cols), Held::Custom(-1));
        assert_eq!(held(&[OWNER], &cols), Held::Custom(OWNER), "no owners");
    }

    #[test]
    fn mixed_levels_custom_highest() {
        let cols = columns(0, false);
        assert_eq!(held(&[50, 100, 50], &cols), Held::Custom(100));
        assert_eq!(level_of(Held::Custom(100), &cols), 100);
    }

    #[test]
    fn empty_row_is_custom_zero() {
        assert_eq!(held(&[], &columns(0, false)), Held::Custom(0));
    }

    #[test]
    fn default_role_selects_member() {
        let cols = columns(50, false);
        assert_eq!(cols, [(Column::Member, 50), (Column::Admin, 100)]);
        assert_eq!(held(&[50], &cols), Held::Column(0));
        assert_eq!(level_of(Held::Column(0), &cols), 50);
        assert_eq!(held(&[100], &cols), Held::Column(1));
        assert_eq!(columns(100, true).len(), 3, "Member, Moderator, Owner");
    }

    #[test]
    fn column_above_level_not_pickable() {
        assert!(can_pick(50, 0, 50, false));
        assert!(!can_pick(100, 0, 50, false), "above your level");
        assert!(!can_pick(0, 100, 50, false), "row above own level");
        assert!(!can_pick(0, 0, 100, true), "read-only");
        assert!(can_pick(OWNER, 100, i64::MAX, false), "owner picks any");
    }

    #[test]
    fn row_label_names_role_number() {
        let cols = columns(0, true);
        assert_eq!(held_label(Held::Column(1), &cols), "Moderator");
        assert_eq!(held_label(Held::Column(3), &cols), "Owner");
        assert_eq!(held_label(Held::Custom(75), &cols), "Custom · 75");
        assert_eq!(held_label(Held::Column(9), &cols), "");
    }
}
