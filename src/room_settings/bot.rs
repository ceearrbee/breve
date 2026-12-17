//! Moderation page of Room Settings. The room's ban bot is kept in `GSettings` on this device.
//! [`crate::moderation::bot`] sends the command.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{bot_health, bot_room, RoomObject, RoomSettingsWindow};
use crate::moderation::bot::config::{self, BotConfig};
use crate::moderation::bot::route;
use crate::moderation::bot::template::{BotAction, Preset, TemplateError, ALL_PRESETS};

impl RoomSettingsWindow {
    /// Safe to call again, as it removes the old groups first.
    pub(super) fn build_moderation_page(&self, room: &RoomObject) {
        // The moderation groups go after the access groups on the same page.
        let page = self.imp().access_page.get();
        for group in self.imp().moderation_groups.take() {
            page.remove(&group);
        }
        let groups = groups(self, room);
        let shown = self.imp().moderation_shown.get();
        for group in &groups {
            group.set_visible(shown);
            page.add(group);
        }
        self.imp().moderation_groups.replace(groups);
        self.permit_bot_health(shown);
    }

    /// Call after the moderation groups change visibility. The health group also needs a bot.
    pub(super) fn permit_bot_health(&self, shown: bool) {
        if let Some(health) = self.imp().bot_health.borrow().upgrade() {
            health.permit(shown);
        }
    }
}

pub(super) type Commit = Rc<dyn Fn(&dyn Fn(&mut BotConfig))>;

struct Preview {
    template: adw::ActionRow,
    example: adw::ActionRow,
    unban: adw::ActionRow,
    kick: adw::ActionRow,
}

fn groups(window: &RoomSettingsWindow, room: &RoomObject) -> Vec<adw::PreferencesGroup> {
    let room_id = room.room_id();
    let held = config::load(&room_id).unwrap_or_default();
    build(
        window,
        room,
        &held,
        Rc::new(move |config| keep(&room_id, config)),
    )
}

fn keep(room_id: &str, config: &BotConfig) {
    if *config == BotConfig::default() {
        config::clear(room_id);
    } else {
        config::save(room_id, config);
    }
}

// The rest of the page shows only while the switch is on, so saved settings can't suggest a bot.
fn build(
    window: &RoomSettingsWindow,
    room: &RoomObject,
    held: &BotConfig,
    persist: Rc<dyn Fn(&BotConfig)>,
) -> Vec<adw::PreferencesGroup> {
    let state = Rc::new(RefCell::new(held.clone()));
    let preview = Rc::new(Preview {
        template: property_row(&gettextrs::gettext("Command")),
        example: property_row(&gettextrs::gettext("Ban command")),
        unban: property_row(&gettextrs::gettext("Unban command")),
        kick: property_row(&gettextrs::gettext("Remove command")),
    });
    show_preview(&preview, held);
    let health = Rc::new(bot_health::Health::new());
    window.imp().bot_health.replace(Rc::downgrade(&health));
    health.permit(window.imp().moderation_shown.get());
    health.show(room.room(), watched(held));
    // Power levels can change while the page is hidden, so each show reads them again.
    health.group.connect_map(weak!(health, move |_| {
        health.again();
    }));
    let commit: Commit = {
        let preview = Rc::downgrade(&preview);
        let (health_ref, sdk_room) = (Rc::downgrade(&health), room.room());
        Rc::new(move |edit: &dyn Fn(&mut BotConfig)| {
            // Don't hold a borrow across the calls below. A GTK signal they raise can commit again.
            let config = {
                let mut held = state.borrow_mut();
                edit(&mut held);
                held.clone()
            };
            persist(&config);
            if let Some(preview) = preview.upgrade() {
                show_preview(&preview, &config);
            }
            if let Some(health) = health_ref.upgrade() {
                health.show(sdk_room.clone(), watched(&config));
            }
        })
    };

    let details = details_group(window, room, held, &commit);
    let list = list_group(held, &commit);
    let example = example_group(&preview);
    let health_group = health.group.clone();
    // The rows hold the preview and health only weakly. The group keeps them alive.
    crate::support::widgets::on_destroy(&example, move || drop((preview, health)));
    let switch = switch_group(
        held,
        &commit,
        &[details.clone(), list.clone(), example.clone()],
    );
    vec![switch, details, list, example, health_group]
}

fn watched(config: &BotConfig) -> Option<matrix_sdk::ruma::OwnedUserId> {
    config.enabled.then(|| config.account()).flatten()
}

