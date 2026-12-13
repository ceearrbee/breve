//! Whether the moderation bot has the power to ban, redact and change the server ACL. A bot that
//! lacks one stops that work and only says so in its own room, so this group surfaces it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;

use crate::matrix::power::bot::{bot_needs, BotNeeds};

pub(super) struct Health {
    pub group: adw::PreferencesGroup,
    rows: [(adw::ActionRow, gtk::Label); 3],
    shown: RefCell<Option<OwnedUserId>>,
    room: RefCell<Option<matrix_sdk::Room>>,
    generation: Rc<crate::support::generation::Generation>,
    // The viewer can ban, which shows the moderation groups.
    permitted: Rc<Cell<bool>>,
    // A bot account is watched and its power levels are read.
    ready: Rc<Cell<bool>>,
}

impl Health {
    pub(super) fn new() -> Self {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("What the bot can do here"))
            .visible(false)
            .build();
        let rows = [
            gettextrs::gettext("Ban people"),
            gettextrs::gettext("Delete other people's messages"),
            gettextrs::gettext("Change the server access list"),
        ]
        .map(|title| {
            let row = adw::ActionRow::builder().title(title).build();
            let mark = gtk::Label::new(None);
            row.add_suffix(&mark);
            group.add(&row);
            (row, mark)
        });
        Self {
            group,
            rows,
            shown: RefCell::new(None),
            room: RefCell::new(None),
            generation: Rc::default(),
            permitted: Rc::default(),
            ready: Rc::default(),
        }
    }

    /// Shows the group only to a viewer who can ban. Call after any other change of its
    /// visibility.
    pub(super) fn permit(&self, on: bool) {
        self.permitted.set(on);
        follow(&self.group, &self.permitted, &self.ready);
    }

    /// Rereads the levels and keeps the group visible. Hiding it unmaps it, and the next map would
    /// read again.
    pub(super) fn again(&self) {
        self.read();
    }

    /// Hides the group until the levels of a new account are read, and when there is none.
    pub(super) fn show(&self, room: Option<matrix_sdk::Room>, account: Option<OwnedUserId>) {
        if *self.shown.borrow() == account {
            return;
        }
        self.shown.replace(account);
        self.room.replace(room);
        self.ready.set(false);
        follow(&self.group, &self.permitted, &self.ready);
        self.read();
    }

    fn read(&self) {
        let stamp = self.generation.bump();
        let room = self.room.borrow().clone();
        let account = self.shown.borrow().clone();
        let (Some(room), Some(account)) = (room, account) else {
            return;
        };
        let group = self.group.downgrade();
        let rows = self.rows.clone();
        let generation = self.generation.clone();
        let (permitted, ready) = (Rc::clone(&self.permitted), Rc::clone(&self.ready));
        glib::spawn_future_local(async move {
            let bot = account.clone();
            // A store with no power levels means the level is unknown, not 0.
            let read = crate::support::runtime::spawn_tokio(async move {
                let levels = room.power_levels().await.ok()?;
                let level = crate::matrix::power::flatten(levels.for_user(&bot));
                Some((bot_needs(&levels, &bot), level))
            })
            .await
            .unwrap_or_default();
            let (needs, level) = (read.map(|(needs, _)| needs), read.map(|(_, level)| level));
            let Some(group) = group.upgrade() else {
                return;
            };
            if !generation.is_current(stamp) {
                return;
            }
            group.set_description(Some(&level_line(account.as_str(), level)));
            for ((_, mark), can) in rows.iter().zip(marks(needs)) {
                let (sign, classes, words): (&str, &[&str], String) = match can {
                    Some(true) => ("✓", &["success"], gettextrs::gettext("Permitted")),
                    Some(false) => ("✗", &["error"], gettextrs::gettext("The bot can't do this")),
                    None => ("?", &["dimmed"], gettextrs::gettext("Unknown")),
                };
                mark.set_label(sign);
                mark.set_css_classes(classes);
                crate::support::widgets::name_control(mark, &words);
            }
            ready.set(true);
            follow(&group, &permitted, &ready);
        });
    }
}

