//! Power group of the Moderation page, with a radio row per role and a custom level row.
//! [`picked`] and [`summary`] are pure.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use crate::matrix::power::{Role, UserLevel, ADMIN, MODERATOR};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Standing {
    pub level: i64,
    pub default: i64,
    pub muted: bool,
    pub own: i64,
}

impl Standing {
    fn role(self) -> Role {
        Role::from_facts(self.level, self.default, self.muted)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pick {
    Admin,
    Moderator,
    Member,
    Custom,
}

pub(super) fn picked(standing: Standing) -> Pick {
    match standing.level {
        ADMIN => Pick::Admin,
        MODERATOR => Pick::Moderator,
        level if level == standing.default => Pick::Member,
        _ => Pick::Custom,
    }
}

pub(super) fn summary(name: &str, standing: Standing) -> String {
    let words = match standing.role() {
        Role::Level(_) => gettextrs::gettext("{name} has power level {level}."),
        _ => gettextrs::gettext("{name} has power level {level}: {role}."),
    };
    words
        .replace("{name}", &glib::markup_escape_text(name))
        .replace("{level}", &standing.level.to_string())
        .replace("{role}", &crate::domain::roles::label(standing.role()))
}

pub(super) struct RoleRows {
    pub group: adw::PreferencesGroup,
    checks: [gtk::CheckButton; 4],
    field: gtk::SpinButton,
    quiet: Rc<Cell<bool>>,
}

const FIELD_BOUND: f64 = 1_000_000.0;

impl RoleRows {
    pub(super) fn new(standing: Standing, ask: impl Fn(UserLevel) + Clone + 'static) -> Self {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Power in this room"))
            .build();
        let leader = gtk::CheckButton::new();
        let checks = [
            leader.clone(),
            gtk::CheckButton::new(),
            gtk::CheckButton::new(),
            gtk::CheckButton::new(),
        ];
        for check in &checks[1..] {
            check.set_group(Some(&leader));
        }
        let quiet = Rc::new(Cell::new(false));
        let fixed = [
            (Pick::Admin, ADMIN, UserLevel::Exact(ADMIN)),
            (Pick::Moderator, MODERATOR, UserLevel::Exact(MODERATOR)),
            (Pick::Member, standing.default, UserLevel::Default),
        ];
        for (index, (pick, level, to)) in fixed.into_iter().enumerate() {
            let row = choice_row(&checks[index], pick, level, standing);
            let (ask, quiet) = (ask.clone(), quiet.clone());
            checks[index].connect_toggled(move |check| {
                if check.is_active() && !quiet.get() {
                    ask(to);
                }
            });
            group.add(&row);
        }
        let field = gtk::SpinButton::with_range(-FIELD_BOUND, FIELD_BOUND, 1.0);
        field.set_valign(gtk::Align::Center);
        group.add(&custom_row(&checks[3], &field, &quiet, ask));
        let rows = Self {
            group,
            checks,
            field,
            quiet,
        };
        rows.show(standing);
        rows
    }

    pub(super) fn show(&self, standing: Standing) {
        self.quiet.set(true);
        self.mark(standing);
        self.quiet.set(false);
    }

    fn mark(&self, standing: Standing) {
        let index = match picked(standing) {
            Pick::Admin => 0,
            Pick::Moderator => 1,
            Pick::Member => 2,
            Pick::Custom => 3,
        };
        self.checks[index].set_active(true);
        #[expect(clippy::cast_precision_loss, reason = "a level in the field is small")]
        self.field.set_value(standing.level as f64);
        #[expect(clippy::cast_precision_loss, reason = "a level in the field is small")]
        let own = if standing.own == i64::MAX {
            FIELD_BOUND
        } else {
            standing.own as f64
        };
        self.field.set_range(-FIELD_BOUND, own.min(FIELD_BOUND));
    }
}

fn choice_row(
    check: &gtk::CheckButton,
    pick: Pick,
    level: i64,
    standing: Standing,
) -> adw::ActionRow {
    let title = match pick {
        Pick::Admin => crate::domain::roles::label(Role::Admin),
        Pick::Moderator => crate::domain::roles::label(Role::Moderator),
        _ => crate::domain::roles::label(Role::Member),
    };
    let subtitle = if level > standing.own {
        gettextrs::gettext("{level}, above your own level").replace("{level}", &level.to_string())
    } else if pick == Pick::Member {
        gettextrs::gettext("{level}, the room's default level")
            .replace("{level}", &level.to_string())
    } else {
        level.to_string()
    };
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(glib::markup_escape_text(&subtitle))
        .activatable_widget(check)
        .sensitive(level <= standing.own)
        .build();
    row.add_prefix(check);
    row
}

fn custom_row(
    check: &gtk::CheckButton,
    field: &gtk::SpinButton,
    quiet: &Rc<Cell<bool>>,
    ask: impl Fn(UserLevel) + 'static,
) -> adw::ActionRow {
    let set = gtk::Button::with_label(&gettextrs::gettext("Set"));
    set.set_valign(gtk::Align::Center);
    let row = adw::ActionRow::builder()
        .title(gettextrs::gettext("Custom level"))
        .activatable_widget(check)
        .build();
    row.add_prefix(check);
    row.add_suffix(field);
    row.add_suffix(&set);
    // Selecting the row only focuses the field. Set sends the level.
    let held = quiet.clone();
    check.connect_toggled(weak!(field, move |check| {
        if check.is_active() && !held.get() {
            field.grab_focus();
        }
    }));
    let send = Rc::new(weak!(field, move || {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the field holds whole numbers"
        )]
        ask(UserLevel::Exact(field.value().round() as i64));
    }));
    let on_set = send.clone();
    set.connect_clicked(move |_| on_set());
    field.connect_activate(move |_| send());
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing(level: i64, default: i64) -> Standing {
        Standing {
            level,
            default,
            muted: level < default.min(0),
            own: 100,
        }
    }