fn switch_group(
    held: &BotConfig,
    commit: &Commit,
    follow: &[adw::PreferencesGroup],
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Ban bot"))
        .description(gettextrs::gettext(
            "Send ban commands to a moderation bot from the menu of a person or a message. \
             These settings stay on this device.",
        ))
        .build();
    let switch = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Use a ban bot in this room"))
        .subtitle(gettextrs::gettext(
            "When off, no menu offers Send Bot Ban. The settings below stay as they are.",
        ))
        .active(held.enabled)
        .build();
    let follow = follow.to_vec();
    for other in &follow {
        other.set_visible(held.enabled);
    }
    switch.connect_active_notify(glib::clone!(
        #[strong]
        commit,
        #[strong]
        follow,
        move |switch| {
            let on = switch.is_active();
            commit(&|config| config.enabled = on);
            for other in &follow {
                other.set_visible(on);
            }
        }
    ));
    group.add(&switch);
    group
}

fn details_group(
    window: &RoomSettingsWindow,
    room: &RoomObject,
    held: &BotConfig,
    commit: &Commit,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Bot"))
        .description(gettextrs::gettext(
            "The bot reads commands in the bot room. Custom commands can use {user}, \
             {list}, {reason}, and {room}. Breve checks the bot account's power here \
             before making changes.",
        ))
        .build();
    let tooltip = gettextrs::gettext("Command template. Use {user}, {list}, {reason}, and {room}.");
    let custom: [adw::EntryRow; 3] = [
        entry_row(
            &gettextrs::gettext("Ban command"),
            &tooltip,
            &held.custom,
            commit.clone(),
            |config, text| config.custom = text,
        ),
        entry_row(
            &gettextrs::gettext("Unban command"),
            &tooltip,
            &held.custom_unban,
            commit.clone(),
            |config, text| config.custom_unban = text,
        ),
        entry_row(
            &gettextrs::gettext("Remove command"),
            &tooltip,
            &held.custom_kick,
            commit.clone(),
            |config, text| config.custom_kick = text,
        ),
    ];
    group.add(&preset_row(held, &custom, commit.clone()));
    for row in &custom {
        row.set_visible(held.preset() == Preset::Custom);
        group.add(row);
    }
    let (choice, text) = bot_room::rows(room, held, commit);
    choice.add_suffix(&check_button(window, room, &text));
    group.add(&choice);
    group.add(&text);
    group.add(&entry_row(
        &gettextrs::gettext("Bot account"),
        &gettextrs::gettext(
            "The bot's Matrix ID. Breve checks its power in this room and asks before a change weakens it.",
        ),
        &held.bot_account,
        commit.clone(),
        |config, text| config.bot_account = text,
    ));
    let reason = entry_row(
        &gettextrs::gettext("Default reason"),
        &gettextrs::gettext("The reason that the confirmation dialog shows by default."),
        &held.reason,
        commit.clone(),
        |config, text| config.reason = text,
    );
    reason.set_input_hints(crate::support::widgets::PROSE);
    group.add(&reason);
    group
}

fn list_group(held: &BotConfig, commit: &Commit) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Ban list"))
        .description(gettextrs::gettext(
            "The ban list and its room (such as #list:example.org) where Add to Ban List \
             writes rules. Leave the list name blank to let the bot choose.",
        ))
        .build();
    group.add(&entry_row(
        &gettextrs::gettext("Ban list name"),
        &gettextrs::gettext("The list the bot bans on. Leave it empty to let the bot choose."),
        &held.list,
        commit.clone(),
        |config, text| config.list = text,
    ));
    group.add(&entry_row(
        &gettextrs::gettext("Ban list room"),
        &gettextrs::gettext(
            "The room that holds the ban list the bot watches, for example #list:example.org. Add to Ban List writes a rule there.",
        ),
        &held.list_room,
        commit.clone(),
        |config, text| config.list_room = text,
    ));
    group
}

fn example_group(preview: &Preview) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Example"))
        .description(gettextrs::gettext(
            "The bot's command, and the message for an example person. \
             You see the real message before it is sent.",
        ))
        .build();
    group.add(&preview.template);
    group.add(&preview.example);
    group.add(&preview.unban);
    group.add(&preview.kick);
    group
}

fn property_row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle_selectable(true)
        .build();
    row.add_css_class("property");
    row
}

