//! Moderation page of a profile opened in a room.
//! The page stays open after a level change and shows the updated levels.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use super::power_rows::{summary, RoleRows, Standing};
use crate::dialogs::sidebar_window::SidebarWindow;
use crate::matrix::power::{self, Change, Committed, UserLevel};
use crate::matrix::MemberInfo;
use crate::moderation::{Action, Target};

/// Adds the page once the permissions load and allow an action. A hidden page has no sidebar row.
pub(super) fn add_page(shell: &SidebarWindow, room: Room, user_id: &str) {
    let page = adw::PreferencesPage::new();
    shell.add_page(
        &page,
        &gettextrs::gettext("Moderation"),
        "security-high-symbolic",
    );
    // Hide the page itself, which is what `sidebar_window` checks.
    page.set_visible(false);
    let Ok(uid) = OwnedUserId::try_from(user_id.to_owned()) else {
        return;
    };
    let refresh = shell.refresher();
    glib::spawn_future_local(glib::clone!(
        #[weak]
        page,
        #[weak(rename_to = window)]
        shell.window,
        async move {
            let loaded = {
                let (room, uid) = (room.clone(), uid.clone());
                crate::support::runtime::spawn_tokio(async move {
                    let info = crate::matrix::member_info(&room, &uid).await?;
                    Some((info, crate::matrix::own_power_level(&room).await))
                })
                .await
                .unwrap_or_default()
            };
            let Some((info, own)) = loaded else {
                return;
            };
            if !(info.can_change_power
                || info.can_kick
                || info.can_ban
                || info.can_unban
                || info.can_redact_others)
            {
                return;
            }
            fill(&page, &window, &room, &info, own);
            page.set_visible(true);
            refresh();
        }
    ));
}

fn fill(
    page: &adw::PreferencesPage,
    window: &adw::Window,
    room: &Room,
    info: &MemberInfo,
    own: i64,
) {
    let target = target(info);
    let actions = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Actions"))
        .build();
    if info.can_change_power {
        let standing = Standing {
            level: info.power_level,
            default: info.default_level,
            muted: info.muted,
            own,
        };
        let controls = PowerControls::new(window, room, &target, standing);
        if let Some(rows) = controls.rows.get() {
            page.add(&rows.group);
        }
        actions.add(&controls.mute);
        // The handlers hold the controls weakly. The page keeps them alive.
        crate::support::widgets::on_destroy(page, move || drop(controls));
    }
    let moderate = |action: Action, close: bool| {
        let row = action_row(&action_title(action), &action_subtitle(action));
        let (room, target, window) = (room.clone(), target.clone(), window.downgrade());
        let can_redact = info.can_redact_others;
        row.connect_activated(move |row| {
            let window = window.clone();
            crate::moderation::moderate(
                row,
                room.clone(),
                action,
                target.clone(),
                "",
                can_redact,
                move || {
                    if let Some(window) = window.upgrade().filter(|_| close) {
                        gtk::prelude::GtkWindowExt::close(&window);
                    }
                },
            );
        });
        row
    };
    if info.can_redact_others {
        actions.add(&moderate(Action::Delete, false));
    }
    if info.can_kick {
        actions.add(&moderate(Action::Kick, true));
    }
    if info.can_ban {
        actions.add(&moderate(Action::Ban, true));
    }
    if info.can_unban {
        actions.add(&moderate(Action::Unban, true));
    }
    if info.can_change_power
        || info.can_redact_others
        || info.can_kick
        || info.can_ban
        || info.can_unban
    {
        page.add(&actions);
    }
    if let Some(group) = bot_group(room, &target, info) {
        page.add(&group);
    }
}

// Target named by nickname, else homeserver name, else user ID.
fn target(info: &MemberInfo) -> Target {
    Target {
        user_id: info.user_id.clone(),
        name: crate::models::member_display_name(
            info.display_name.as_deref(),
            info.user_id.as_str(),
        ),
    }
}

fn action_title(action: Action) -> String {
    match action {
        Action::Delete => gettextrs::gettext("Delete Recent Messages…"),
        Action::Kick => gettextrs::gettext("Remove from Room…"),
        Action::Ban => gettextrs::gettext("Ban…"),
        Action::Unban => gettextrs::gettext("Unban…"),
    }
}

fn action_subtitle(action: Action) -> String {
    match action {
        Action::Delete => gettextrs::gettext("Up to 50 messages that this device has"),
        Action::Kick => gettextrs::gettext("Remove from the room. They can join again."),
        Action::Ban => gettextrs::gettext("Remove from the room. They can't join again."),
        Action::Unban => gettextrs::gettext("Let them join the room again"),
    }
}

