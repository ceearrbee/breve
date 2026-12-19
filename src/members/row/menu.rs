//! The ⋮ menu of a member row: a `gio::Menu` over the `member.*` actions of [`install_actions`].
//! [`member_menu`] rebuilds the model from [`MemberMenuFacts`] at each bind.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::MemberRow;
use crate::support::actions::simple_action;

const GROUP: &str = "member";

/// What the row offers about the accounts of one identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grouping {
    KeptApart,
    /// One account under an identity. It can leave the group.
    Account,
    /// An identity that can take another account. A grouped one can come apart.
    Person {
        grouped: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent powers over one member, read together"
)]
pub(super) struct MemberMenuFacts {
    pub(super) can_verify: bool,
    pub(super) can_change_power: bool,
    pub(super) can_kick: bool,
    pub(super) can_ban: bool,
    /// The member is banned, and the user can lift it.
    pub(super) can_unban: bool,
    pub(super) grouping: Grouping,
    /// The room's default level, which Member gives.
    pub(super) default_level: i64,
    /// The user's level. A role above it isn't offered.
    pub(super) own_level: i64,
    pub(super) muted: bool,
    /// A member other than the user, who can get an invite to another room.
    pub(super) other: bool,
    pub(super) bot: bool,
    /// The user can remove, ban or mute the member, so a selection takes them.
    pub(super) selectable: bool,
}

// Member is the room's default level. A role above `own_level` is hidden, and the guard refuses it.
fn roles(default_level: i64, own_level: i64) -> Vec<(String, i64)> {
    [
        // The menu forms of the role names, each with a letter.
        (gettextrs::gettext("_Admin"), crate::matrix::power::ADMIN),
        (
            gettextrs::gettext("_Moderator"),
            crate::matrix::power::MODERATOR,
        ),
        (gettextrs::gettext("M_ember"), default_level),
    ]
    .into_iter()
    .filter(|(_, level)| *level <= own_level)
    .collect()
}

fn member_section(facts: MemberMenuFacts) -> gio::Menu {
    let person = gio::Menu::new();
    let profile = gio::MenuItem::new(
        Some(&gettextrs::gettext("View _Profile")),
        Some(&action("profile")),
    );
    profile.set_attribute_value("accel", Some(&"Return".to_variant()));
    person.append_item(&profile);
    if facts.can_verify {
        person.append(
            Some(&gettextrs::gettext("_Verify…")),
            Some(&action("verify")),
        );
    }
    person.append(
        Some(&gettextrs::gettext("_Copy User ID")),
        Some(&action("copy-id")),
    );
    if facts.other {
        person.append(
            Some(&gettextrs::gettext("_Invite to a Room…")),
            Some(&action("invite")),
        );
    }
    if facts.selectable {
        person.append(
            Some(&gettextrs::gettext("_Select")),
            Some(&action("select")),
        );
    }
    person
}

fn action(name: &str) -> String {
    format!("{GROUP}.{name}")
}

fn role_submenu(default_level: i64, own_level: i64) -> gio::Menu {
    let role = gio::Menu::new();
    for (label, level) in roles(default_level, own_level) {
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some(&action("power")), Some(&level.to_variant()));
        role.append_item(&item);
    }
    role.append(
        Some(&gettextrs::gettext("_Set a Level…")),
        Some(&action("set-level")),
    );
    role
}

// Reads the bot settings from Room Settings at each open and hides items with a disabled action.
fn bot_submenu(facts: MemberMenuFacts) -> gio::Menu {
    let bot = gio::Menu::new();
    for (can, label, name) in [
        (facts.can_ban, gettextrs::gettext("_Ban…"), "bot-ban"),
        (facts.can_kick, gettextrs::gettext("_Remove…"), "bot-kick"),
        (
            facts.can_ban,
            gettextrs::gettext("_Add to Ban List…"),
            "list-ban",
        ),
    ] {
        if can {
            let item = gio::MenuItem::new(Some(&label), Some(&action(name)));
            item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
            bot.append_item(&item);
        }
    }
    bot
}