    #[test]
    fn each_level_marks_its_row() {
        assert_eq!(picked(standing(100, 0)), Pick::Admin);
        assert_eq!(picked(standing(50, 0)), Pick::Moderator);
        assert_eq!(picked(standing(0, 0)), Pick::Member);
        assert_eq!(picked(standing(10, 10)), Pick::Member, "the room default");
        assert_eq!(picked(standing(0, 10)), Pick::Custom);
        assert_eq!(picked(standing(-1, 0)), Pick::Custom);
        assert_eq!(picked(standing(75, 0)), Pick::Custom);
    }

    #[test]
    fn power_summary_names_role() {
        assert_eq!(
            summary("Ana", standing(50, 0)),
            "Ana has power level 50: Moderator."
        );
        assert_eq!(
            summary("Ana", standing(-1, 0)),
            "Ana has power level -1: Muted."
        );
        assert_eq!(summary("Ana", standing(10, 0)), "Ana has power level 10.");
        // The group description uses markup, and a display name comes from another user.
        assert_eq!(
            summary("<b>Ana</b>", standing(10, 0)),
            "&lt;b&gt;Ana&lt;/b&gt; has power level 10."
        );
    }

    #[test]
    fn role_rows_disable_higher_levels() {
        skip_without_gtk!();
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = asked.clone();
        let mut held = standing(0, 0);
        held.own = 50;
        let rows = RoleRows::new(held, move |to| seen.borrow_mut().push(to));
        assert!(rows.checks[2].is_active());
        assert!(asked.borrow().is_empty());
        let admin_row = rows.checks[0]
            .parent()
            .and_then(|widget| widget.ancestor(adw::ActionRow::static_type()))
            .expect("the admin row");
        assert!(!admin_row.is_sensitive(), "100 is above 50");
        rows.checks[1].set_active(true);
        assert_eq!(asked.borrow().as_slice(), [UserLevel::Exact(MODERATOR)]);
    }
}