fn action_row(title: &str, subtitle: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row
}

// Room bot commands the user can send. `None` if the bot is off or takes none of them.
fn bot_group(room: &Room, target: &Target, info: &MemberInfo) -> Option<adw::PreferencesGroup> {
    use crate::moderation::bot::{offers, BotAction};
    let room_id = room.room_id().as_str();
    let commands = [
        (
            info.can_ban,
            BotAction::Ban,
            gettextrs::gettext("Send Bot Ban…"),
            gettextrs::gettext("The bot bans this person in every room it protects"),
        ),
        (
            info.can_kick,
            BotAction::Kick,
            gettextrs::gettext("Send Bot Remove…"),
            gettextrs::gettext("The bot removes this person from every room it protects"),
        ),
    ];
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Moderation bot"))
        .build();
    let mut any = false;
    for (can, action, title, subtitle) in commands {
        if !(can && offers(room_id, action)) {
            continue;
        }
        let row = action_row(&title, &subtitle);
        let (room, target) = (room.clone(), target.clone());
        row.connect_activated(move |row| {
            crate::moderation::bot::begin(row, &room, target.clone(), action);
        });
        group.add(&row);
        any = true;
    }
    if info.can_ban && crate::moderation::bot::list::has_list(room_id) {
        let row = action_row(
            &gettextrs::gettext("Add to Ban List…"),
            &gettextrs::gettext("Adds a ban rule for bots watching this list."),
        );
        let (room, target) = (room.clone(), target.clone());
        row.connect_activated(move |row| {
            crate::moderation::bot::list::add(row, &room, target.clone());
        });
        group.add(&row);
        any = true;
    }
    any.then_some(group)
}

struct PowerControls {
    standing: Cell<Standing>,
    rows: OnceCell<RoleRows>,
    mute: adw::SwitchRow,
    quiet: Cell<bool>,
    room: Room,
    target: Target,
    window: glib::WeakRef<adw::Window>,
}

impl PowerControls {
    fn new(window: &adw::Window, room: &Room, target: &Target, standing: Standing) -> Rc<Self> {
        let mute = adw::SwitchRow::builder()
            .title(gettextrs::gettext("Mute in this room"))
            .subtitle(gettextrs::gettext(
                "Can read, but can't send messages, reactions or polls. Name changes, typing notices and read receipts still work.",
            ))
            .build();
        let controls = Rc::new(Self {
            standing: Cell::new(standing),
            rows: OnceCell::new(),
            mute,
            quiet: Cell::new(false),
            room: room.clone(),
            target: target.clone(),
            window: window.downgrade(),
        });
        let weak = Rc::downgrade(&controls);
        let rows = RoleRows::new(standing, move |to| {
            if let Some(controls) = weak.upgrade() {
                controls.ask(to);
            }
        });
        controls.rows.set(rows).ok();
        let weak = Rc::downgrade(&controls);
        controls.mute.connect_active_notify(move |row| {
            let Some(controls) = weak.upgrade().filter(|controls| !controls.quiet.get()) else {
                return;
            };
            controls.ask(if row.is_active() {
                UserLevel::Mute
            } else {
                UserLevel::Unmute
            });
        });
        controls.show(standing);
        controls
    }

    fn ask(self: &Rc<Self>, to: UserLevel) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        self.set_busy(true);
        let change = Change::Person {
            user_id: self.target.user_id.clone(),
            to,
        };
        let weak = Rc::downgrade(self);
        crate::moderation::change_power(
            &window,
            self.room.clone(),
            &self.target.name,
            change,
            move |done| {
                let Some(controls) = weak.upgrade() else {
                    return;
                };
                controls.set_busy(false);
                let standing = done.map_or(controls.standing.get(), |committed| {
                    controls.after(&committed)
                });
                controls.show(standing);
            },
        );
    }

    fn after(&self, committed: &Committed) -> Standing {
        let levels = &committed.after;
        let level = power::flatten(levels.for_user(&self.target.user_id));
        Standing {
            level,
            default: levels.users_default.into(),
            muted: power::mute::is_muted(levels, level),
            own: self.standing.get().own,
        }
    }

    fn show(&self, standing: Standing) {
        self.standing.set(standing);
        self.quiet.set(true);
        if let Some(rows) = self.rows.get() {
            rows.show(standing);
            rows.group
                .set_description(Some(&summary(&self.target.name, standing)));
        }
        self.mute.set_active(standing.muted);
        self.quiet.set(false);
    }

    fn set_busy(&self, busy: bool) {
        if let Some(rows) = self.rows.get() {
            rows.group.set_sensitive(!busy);
        }
        self.mute.set_sensitive(!busy);
    }
}