fn accounts_section(grouping: Grouping) -> gio::Menu {
    let accounts = gio::Menu::new();
    match grouping {
        Grouping::KeptApart => accounts.append(
            Some(&gettextrs::gettext("Allow _Grouping This Account")),
            Some(&action("rejoin")),
        ),
        Grouping::Account => accounts.append(
            Some(&gettextrs::gettext("_Not the Same Person")),
            Some(&action("apart")),
        ),
        Grouping::Person { grouped } => {
            accounts.append(
                Some(&gettextrs::gettext("_Link Another Account…")),
                Some(&action("link")),
            );
            if grouped {
                accounts.append(
                    Some(&gettextrs::gettext("_Keep These Accounts Apart")),
                    Some(&action("apart")),
                );
            }
        }
    }
    accounts
}

/// The sections: the member, the role and mute, moderation, and the accounts.
pub(super) fn member_menu(facts: MemberMenuFacts) -> gio::Menu {
    let menu = gio::Menu::new();
    menu.append_section(None, &member_section(facts));

    if facts.can_change_power {
        let power = gio::Menu::new();
        power.append_submenu(
            Some(&gettextrs::gettext("_Role")),
            &role_submenu(facts.default_level, facts.own_level),
        );
        power.append(
            Some(&gettextrs::gettext("_Mute in Room")),
            Some(&action("mute")),
        );
        menu.append_section(None, &power);
    }

    if facts.can_kick || facts.can_ban || facts.can_unban {
        let moderate = gio::Menu::new();
        if facts.can_kick {
            moderate.append(
                Some(&gettextrs::gettext("R_emove from Room…")),
                Some(&action("kick")),
            );
        }
        if facts.can_ban {
            moderate.append(Some(&gettextrs::gettext("_Ban…")), Some(&action("ban")));
        }
        if facts.can_unban {
            moderate.append(Some(&gettextrs::gettext("_Unban…")), Some(&action("unban")));
        }
        if facts.bot {
            moderate.append_submenu(
                Some(&gettextrs::gettext("M_oderation Bot")),
                &bot_submenu(facts),
            );
        }
        menu.append_section(None, &moderate);
    }

    menu.append_section(None, &accounts_section(facts.grouping));
    menu
}

/// Each action reads the member the row holds when it runs. A list row is recycled.
pub(super) fn install_actions(row: &MemberRow) {
    let group = gio::SimpleActionGroup::new();
    let add = |name: &str, run: fn(&MemberRow)| {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(weak!(row, move |_, _| run(&row)));
        group.add_action(&action);
    };
    add("profile", MemberRow::view_profile);
    add("copy-id", MemberRow::copy_user_id);
    add("verify", MemberRow::verify);
    add("invite", MemberRow::invite_elsewhere);
    add("select", MemberRow::select);
    add("kick", |row| row.moderate(crate::moderation::Action::Kick));
    add("ban", |row| row.moderate(crate::moderation::Action::Ban));
    add("unban", |row| {
        row.moderate(crate::moderation::Action::Unban);
    });
    add("bot-ban", |row| {
        row.bot_command(crate::moderation::bot::BotAction::Ban);
    });
    add("bot-kick", |row| {
        row.bot_command(crate::moderation::bot::BotAction::Kick);
    });
    add("list-ban", MemberRow::add_to_ban_list);
    // A check item: the state marks a muted member, and moves after the next list load.
    let mute = gio::SimpleAction::new_stateful("mute", None, &false.to_variant());
    mute.connect_activate(weak!(row, move |action, _| {
        let muted = action
            .state()
            .and_then(|s| s.get::<bool>())
            .unwrap_or(false);
        row.change_level(if muted {
            crate::matrix::power::UserLevel::Unmute
        } else {
            crate::matrix::power::UserLevel::Mute
        });
    }));
    group.add_action(&mute);
    add("set-level", MemberRow::ask_level);
    add("link", MemberRow::link_bound_account);
    add("apart", |row| row.set_bound_kept_apart(true));
    add("rejoin", |row| row.set_bound_kept_apart(false));
    let power =
        gio::SimpleAction::new_stateful("power", Some(glib::VariantTy::INT64), &0_i64.to_variant());
    // The state moves only after the change, when the list reloads and marks it.
    power.connect_activate(weak!(row, move |_, target| {
        if let Some(level) = target.and_then(glib::Variant::get::<i64>) {
            row.change_level(crate::matrix::power::UserLevel::Exact(level));
        }
    }));
    group.add_action(&power);
    row.insert_action_group(GROUP, Some(&group));
    row.imp().actions.set(group).ok();

    // The bot items follow the room's settings at each open.
    row.imp()
        .menu_button
        .connect_active_notify(weak!(row, move |button| {
            if button.is_active() {
                use crate::moderation::bot::BotAction;
                row.set_action_enabled("bot-ban", row.bot_offers(BotAction::Ban));
                row.set_action_enabled("bot-kick", row.bot_offers(BotAction::Kick));
                row.set_action_enabled("list-ban", row.has_ban_list());
            }
        }));
}

