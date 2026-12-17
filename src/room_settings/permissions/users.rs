//! Users on the Permissions page: those with their own power level, and muted users.
//! A row opens the user's profile, and its role choice changes the level.

use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;

use super::choices::{label, rule_choices};
use crate::matrix::power::view::{muted, powered, Listed, Permissions};
use crate::matrix::power::{Role, UserLevel};

pub(super) struct Asks {
    pub change: Rc<dyn Fn(OwnedUserId, String, UserLevel)>,
    pub level: Rc<dyn Fn(OwnedUserId, String, i64)>,
    pub profile: Rc<dyn Fn(OwnedUserId)>,
    pub give: Rc<dyn Fn()>,
}

pub(super) fn powered_group(
    permissions: &Permissions,
    asks: &Rc<Asks>,
    read_only: bool,
) -> adw::PreferencesGroup {
    let default = i64::from(permissions.levels.users_default);
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Admins and moderators"))
        .description(
            gettextrs::gettext("Everyone else has the default level, {level}.")
                .replace("{level}", &default.to_string()),
        )
        .build();
    // Add this row first, as later pages of users append at the end of the group.
    if !read_only {
        let give = adw::ActionRow::builder()
            .title(gettextrs::gettext("Assign a role…"))
            .activatable(true)
            .build();
        give.add_prefix(&gtk::Image::from_icon_name("list-add-symbolic"));
        let ask = asks.clone();
        give.connect_activated(move |_| (ask.give)());
        group.add(&give);
    }
    let powered_users = powered(&permissions.levels, &permissions.owners);
    let (held, asks) = (Rc::new(permissions.clone()), asks.clone());
    crate::support::paged::append_paged(
        &group,
        Rc::new(powered_users),
        &gettextrs::gettext("Show More People"),
        Rc::new(move |listed: &Listed| permission_user_row(&held, listed, &asks).upcast()),
    );
    group
}

pub(super) fn muted_group(
    permissions: &Permissions,
    asks: &Rc<Asks>,
) -> Option<adw::PreferencesGroup> {
    let muted_users = muted(&permissions.levels);
    if muted_users.is_empty() {
        return None;
    }
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Muted people"))
        .description(gettextrs::gettext(
            "A muted person can read but can't send messages.",
        ))
        .build();
    let (held, asks) = (Rc::new(permissions.clone()), asks.clone());
    crate::support::paged::append_paged(
        &group,
        Rc::new(muted_users),
        &gettextrs::gettext("Show More People"),
        Rc::new(move |listed: &Listed| muted_row(&held, listed, &asks).upcast()),
    );
    Some(group)
}

fn muted_row(permissions: &Permissions, listed: &Listed, asks: &Rc<Asks>) -> adw::ActionRow {
    let name = permissions.name_of(&listed.user_id);
    let row = base_row(
        &name,
        &role_line(permissions, listed),
        &listed.user_id,
        asks,
    );
    if can_change(permissions, listed) {
        let unmute = gtk::Button::with_label(&gettextrs::gettext("Unmute"));
        unmute.set_valign(gtk::Align::Center);
        // Name the user, so a screen reader says whom each Unmute is for.
        crate::support::widgets::name_control(
            &unmute,
            &gettextrs::gettext("Unmute {name}").replace("{name}", &name),
        );
        let (ask, user) = (asks.clone(), listed.user_id.clone());
        // Off until the page shows the answer, which limits one click to one write.
        unmute.connect_clicked(move |unmute| {
            // The change notes the focused row, and the insensitive button drops the focus.
            (ask.change)(user.clone(), name.clone(), UserLevel::Unmute);
            unmute.set_sensitive(false);
        });
        row.add_suffix(&unmute);
    }
    row
}

// The user's own row adds "You".
fn role_line(permissions: &Permissions, listed: &Listed) -> String {
    let role = Role::of(&permissions.levels, listed.level);
    let line = match role {
        Role::Owner => crate::domain::roles::label(role),
        Role::Level(level) => level.to_string(),
        _ => format!("{} · {}", crate::domain::roles::label(role), listed.level),
    };
    if listed.user_id == permissions.own {
        format!("{line} · {}", gettextrs::gettext("You"))
    } else {
        line
    }
}