fn follow(group: &adw::PreferencesGroup, permitted: &Cell<bool>, ready: &Cell<bool>) {
    group.set_visible(permitted.get() && ready.get());
}

fn marks(needs: Option<BotNeeds>) -> [Option<bool>; 3] {
    needs.map_or([None; 3], |needs| {
        [Some(needs.ban), Some(needs.redact), Some(needs.server_acl)]
    })
}

fn level_line(account: &str, level: Option<i64>) -> String {
    let Some(level) = level else {
        return gettextrs::gettext("Breve couldn't read the power levels of this room.");
    };
    let level = if level == i64::MAX {
        "∞".to_owned()
    } else {
        level.to_string()
    };
    gettextrs::gettext("{bot} has power level {level} in this room.")
        .replace("{bot}", &glib::markup_escape_text(account))
        .replace("{level}", &level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moderator_with_bot_sees_group() {
        skip_without_gtk!();
        let health = Health::new();
        health.permit(true);
        assert!(!health.group.is_visible(), "no bot account");
        health.ready.set(true);
        health.permit(false);
        assert!(!health.group.is_visible(), "member can't ban");
        health.group.set_visible(true);
        health.permit(false);
        assert!(!health.group.is_visible(), "page loop doesn't win");
        health.permit(true);
        assert!(health.group.is_visible());
    }

    // A read on map keeps the group up. Otherwise it would unmap and map again in a loop.
    #[test]
    fn reread_leaves_group_visible() {
        skip_without_gtk!();
        let (_server, room) = crate::test_support::mock_room_on_worker();
        let health = Health::new();
        health.permit(true);
        health
            .shown
            .replace(Some(matrix_sdk::ruma::owned_user_id!("@bot:example.org")));
        health.room.replace(Some(room));
        health.ready.set(true);
        follow(&health.group, &health.permitted, &health.ready);
        health.again();
        assert!(health.group.is_visible());
    }

    #[test]
    fn line_names_bot_level() {
        assert_eq!(
            level_line("@bot:example.org", Some(100)),
            "@bot:example.org has power level 100 in this room."
        );
        assert!(level_line("@bot:example.org", Some(i64::MAX)).contains('∞'));
    }

    #[test]
    fn line_escapes_bot() {
        let line = level_line("@a&b<i>:hs", Some(50));
        assert!(line.starts_with("@a&amp;b&lt;i&gt;:hs "), "{line}");
    }

    #[test]
    fn marks_follow_rows() {
        let needs = BotNeeds {
            ban: true,
            redact: false,
            server_acl: true,
        };
        assert_eq!(marks(Some(needs)), [Some(true), Some(false), Some(true)]);
    }

    #[test]
    fn unknown_power_level_marks_nothing() {
        assert_eq!(
            level_line("@bot:example.org", None),
            "Breve couldn't read the power levels of this room."
        );
        assert_eq!(marks(None), [None; 3]);
    }

    #[test]
    fn no_account_hides_group() {
        skip_without_gtk!();
        let health = Health::new();
        health.show(None, None);
        assert!(!health.group.is_visible());
    }

    #[test]
    fn new_account_stales_last_read() {
        skip_without_gtk!();
        let health = Health::new();
        let first = health.generation.current();
        health.show(
            None,
            Some(matrix_sdk::ruma::owned_user_id!("@alice:example.org")),
        );
        health.show(
            None,
            Some(matrix_sdk::ruma::owned_user_id!("@bob:example.org")),
        );
        assert_eq!(health.generation.current(), first + 2);
        health.show(
            None,
            Some(matrix_sdk::ruma::owned_user_id!("@bob:example.org")),
        );
        assert_eq!(
            health.generation.current(),
            first + 2,
            "same account: no reread"
        );
    }

    #[test]
    fn page_shown_again_rereads_levels() {
        skip_without_gtk!();
        let health = Health::new();
        let bot = matrix_sdk::ruma::owned_user_id!("@alice:example.org");
        health.show(None, Some(bot.clone()));
        let first = health.generation.current();
        health.show(None, Some(bot));
        assert_eq!(
            health.generation.current(),
            first,
            "same account: no reread"
        );
        health.again();
        assert_eq!(health.generation.current(), first + 1, "show again rereads");
    }
}