fn preset_row(held: &BotConfig, custom: &[adw::EntryRow; 3], commit: Commit) -> adw::ComboRow {
    let names: Vec<String> = ALL_PRESETS.iter().map(|preset| preset.name()).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let row = adw::ComboRow::builder()
        .title(gettextrs::gettext("Bot"))
        .model(&gtk::StringList::new(&names))
        .build();
    row.set_selected(preset_index(held.preset()));
    let custom = custom.clone();
    row.connect_selected_notify(move |row| {
        let preset = preset_at(row.selected());
        for command in &custom {
            command.set_visible(preset == Preset::Custom);
        }
        commit(&|config| preset.as_key().clone_into(&mut config.preset));
    });
    row
}

pub(super) fn entry_row(
    title: &str,
    tooltip: &str,
    text: &str,
    commit: Commit,
    set: fn(&mut BotConfig, String),
) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(title)
        .text(text)
        .show_apply_button(true)
        .tooltip_text(tooltip)
        .input_hints(crate::support::widgets::IDENTIFIER)
        .build();
    // Screen readers don't read a tooltip as a description.
    row.upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Description(tooltip)]);
    row.connect_apply(move |row| {
        let text = row.text().trim().to_owned();
        commit(&|config| set(config, text.clone()));
    });
    row
}

fn check_button(
    window: &RoomSettingsWindow,
    room: &RoomObject,
    room_row: &adw::EntryRow,
) -> gtk::Button {
    let button = gtk::Button::builder()
        .label(gettextrs::gettext("Test"))
        .valign(gtk::Align::Center)
        .tooltip_text(gettextrs::gettext(
            "Make sure you're in the bot room and can send messages there.",
        ))
        .build();
    button.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        room_row,
        #[weak]
        room,
        move |button| {
            let Some(client) = room.room().map(|room| room.client()) else {
                return;
            };
            let config = BotConfig {
                bot_room: room_row.text().trim().to_owned(),
                ..BotConfig::default()
            };
            button.set_sensitive(false);
            glib::spawn_future_local(glib::clone!(
                #[weak]
                window,
                #[weak]
                button,
                async move {
                    let checked = crate::support::runtime::spawn_tokio(async move {
                        route::resolve(&client, &config).await
                    })
                    .await;
                    button.set_sensitive(true);
                    crate::support::widgets::refocus(&button);
                    let Ok(checked) = checked else {
                        return;
                    };
                    crate::support::widgets::toast_near(
                        &window,
                        &check_words(checked.map(|found| found.name)),
                    );
                }
            ));
        }
    ));
    button
}

fn check_words(checked: Result<String, route::Refusal>) -> String {
    match checked {
        Ok(name) => gettextrs::gettext("You're in {room} and can send messages there.")
            .replace("{room}", &name),
        Err(refusal) => refusal.words(),
    }
}

fn show_preview(preview: &Preview, config: &BotConfig) {
    show_text(&preview.template, config.template(BotAction::Ban));
    show_text(&preview.example, config.preview(BotAction::Ban));
    for (row, action) in [
        (&preview.unban, BotAction::Unban),
        (&preview.kick, BotAction::Kick),
    ] {
        row.set_visible(config.offers(action));
        show_text(row, config.preview(action));
    }
}

fn show_text(row: &adw::ActionRow, text: Result<String, TemplateError>) {
    match text {
        Ok(text) => {
            row.set_subtitle(&glib::markup_escape_text(&text));
            row.remove_css_class("error");
        }
        Err(error) => {
            row.set_subtitle(&glib::markup_escape_text(&error.words()));
            row.add_css_class("error");
        }
    }
}

fn preset_index(preset: Preset) -> u32 {
    ALL_PRESETS
        .iter()
        .position(|other| *other == preset)
        .and_then(|index| u32::try_from(index).ok())
        .unwrap_or(0)
}

