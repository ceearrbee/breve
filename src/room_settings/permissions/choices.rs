//! Choices for a power rule are the roles the user can give, the current level and a custom level.
//! This is pure logic with no widgets.

use crate::matrix::power::{Role, ADMIN, MODERATOR};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choices {
    pub levels: Vec<i64>,
    pub selected: usize,
    /// True if the user can change the rule, meaning its level isn't above theirs.
    pub sensitive: bool,
}

impl Choices {
    pub(super) fn custom(&self) -> usize {
        self.levels.len()
    }
}

/// A role above the user's level isn't offered. The current level is always an item, even if no
/// role matches it.
pub(super) fn rule_choices(current: i64, own: i64, default: i64) -> Choices {
    let mut levels = Vec::new();
    for level in [ADMIN, MODERATOR, default] {
        if level <= own && !levels.contains(&level) {
            levels.push(level);
        }
    }
    if !levels.contains(&current) {
        levels.push(current);
    }
    let selected = levels
        .iter()
        .position(|level| *level == current)
        .unwrap_or_default();
    Choices {
        levels,
        selected,
        sensitive: current <= own,
    }
}

pub(super) fn label(level: i64, default: i64) -> String {
    let role = match level {
        ADMIN => Role::Admin,
        MODERATOR => Role::Moderator,
        level if level == default => Role::Member,
        level => {
            return gettextrs::gettext("Custom · {level}").replace("{level}", &level.to_string());
        }
    };
    format!("{} · {level}", crate::domain::roles::label(role))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_gets_each_role() {
        let choices = rule_choices(50, 100, 0);
        assert_eq!(choices.levels, [100, 50, 0]);
        assert_eq!(choices.selected, 1);
        assert!(choices.sensitive);
        assert_eq!(choices.custom(), 3);
    }

    #[test]
    fn role_above_user_not_offered() {
        let choices = rule_choices(0, 50, 0);
        assert_eq!(choices.levels, [50, 0]);
        assert_eq!(choices.selected, 1);
    }

    #[test]
    fn odd_level_gets_own_choice() {
        // A rule at 150 or -1 shows its own level and isn't clamped to 0..100.
        let high = rule_choices(150, 200, 0);
        assert_eq!(high.levels, [100, 50, 0, 150]);
        assert_eq!(high.selected, 3);
        let low = rule_choices(-1, 100, 0);
        assert_eq!(low.levels, [100, 50, 0, -1]);
    }

    #[test]
    fn rule_above_user_read_only() {
        let choices = rule_choices(100, 50, 0);
        assert!(!choices.sensitive);
        assert_eq!(choices.levels[choices.selected], 100);
    }

    #[test]
    fn default_role_shows_once() {
        let choices = rule_choices(50, 100, 50);
        assert_eq!(choices.levels, [100, 50]);
    }

    #[test]
    fn choice_label_role_or_number() {
        assert_eq!(label(100, 0), "Admin · 100");
        assert_eq!(label(50, 0), "Moderator · 50");
        assert_eq!(label(0, 0), "Member · 0");
        assert_eq!(label(10, 10), "Member · 10");
        assert_eq!(label(150, 0), "Custom · 150");
    }
}
