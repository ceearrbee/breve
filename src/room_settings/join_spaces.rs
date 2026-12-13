//! Space join rules of the Access page (`restricted` and `knock_restricted`), plus the list of
//! spaces whose members can join. A write reloads the page.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::OwnedRoomId;

use super::RoomSettingsWindow;
use crate::domain::join_rule::JoinKind;
use crate::domain::widen::Widening;
use crate::matrix::{first_spaces, toggled_spaces, Access, SpaceOption};

impl RoomSettingsWindow {
    /// A space rule starts with the spaces that contain the room. With none, the page shows a
    /// message and resets the menu.
    pub(super) fn choose_join(&self, current: JoinKind, choice: JoinKind, spaces: &[SpaceOption]) {
        let picked = if choice.uses_spaces() {
            first_spaces(spaces)
        } else {
            Vec::new()
        };
        let Some(rule) = crate::matrix::join_rule_for(choice, &picked) else {
            self.toast_text(&gettextrs::gettext(
                "This room isn't in any space yet. Add it to a space first.",
            ));
            self.set_access_busy(true);
            self.load_access();
            return;
        };
        let widening = Widening::of_join_change(current, &rule);
        self.write_widening(widening, move |room| async move {
            crate::matrix::set_join_rule_from(&room, current, rule).await
        });
    }

    /// Returns `None` unless the rule uses spaces.
    pub(super) fn join_spaces_group(&self, access: &Access) -> Option<adw::PreferencesGroup> {
        if !access.join.uses_spaces() {
            return None;
        }
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Spaces whose members can join"))
            .build();
        if access.spaces.is_empty() {
            group.set_description(Some(&gettextrs::gettext("You aren't in any space.")));
        }
        for option in &access.spaces {
            group.add(&self.space_row(access, option));
        }
        Some(group)
    }

    fn space_row(&self, access: &Access, option: &SpaceOption) -> adw::SwitchRow {
        let row = adw::SwitchRow::builder()
            .title(&option.name)
            .use_markup(false)
            .active(option.allowed)
            .sensitive(access.can_join_rule)
            .build();
        if option.holds_room {
            row.set_subtitle(&gettextrs::gettext("In this space"));
        }
        let choice = access.join;
        let spaces = access.spaces.clone();
        let id = option.id.clone();
        row.connect_active_notify(weak!(self as window, move |row| window.toggle_space(
            choice,
            &spaces,
            &id,
            row.is_active()
        )));
        row
    }

    fn toggle_space(&self, choice: JoinKind, spaces: &[SpaceOption], id: &OwnedRoomId, on: bool) {
        let Some(rule) = toggled_spaces(spaces, id, on)
            .and_then(|list| crate::matrix::join_rule_for(choice, &list))
        else {
            self.toast_text(&gettextrs::gettext(
                "Keep at least one space, or select another rule for who can join.",
            ));
            self.set_access_busy(true);
            self.load_access();
            return;
        };
        // Adding a space lets more users in, but removing one doesn't.
        let widening = on.then(|| Widening::of_join(&rule)).flatten();
        let id = id.clone();
        self.write_widening(widening, move |room| async move {
            crate::matrix::set_join_space(&room, choice, &id, on).await
        });
    }

    fn toast_text(&self, text: &str) {
        self.imp()
            .toasts
            .add_toast(crate::support::widgets::plain_toast(text));
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;

    use super::*;

    fn access(join: JoinKind, spaces: Vec<SpaceOption>, can: bool) -> Access {
        Access {
            join,
            offered: crate::matrix::offered_joins(None, join),
            spaces,
            history: HistoryVisibility::Shared,
            published: None,
            guests: false,
            encrypted: None,
            version: None,
            recommended: None,
            can_join_rule: can,
            can_history: can,
            can_guests: can,
            can_encrypt: can,
            can_publish: can,
            can_upgrade: can,
        }
    }

    fn space(id: &str, name: &str, holds_room: bool, allowed: bool) -> SpaceOption {
        SpaceOption {
            id: OwnedRoomId::try_from(id).unwrap(),
            name: name.to_owned(),
            holds_room,
            allowed,
        }
    }

    fn rows(group: &adw::PreferencesGroup) -> Vec<adw::SwitchRow> {
        let mut out = Vec::new();
        let mut stack = vec![group.clone().upcast::<gtk::Widget>()];
        while let Some(widget) = stack.pop() {
            if let Ok(row) = widget.clone().downcast::<adw::SwitchRow>() {
                out.push(row);
                continue;
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        out
    }

    #[test]
    fn other_rule_no_space_list() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let spaces = vec![space("!a:example.org", "A", true, false)];
        assert!(window
            .join_spaces_group(&access(JoinKind::Invite, spaces, true))
            .is_none());
    }

    #[test]
    fn space_rule_lists_spaces() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let spaces = vec![
            space("!a:example.org", "Alpha", true, true),
            space("!b:example.org", "Beta", false, false),
        ];
        let group = window
            .join_spaces_group(&access(JoinKind::Space, spaces, true))
            .expect("a space rule shows its spaces");
        let rows = rows(&group);
        let alpha = rows.iter().find(|r| r.title() == "Alpha").unwrap();
        let beta = rows.iter().find(|r| r.title() == "Beta").unwrap();
        assert!(alpha.is_active() && !beta.is_active());
        assert!(alpha.subtitle().is_some_and(|s| !s.is_empty()));
        assert!(alpha.is_sensitive());
    }

    #[test]
    fn no_power_spaces_read_only() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let spaces = vec![space("!a:example.org", "Alpha", true, true)];
        let group = window
            .join_spaces_group(&access(JoinKind::KnockOrSpace, spaces, false))
            .unwrap();
        assert!(rows(&group).iter().all(|row| !row.is_sensitive()));
    }

    #[test]
    fn space_name_is_plain_text() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let spaces = vec![space("!a:example.org", "<b>A & B</b>", false, true)];
        let group = window
            .join_spaces_group(&access(JoinKind::Space, spaces, true))
            .unwrap();
        assert!(rows(&group).iter().all(|row| !row.uses_markup()));
    }

    #[test]
    fn empty_space_rule_has_description() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let group = window
            .join_spaces_group(&access(JoinKind::Space, Vec::new(), true))
            .unwrap();
        assert!(group.description().is_some());
    }
}
