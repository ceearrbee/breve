//! Permissions page of users with power, muted users, member rules and the who-can-change table.
//! Changes go through one power-change path, and the page then shows the levels it produced.

mod choices;
mod columns;
mod rules;
mod table;
mod users;

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::OwnedUserId;

use super::head::Load;
use super::{RoomObject, RoomSettingsWindow};
use crate::matrix::power::view::Permissions;
use crate::matrix::power::{Change, Rule, UserLevel};

fn can_change(permissions: &Permissions) -> bool {
    permissions.levels.user_can_send_state(
        &permissions.own,
        matrix_sdk::ruma::events::StateEventType::RoomPowerLevels,
    )
}

impl RoomSettingsWindow {
    pub(super) fn load_permissions(&self) {
        let stamp = self.imp().permissions_load.bump();
        let Some(room) = self.sdk_room() else {
            return;
        };
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::power::view::permissions(&room).await },
            move |window, permissions| {
                if !window.imp().permissions_load.is_current(stamp) {
                    return;
                }
                match permissions.unwrap_or_default() {
                    Some(permissions) => window.show_permissions(permissions),
                    None => window.show_permissions_unknown(),
                }
            },
        );
    }

    // The store has no power levels yet. This shows Try Again, as a table would read as level 0.
    fn show_permissions_unknown(&self) {
        let imp = self.imp();
        for group in imp.permission_groups.take() {
            imp.permissions_page.remove(&group);
        }
        imp.permissions.replace(None);
        if let Some(head) = imp.permissions_head.get() {
            let load = Load::Failed(gettextrs::gettext(
                "Breve couldn't read the power levels of this room.",
            ));
            let window = self.downgrade();
            head.set(&load, false, move || {
                if let Some(window) = window.upgrade() {
                    window.load_permissions();
                }
            });
        }
    }

    fn sdk_room(&self) -> Option<matrix_sdk::Room> {
        self.imp().room.borrow().as_ref().and_then(RoomObject::room)
    }

    fn show_permissions(&self, permissions: Permissions) {
        let imp = self.imp();
        for group in imp.permission_groups.take() {
            imp.permissions_page.remove(&group);
        }
        let read_only = !can_change(&permissions);
        let asks = Rc::new(self.user_asks());
        let mut leading = vec![users::powered_group(&permissions, &asks, read_only)];
        leading.extend(users::muted_group(&permissions, &asks));
        // Head first, then the user groups above the banned list, then the rules.
        for (index, group) in leading.iter().enumerate() {
            imp.permissions_page
                .insert(group, i32::try_from(index + 1).unwrap_or_default());
        }
        let trailing = rules::groups(&permissions, &self.rule_asks(), read_only);
        for group in &trailing {
            imp.permissions_page.add(group);
        }
        imp.permission_groups
            .borrow_mut()
            .extend(leading.into_iter().chain(trailing));
        let required = crate::matrix::power::view::level_to_change(
            &permissions.levels,
            &[matrix_sdk::ruma::events::StateEventType::RoomPowerLevels],
        );
        imp.permissions.replace(Some(permissions));
        imp.permissions_page.set_visible(true);
        if let Some(head) = imp.permissions_head.get() {
            head.set_required(required);
            head.set(&Load::Done, !read_only, || {});
        }
        self.refresh_sidebar();
    }

    // The store learns of the change only at the next sync, which makes any store read in flight
    // stale.
    fn show_levels(&self, levels: RoomPowerLevels) {
        self.imp().permissions_load.bump();
        let held = self.imp().permissions.borrow().clone();
        if let Some(mut permissions) = held {
            permissions.levels = levels;
            self.show_permissions(permissions);
        }
    }

    // If the change wasn't sent, show the held page again, as the store can be older than an
    // earlier change.
    fn after_change(&self, name: &str, done: Option<crate::matrix::power::Committed>) {
        let Some(committed) = done else {
            let held = self.imp().permissions.borrow().clone();
            match held {
                Some(permissions) => self.show_permissions(permissions),
                None => self.load_permissions(),
            }
            return;
        };
        if let Some(permissions) = self.imp().permissions.borrow_mut().as_mut() {
            permissions.names = with_picked_name(
                std::mem::take(&mut permissions.names),
                &committed.resolved,
                name,
            );
        }
        self.show_levels(committed.after);
    }

    // If a change isn't sent, the held page shows again and each row returns to its current level.
    fn change_permissions(&self, name: &str, change: Change) {
        let Some(room) = self.sdk_room() else {
            return;
        };
        let picked = name.to_owned();
        let row = self.focused_row_title(&self.imp().permissions_page);
        crate::moderation::change_power(
            self,
            room,
            name,
            change,
            weak!(self as window, move |done| {
                // The focus of now counts first: a dialog returned it, or the user moved on.
                let row = window
                    .focused_row_title(&window.imp().permissions_page)
                    .or_else(|| row.clone());
                window.after_change(&picked, done);
                if let Some(row) = &row {
                    window.refocus_permissions(row);
                }
            }),
        );
    }

    // The row of a person who is no longer muted is gone, so the first row takes the focus.
    fn refocus_permissions(&self, row: &str) {
        let page = self.imp().permissions_page.get();
        if !self.focus_row_titled(&page, row) && gtk::prelude::GtkWindowExt::focus(self).is_none() {
            page.child_focus(gtk::DirectionType::TabForward);
        }
    }

    fn rule_asks(&self) -> rules::Asks {
        let window = self.downgrade();
        let set = move |rules: Vec<Rule>, level: i64| {
            if let Some(window) = window.upgrade() {
                window.change_permissions("", rules_at(rules, level));
            }
        };
        let window = self.downgrade();
        let custom = move |rules: Vec<Rule>, held: i64, title: String| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let ask = window.downgrade();
            crate::moderation::ask_rule_level(&window, &title, held, move |level| {
                if let Some(window) = ask.upgrade() {
                    window.change_permissions("", rules_at(rules.clone(), level));
                }
            });
        };
        rules::Asks {
            set: Rc::new(set),
            custom: Rc::new(custom),
        }
    }

    fn user_asks(&self) -> users::Asks {
        let window = self.downgrade();
        let change = move |user_id: OwnedUserId, name: String, to: UserLevel| {
            if let Some(window) = window.upgrade() {
                window.change_permissions(&name, Change::Person { user_id, to });
            }
        };
        let window = self.downgrade();
        let level = move |user_id: OwnedUserId, name: String, held: i64| {
            if let Some(window) = window.upgrade() {
                window.ask_user_level(user_id, name, held);
            }
        };
        let window = self.downgrade();
        let profile = move |user_id: OwnedUserId| {
            if let (Some(window), Some(room)) = (
                window.upgrade(),
                window.upgrade().and_then(|w| w.sdk_room()),
            ) {
                crate::new_conversation::present_profile(
                    &window,
                    &room.client(),
                    user_id.as_str(),
                    Some(room),
                );
            }
        };
        let window = self.downgrade();
        let give = move || {
            if let Some(window) = window.upgrade() {
                window.give_power();
            }
        };
        users::Asks {
            change: Rc::new(change),
            level: Rc::new(level),
            profile: Rc::new(profile),
            give: Rc::new(give),
        }
    }

    fn ask_user_level(&self, user_id: OwnedUserId, name: String, held: i64) {
        let window = self.downgrade();
        let words = name.clone();
        crate::moderation::ask_level(self, &words, held, move |level| {
            if let Some(window) = window.upgrade() {
                let change = Change::Person {
                    user_id: user_id.clone(),
                    to: UserLevel::Exact(level),
                };
                window.change_permissions(&name, change);
            }
        });
    }

    fn give_power(&self) {
        let Some(room) = self.sdk_room() else {
            return;
        };
        let default = self
            .imp()
            .permissions
            .borrow()
            .as_ref()
            .map_or(0, |permissions| permissions.levels.users_default.into());
        let window = self.downgrade();
        let pick: Rc<dyn Fn(String)> = Rc::new(move |user: String| {
            let (Some(window), Ok(user_id)) = (window.upgrade(), OwnedUserId::try_from(user))
            else {
                return;
            };
            let name = crate::matrix::user_display_name(user_id.as_str())
                .unwrap_or_else(|| user_id.to_string());
            window.ask_user_level(user_id, name, default);
        });
        crate::new_conversation::present_member_picker(
            self,
            room,
            &gettextrs::gettext("Give a Role to a Person"),
            &pick,
        );
    }
}