fn preset_at(index: u32) -> Preset {
    usize::try_from(index)
        .ok()
        .and_then(|index| ALL_PRESETS.get(index).copied())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moderation::bot::route::Refusal;

    #[test]
    fn choice_row_and_presets_agree() {
        for (position, preset) in ALL_PRESETS.into_iter().enumerate() {
            let index = u32::try_from(position).expect("small");
            assert_eq!(preset_index(preset), index);
            assert_eq!(preset_at(index), preset);
        }
        assert_eq!(preset_at(99), Preset::default());
    }

    fn bare_room(id: &str) -> RoomObject {
        crate::test_support::room_object(id, "Test Room")
    }

    fn descendants(root: &gtk::Widget) -> Vec<gtk::Widget> {
        let mut found = Vec::new();
        let mut child = root.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            found.extend(descendants(&widget));
            found.push(widget);
        }
        found
    }

    fn row_titled(group: &adw::PreferencesGroup, title: &str) -> adw::ActionRow {
        descendants(group.upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast::<adw::ActionRow>().ok())
            .find(|row| row.title() == title)
            .expect("a row with that title")
    }

    fn switch_of(group: &adw::PreferencesGroup) -> adw::SwitchRow {
        descendants(group.upcast_ref())
            .into_iter()
            .find_map(|widget| widget.downcast::<adw::SwitchRow>().ok())
            .expect("the switch")
    }

    type Kept = Rc<RefCell<Option<BotConfig>>>;

    fn page(held: &BotConfig) -> (Vec<adw::PreferencesGroup>, Kept) {
        let kept = Kept::default();
        let persist = {
            let kept = kept.clone();
            Rc::new(move |config: &BotConfig| {
                kept.replace(Some(config.clone()));
            })
        };
        let window = RoomSettingsWindow::default();
        (
            build(&window, &bare_room("!bots-page:example.org"), held, persist),
            kept,
        )
    }

    #[test]
    fn switch_shows_settings_and_command() {
        skip_without_gtk!();
        let (groups, kept) = page(&BotConfig::default());
        assert_eq!(groups.len(), 5);
        assert!(!groups[4].is_visible(), "no account, no health");
        assert!(groups[0].is_visible());
        assert!(!groups[1].is_visible() && !groups[2].is_visible() && !groups[3].is_visible());

        switch_of(&groups[0]).set_active(true);
        assert!(groups[1].is_visible() && groups[2].is_visible() && groups[3].is_visible());
        assert!(kept.borrow().as_ref().is_some_and(|config| config.enabled));
        let command = row_titled(&groups[3], "Command");
        assert_eq!(
            command.subtitle().as_deref(),
            Some("!draupnir ban {user} {list} {reason}")
        );
        let example = row_titled(&groups[3], "Ban command");
        assert!(example
            .subtitle()
            .is_some_and(|text| text.starts_with("!draupnir ban @spammer:example.org")));
        let kick = row_titled(&groups[3], "Remove command");
        assert!(kick.is_visible());
        assert!(kick
            .subtitle()
            .is_some_and(|text| text.starts_with("!draupnir kick @spammer:example.org")));
    }

    #[test]
    fn custom_bot_hides_unset_commands() {
        skip_without_gtk!();
        let (groups, _) = page(&BotConfig {
            enabled: true,
            preset: "custom".to_owned(),
            custom: "!mod ban {user}".to_owned(),
            ..BotConfig::default()
        });
        assert!(!row_titled(&groups[3], "Unban command").is_visible());
        let (groups, _) = page(&BotConfig {
            enabled: true,
            preset: "custom".to_owned(),
            custom: "!mod ban {user}".to_owned(),
            custom_unban: "!mod unban {user}".to_owned(),
            ..BotConfig::default()
        });
        let unban = row_titled(&groups[3], "Unban command");
        assert!(unban.is_visible());
        assert_eq!(
            unban.subtitle().as_deref(),
            Some("!mod unban @spammer:example.org")
        );
    }

    #[test]
    fn turning_bot_off_hides_groups() {
        skip_without_gtk!();
        let (groups, kept) = page(&BotConfig {
            enabled: true,
            bot_room: "!bots:example.org".to_owned(),
            ..BotConfig::default()
        });
        assert!(groups[1].is_visible(), "enabled room shows settings");

        switch_of(&groups[0]).set_active(false);
        assert!(!groups[1].is_visible() && !groups[2].is_visible() && !groups[3].is_visible());
        let kept = kept.borrow().clone().expect("the page kept the change");
        assert!(!kept.enabled);
        assert_eq!(kept.bot_room, "!bots:example.org");
    }

    #[test]
    fn command_follows_selected_bot() {
        skip_without_gtk!();
        let (groups, _) = page(&BotConfig {
            enabled: true,
            preset: "plain".to_owned(),
            ..BotConfig::default()
        });
        let command = row_titled(&groups[3], "Command");
        assert_eq!(
            command.subtitle().as_deref(),
            Some("!ban {user} {list} {reason}")
        );
        let (groups, _) = page(&BotConfig {
            enabled: true,
            preset: "custom".to_owned(),
            ..BotConfig::default()
        });
        assert!(row_titled(&groups[3], "Command").has_css_class("error"));
    }

    #[test]
    fn check_message_names_room_reason() {
        assert!(check_words(Ok("Spam Bot".to_owned())).contains("Spam Bot"));
        let refusal = check_words(Err(Refusal::NotJoined("Spam Bot".to_owned())));
        assert!(refusal.contains("not in Spam Bot"), "{refusal}");
    }
}