fn can_change(permissions: &Permissions, listed: &Listed) -> bool {
    permissions
        .levels
        .user_can_change_user_power_level(&permissions.own, &listed.user_id)
}

fn base_row(name: &str, line: &str, user: &OwnedUserId, asks: &Rc<Asks>) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(name))
        .subtitle(glib::markup_escape_text(line))
        .activatable(true)
        .build();
    let (ask, user) = (asks.clone(), user.clone());
    row.connect_activated(move |_| (ask.profile)(user.clone()));
    row
}

fn permission_user_row(
    permissions: &Permissions,
    listed: &Listed,
    asks: &Rc<Asks>,
) -> adw::ActionRow {
    let name = permissions.name_of(&listed.user_id);
    let row = base_row(
        &name,
        &role_line(permissions, listed),
        &listed.user_id,
        asks,
    );
    if can_change(permissions, listed) {
        row.add_suffix(&role_choice(permissions, listed, &name, asks));
    }
    row
}

fn role_choice(
    permissions: &Permissions,
    listed: &Listed,
    name: &str,
    asks: &Rc<Asks>,
) -> gtk::DropDown {
    let default = i64::from(permissions.levels.users_default);
    let choices = rule_choices(listed.level, permissions.own_level(), default);
    let words: Vec<String> = choices
        .levels
        .iter()
        .map(|level| label(*level, default))
        .chain([gettextrs::gettext("Custom…")])
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let choice = gtk::DropDown::from_strings(&words);
    choice.set_selected(u32::try_from(choices.selected).unwrap_or_default());
    choice.set_valign(gtk::Align::Center);
    choice.set_sensitive(choices.sensitive);
    crate::support::widgets::name_control(
        &choice,
        &gettextrs::gettext("{name}'s role").replace("{name}", name),
    );
    let (ask, user, name, held) = (
        asks.clone(),
        listed.user_id.clone(),
        name.to_owned(),
        listed.level,
    );
    let previous = choices.selected;
    choice.connect_selected_notify(move |choice| {
        let index = usize::try_from(choice.selected()).unwrap_or_default();
        if index == choices.custom() {
            // Reset the choice to the held level. The dialog asks for the number.
            let choice = choice.clone();
            glib::idle_add_local_once(move || {
                choice.set_selected(u32::try_from(previous).unwrap_or_default());
            });
            (ask.level)(user.clone(), name.clone(), held);
        } else if let Some(level) = choices.levels.get(index).filter(|level| **level != held) {
            (ask.change)(user.clone(), name.clone(), user_level(*level, default));
            choice.set_sensitive(false);
        }
    });
    choice
}