impl MemberRow {
    fn action(&self, name: &str) -> Option<gio::SimpleAction> {
        self.imp()
            .actions
            .get()
            .and_then(|group| simple_action(group, name))
    }

    pub(super) fn set_action_enabled(&self, name: &str, enabled: bool) {
        if let Some(action) = self.action(name) {
            action.set_enabled(enabled);
        }
    }

    pub(super) fn mark_muted(&self, muted: bool) {
        if let Some(action) = self.action("mute") {
            action.set_state(&muted.to_variant());
        }
    }

    pub(super) fn mark_power(&self, level: i64) {
        if let Some(action) = self.action("power") {
            action.set_state(&level.to_variant());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{member_menu, Grouping, MemberMenuFacts};
    use crate::support::menu_case::rules;

    const FACTS: MemberMenuFacts = MemberMenuFacts {
        can_verify: true,
        can_change_power: true,
        can_kick: true,
        can_ban: true,
        can_unban: false,
        grouping: Grouping::Person { grouped: true },
        default_level: 0,
        own_level: 100,
        muted: false,
        other: true,
        bot: true,
        selectable: true,
    };

    // The action of each item of each section, in order. A submenu reads as its label.
    fn sections(facts: MemberMenuFacts) -> Vec<Vec<String>> {
        rules::sections(&member_menu(facts))
            .into_iter()
            .map(|section| {
                section
                    .into_iter()
                    .map(|item| item.action.unwrap_or(item.label))
                    .collect()
            })
            .collect()
    }

    // The designed order, one mnemonic letter per item, and Enter on Profile.
    #[test]
    fn member_menu_follows_menu_rules() {
        let menu = member_menu(FACTS);
        assert!(crate::support::menu_case::broken(&menu).is_empty());
        let read = rules::sections(&menu);
        assert!(
            rules::faults(&read).is_empty(),
            "{:?}",
            rules::faults(&read)
        );
        assert_eq!(
            rules::plain_labels(&read),
            [
                vec![
                    "View Profile",
                    "Verify…",
                    "Copy User ID",
                    "Invite to a Room…",
                    "Select"
                ],
                vec!["Role", "Mute in Room"],
                vec!["Remove from Room…", "Ban…", "Moderation Bot"],
                vec!["Link Another Account…", "Keep These Accounts Apart"],
            ]
        );
        assert_eq!(read[0][0].accel.as_deref(), Some("Return"));
        let bot = read[2][2].submenu.as_ref().expect("a submenu");
        assert_eq!(
            rules::plain_labels(bot),
            [vec!["Ban…", "Remove…", "Add to Ban List…"]]
        );
        let actions: Vec<_> = bot[0].iter().filter_map(|i| i.action.clone()).collect();
        assert_eq!(
            actions,
            ["member.bot-ban", "member.bot-kick", "member.list-ban"]
        );
    }

    #[test]
    fn remove_from_room_kicks() {
        let all = sections(FACTS);
        assert_eq!(all[2][0], "member.kick");
        assert_eq!(all[2][1], "member.ban");
    }

    #[test]
    fn role_above_own_level_hidden() {
        let levels: Vec<i64> = super::roles(0, 50)
            .into_iter()
            .map(|(_, level)| level)
            .collect();
        assert_eq!(levels, [50, 0], "no Admin for moderator");
        assert_eq!(super::roles(0, 100).len(), 3);
    }

    #[test]
    fn member_is_default_of_room() {
        let read = rules::sections(&member_menu(MemberMenuFacts {
            default_level: 10,
            own_level: 100,
            ..FACTS
        }));
        let role = read[1][0].submenu.as_ref().expect("a submenu");
        let actions: Vec<_> = role[0].iter().filter_map(|i| i.action.clone()).collect();
        assert_eq!(
            actions,
            [
                "member.power",
                "member.power",
                "member.power",
                "member.set-level"
            ]
        );
        let menu = member_menu(MemberMenuFacts {
            default_level: 10,
            own_level: 100,
            ..FACTS
        });
        let power = gtk::prelude::MenuModelExt::item_link(&menu, 1, gtk::gio::MENU_LINK_SECTION)
            .expect("the power section");
        let submenu = gtk::prelude::MenuModelExt::item_link(&power, 0, gtk::gio::MENU_LINK_SUBMENU)
            .expect("the role submenu");
        let levels: Vec<Option<i64>> = (0..3)
            .map(|index| {
                gtk::prelude::MenuModelExt::item_attribute_value(
                    &submenu,
                    index,
                    gtk::gio::MENU_ATTRIBUTE_TARGET,
                    None,
                )
                .and_then(|value| value.get::<i64>())
            })
            .collect();
        assert_eq!(levels, [Some(100), Some(50), Some(10)]);
    }

    #[test]
    fn mute_is_one_check_item() {
        for muted in [false, true] {
            let all = sections(MemberMenuFacts { muted, ..FACTS });
            assert_eq!(all[1][1], "member.mute");
        }
    }

    #[test]
    fn mute_needs_only_level_power() {
        let all = sections(MemberMenuFacts {
            can_kick: false,
            can_ban: false,
            ..FACTS
        });
        assert_eq!(all[1], ["_Role", "member.mute"]);
        assert!(!all.iter().flatten().any(|name| name == "member.kick"));
    }

    #[test]
    fn banned_member_gets_unban() {
        let all = sections(MemberMenuFacts {
            can_kick: false,
            can_ban: false,
            can_unban: true,
            bot: false,
            ..FACTS
        });
        assert_eq!(all[2], ["member.unban"]);
        let none = sections(MemberMenuFacts {
            can_unban: false,
            ..FACTS
        });
        assert!(!none.iter().flatten().any(|name| name == "member.unban"));
    }

    #[test]
    fn no_bot_no_submenu() {
        let all = sections(MemberMenuFacts {
            bot: false,
            ..FACTS
        });
        assert_eq!(all[2], ["member.kick", "member.ban"]);
    }

    #[test]
    fn powerless_member_no_empty_section() {
        let plain = sections(MemberMenuFacts {
            can_verify: false,
            can_change_power: false,
            can_kick: false,
            can_ban: false,
            can_unban: false,
            grouping: Grouping::KeptApart,
            default_level: 0,
            own_level: 100,
            muted: false,
            other: false,
            bot: false,
            selectable: false,
        });
        assert_eq!(
            plain,
            vec![
                vec!["member.profile".to_owned(), "member.copy-id".to_owned()],
                vec!["member.rejoin".to_owned()],
            ]
        );
    }

    #[test]
    fn invite_offered_except_own_row() {
        assert!(sections(FACTS)[0].contains(&"member.invite".to_owned()));
        let own = sections(MemberMenuFacts {
            other: false,
            ..FACTS
        });
        assert!(
            !own[0].contains(&"member.invite".to_owned()),
            "not on own row"
        );
    }

    #[test]
    fn grouped_person_can_come_apart() {
        let grouped = sections(FACTS);
        assert_eq!(
            grouped.last().expect("a section"),
            &["member.link", "member.apart"]
        );
        let account = sections(MemberMenuFacts {
            grouping: Grouping::Account,
            ..FACTS
        });
        assert_eq!(account.last().expect("a section"), &["member.apart"]);
        let alone = sections(MemberMenuFacts {
            grouping: Grouping::Person { grouped: false },
            ..FACTS
        });
        assert_eq!(alone.last().expect("a section"), &["member.link"]);
    }
}