// Adds `name` for the user the change resolved to when the page has none. A user who just got a
// role then shows the picked name instead of the user ID.
fn with_picked_name(
    mut names: std::collections::HashMap<OwnedUserId, String>,
    resolved: &crate::matrix::power::Resolved,
    name: &str,
) -> std::collections::HashMap<OwnedUserId, String> {
    if let crate::matrix::power::Resolved::Person { user_id, .. } = resolved {
        if !name.is_empty() && name != user_id.as_str() {
            names
                .entry(user_id.clone())
                .or_insert_with(|| name.to_owned());
        }
    }
    names
}

fn rules_at(rules: Vec<Rule>, level: i64) -> Change {
    Change::Rules(rules.into_iter().map(|rule| (rule, level)).collect())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{owned_user_id, Int};

    use super::*;

    fn permissions(own: i64) -> Permissions {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        // Homeservers require level 100 to change the power levels.
        content.events.insert(
            matrix_sdk::ruma::events::TimelineEventType::RoomPowerLevels,
            Int::new(100).expect("a level"),
        );
        content.users.insert(
            owned_user_id!("@me:example.org"),
            Int::new(own).expect("a level"),
        );
        Permissions {
            levels: RoomPowerLevels::new(
                RoomPowerLevelsSource::Original(content),
                &AuthorizationRules::V11,
                Vec::new(),
            ),
            own: owned_user_id!("@me:example.org"),
            owners: Vec::new(),
            names: std::collections::HashMap::new(),
            is_space: false,
        }
    }

    #[test]
    fn only_enough_power_changes_permissions() {
        assert!(can_change(&permissions(100)));
        assert!(!can_change(&permissions(50)));
        assert!(!can_change(&permissions(0)));
    }

    #[test]
    fn rule_row_is_one_change() {
        let change = rules_at(vec![Rule::Kick, Rule::Ban], 50);
        assert_eq!(
            change,
            Change::Rules(vec![(Rule::Kick, 50), (Rule::Ban, 50)])
        );
        assert_eq!(rules_at(Vec::new(), 50), Change::Rules(Vec::new()));
    }

    #[test]
    fn picked_name_kept_on_grant() {
        let bob = owned_user_id!("@bob:example.org");
        let resolved = crate::matrix::power::Resolved::Person {
            user_id: bob.clone(),
            level: 50,
        };
        let names = with_picked_name(std::collections::HashMap::new(), &resolved, "Bob");
        assert_eq!(names.get(&bob).map(String::as_str), Some("Bob"));
        let rules = crate::matrix::power::Resolved::Rules(Vec::new());
        assert!(with_picked_name(std::collections::HashMap::new(), &rules, "").is_empty());
    }

    #[test]
    fn cancel_skips_reread_when_held() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.show_permissions(permissions(100));
        let before = window.imp().permissions_load.current();
        window.after_change("", None);
        assert_eq!(window.imp().permissions_load.current(), before);
        assert!(window.imp().permissions.borrow().is_some());
    }

    #[test]
    fn redrawn_page_keeps_focused_row() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.show_permissions(permissions(100));
        let page = window.imp().permissions_page.get();
        gtk::prelude::GtkWindowExt::present(&window);
        window.select_page(&page);
        // A narrow window shows the sidebar alone until asked for the page.
        window.imp().split.set_show_content(true);
        assert!(crate::test_support::pump_until(|| page.is_mapped()));
        assert!(page.child_focus(gtk::DirectionType::TabForward));
        let row = window.focused_row_title(&page).expect("a focused row");
        window.show_permissions(permissions(100));
        gtk::prelude::GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
        window.refocus_permissions(&row);
        assert_eq!(window.focused_row_title(&page), Some(row));
        gtk::prelude::GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
        window.refocus_permissions("A row that is gone");
        assert!(window.focused_row_title(&page).is_some());
    }

    #[test]
    fn read_before_change_stale() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.show_permissions(permissions(100));
        let stamp = window.imp().permissions_load.bump();
        window.show_levels(permissions(50).levels);
        assert!(!window.imp().permissions_load.is_current(stamp));
    }

    #[test]
    fn no_power_permissions_read_only() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.show_permissions(permissions(0));
        let imp = window.imp();
        assert!(imp.permissions_head.get().expect("a head").is_shown());
        window.show_permissions(permissions(100));
        assert!(!imp.permissions_head.get().expect("a head").is_shown());
    }
}