// The default level removes the user from the map.
fn user_level(level: i64, default: i64) -> UserLevel {
    if level == default {
        UserLevel::Default
    } else {
        UserLevel::Exact(level)
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, owned_user_id};

    use super::*;

    fn permissions(own: i64) -> Permissions {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content.users.insert(
            owned_user_id!("@me:example.org"),
            matrix_sdk::ruma::Int::new(own).expect("a level"),
        );
        content
            .users
            .insert(owned_user_id!("@mod:example.org"), int!(50));
        content
            .users
            .insert(owned_user_id!("@quiet:example.org"), int!(-1));
        Permissions {
            levels: RoomPowerLevels::new(
                RoomPowerLevelsSource::Original(content),
                &AuthorizationRules::V11,
                Vec::new(),
            ),
            own: owned_user_id!("@me:example.org"),
            owners: Vec::new(),
            names: [(owned_user_id!("@mod:example.org"), "Mo".to_owned())].into(),
            is_space: false,
        }
    }

    fn asks() -> Rc<Asks> {
        Rc::new(Asks {
            change: Rc::new(|_, _, _| {}),
            level: Rc::new(|_, _, _| {}),
            profile: Rc::new(|_| {}),
            give: Rc::new(|| {}),
        })
    }

    fn first<W: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Option<W> {
        crate::support::widgets::descendant::<W>(widget)
    }

    #[test]
    fn change_disables_control() {
        skip_without_gtk!();
        let held = permissions(100);
        let quiet = Listed {
            user_id: owned_user_id!("@quiet:example.org"),
            level: -1,
        };
        let row = muted_row(&held, &quiet, &asks());
        let unmute: gtk::Button = first(row.upcast_ref()).expect("Unmute");
        unmute.emit_clicked();
        assert!(!unmute.is_sensitive());

        let moderator = Listed {
            user_id: owned_user_id!("@mod:example.org"),
            level: 50,
        };
        let choice = role_choice(&held, &moderator, "Mo", &asks());
        assert!(choice.is_sensitive());
        choice.set_selected(0);
        assert!(!choice.is_sensitive());
    }

    #[test]
    fn member_line_names_role_level() {
        let held = permissions(100);
        let line = |user: &str, level| {
            role_line(
                &held,
                &Listed {
                    user_id: OwnedUserId::try_from(user).expect("a user id"),
                    level,
                },
            )
        };
        assert_eq!(line("@mod:example.org", 50), "Moderator · 50");
        assert_eq!(line("@quiet:example.org", -1), "Muted · -1");
        assert_eq!(line("@alice:example.org", 25), "25");
        assert_eq!(line("@root:example.org", i64::MAX), "Owner");
        assert_eq!(line("@me:example.org", 100), "Admin · 100 · You");
    }

    fn rows(widget: &gtk::Widget) -> usize {
        let mut count = usize::from(widget.is::<adw::PreferencesRow>());
        let mut child = widget.first_child();
        while let Some(next) = child {
            count += rows(&next);
            child = next.next_sibling();
        }
        count
    }

    #[test]
    fn many_people_load_by_page() {
        skip_without_gtk!();
        let page = crate::domain::paging::PAGE;
        let mut held = permissions(100);
        for n in 0..250 {
            let user = OwnedUserId::try_from(format!("@q{n}:hs")).expect("a user id");
            held.levels.users.insert(user.clone(), int!(-1));
            let user = OwnedUserId::try_from(format!("@p{n}:hs")).expect("a user id");
            held.levels.users.insert(user, int!(10));
        }
        let quiet = muted_group(&held, &asks()).expect("a muted group");
        assert_eq!(rows(quiet.upcast_ref()), page + 1, "page and Show More");
        let powered = powered_group(&held, &asks(), false);
        // One page, Show More, and the Give a Role row.
        assert_eq!(rows(powered.upcast_ref()), page + 2);
        let read = powered_group(&held, &asks(), true);
        assert_eq!(rows(read.upcast_ref()), page + 1, "no role row");
    }

    #[test]
    fn groups_list_each_person_once() {
        skip_without_gtk!();
        let held = permissions(100);
        let powered = powered_group(&held, &asks(), false);
        assert_eq!(powered.title(), "Admins and moderators");
        let quiet = muted_group(&held, &asks()).expect("a muted group");
        assert_eq!(quiet.title(), "Muted people");
        let mut empty = permissions(100);
        empty
            .levels
            .users
            .remove(&owned_user_id!("@quiet:example.org"));
        assert!(muted_group(&empty, &asks()).is_none());
    }

    #[test]
    fn default_level_removes_user() {
        assert_eq!(user_level(0, 0), UserLevel::Default);
        assert_eq!(user_level(10, 10), UserLevel::Default);
        assert_eq!(user_level(50, 0), UserLevel::Exact(50));
        assert_eq!(user_level(-5, 0), UserLevel::Exact(-5));
    }

    fn buttons(widget: &gtk::Widget, found: &mut Vec<gtk::Button>) {
        if let Some(button) = widget.downcast_ref::<gtk::Button>() {
            found.push(button.clone());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            buttons(&next, found);
            child = next.next_sibling();
        }
    }

    #[test]
    fn unmute_button_names_person() {
        skip_without_gtk!();
        let mut held = permissions(100);
        held.names
            .insert(owned_user_id!("@quiet:example.org"), "Quinn".to_owned());
        let listed = Listed {
            user_id: owned_user_id!("@quiet:example.org"),
            level: -1,
        };
        let row = muted_row(&held, &listed, &asks());
        let mut found = Vec::new();
        buttons(row.upcast_ref(), &mut found);
        let unmute = found
            .iter()
            .find(|button| button.label().as_deref() == Some("Unmute"))
            .expect("an Unmute button");
        assert_eq!(unmute.tooltip_text().as_deref(), Some("Unmute Quinn"));
    }
}
