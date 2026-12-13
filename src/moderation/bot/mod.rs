//! Send Bot Ban, Unban and Kick: a command for a moderation bot such as Draupnir or Mjolnir.
//! Breve never changes a room's membership itself.

pub(crate) mod config;
mod dialog;
pub(crate) mod list;
pub(crate) mod route;
pub(crate) mod template;

use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::Room;

use super::Target;
use config::BotConfig;
use route::{Refusal, Route};
pub(crate) use template::BotAction;

/// Each refusal comes before the confirm dialog, in a notice that stays until the user closes it.
pub(crate) fn begin(
    parent: &impl IsA<gtk::Widget>,
    room: &Room,
    target: Target,
    action: BotAction,
) {
    let parent = parent.as_ref().clone();
    let room_id = room.room_id().to_string();
    let config = match ready(&room_id, &target, room.own_user_id(), action) {
        Ok(config) => config,
        Err(refusal) => return dialog::refuse(&parent, &refusal.words()),
    };
    let client = room.client();
    glib::spawn_future_local(weak!(parent, async move {
        let Ok(checked) = ({
            let config = config.clone();
            crate::support::runtime::spawn_tokio(
                async move { route::resolve(&client, &config).await },
            )
            .await
        }) else {
            return;
        };
        match checked {
            Ok(route) => ask(&parent, &room_id, &config, route, &target, action),
            Err(refusal) => dialog::refuse(&parent, &refusal.words()),
        }
    }));
}

fn ready(
    room_id: &str,
    target: &Target,
    own: &matrix_sdk::ruma::UserId,
    action: BotAction,
) -> Result<BotConfig, Refusal> {
    route::refuse_self(&target.user_id, own)?;
    let config = usable(config::load(room_id))?;
    config.template(action).map_err(Refusal::Template)?;
    Ok(config)
}

pub(crate) fn account(room_id: &str) -> Option<matrix_sdk::ruma::OwnedUserId> {
    config::load(room_id)
        .filter(|config| config.enabled)
        .and_then(|config| config.account())
}

pub(crate) fn offers(room_id: &str, action: BotAction) -> bool {
    usable(config::load(room_id)).is_ok_and(|config| config.offers(action))
}

// Returns `held` when it can make a command: on, with a bot room and a valid template.
// Off settings give `Refusal::Off` and missing ones give `Refusal::NotSetUp`.
fn usable(held: Option<BotConfig>) -> Result<BotConfig, Refusal> {
    let config = held.ok_or(Refusal::NotSetUp)?;
    if !config.enabled {
        return Err(Refusal::Off);
    }
    if !config.is_set_up() {
        return Err(Refusal::NotSetUp);
    }
    config.template(BotAction::Ban).map_err(Refusal::Template)?;
    Ok(config)
}

pub(super) type CommandText = Rc<dyn Fn(&str) -> Result<String, String>>;

fn ask(
    parent: &gtk::Widget,
    room_id: &str,
    config: &BotConfig,
    route: Route,
    target: &Target,
    action: BotAction,
) {
    let user = target.user_id.to_string();
    let room_id = room_id.to_owned();
    let command: CommandText = {
        let config = config.clone();
        Rc::new(move |reason| {
            config
                .command(action, &user, reason, &room_id)
                .map_err(|error| error.words())
        })
    };
    let destination = dialog::destination_line(&route.name, &route.alias_or_id);
    let (parent_weak, name) = (parent.downgrade(), target.name.clone());
    // The session the dialog opened in. A confirm after a sign-out sends nothing.
    let session = crate::matrix::current_session_generation();
    dialog::confirm(
        parent,
        action,
        &destination,
        &target.name,
        &config.reason,
        command,
        move |text| send(parent_weak.clone(), route.clone(), text, &name, session),
    );
}

// Sends the confirmed command even when `parent` is gone, and the outcome goes to the active
// window.
fn send(parent: glib::WeakRef<gtk::Widget>, route: Route, text: String, name: &str, session: u64) {
    if !crate::matrix::session_is(session) {
        return;
    }
    let name = name.to_owned();
    glib::spawn_future_local(async move {
        let bot_room = route.name.clone();
        let sent = crate::support::runtime::spawn_tokio_try(async move {
            route
                .room
                .send(RoomMessageEventContent::text_plain(text))
                .await
        })
        .await;
        // After a sign-out the outcome would show on the next account.
        if !crate::matrix::session_is(session) {
            return;
        }
        let Some(parent) = parent.upgrade() else {
            let words = match sent {
                Ok(_) => sent_words(&name, &bot_room),
                Err(_) => failed_words(&name, &bot_room),
            };
            crate::support::widgets::toast_in_active_window(&words);
            return;
        };
        match sent {
            Ok(_) => super::outcome::toast_outcome(&parent, &sent_words(&name, &bot_room)),
            Err(error) => super::outcome::report_failure(
                &parent,
                &failed_words(&name, &bot_room),
                &error.to_string(),
            ),
        }
    });
}

fn failed_words(name: &str, room: &str) -> String {
    gettextrs::gettext("Couldn't send the command for {name} to {room}.")
        .replace("{name}", name)
        .replace("{room}", room)
}

// The text names the bot's room, where the answer arrives.
fn sent_words(name: &str, room: &str) -> String {
    gettextrs::gettext("Sent the command for {name} to {room}. Check there for the bot's reply.")
        .replace("{name}", name)
        .replace("{room}", room)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::user_id;

    use super::*;

    fn target(id: &str) -> Target {
        Target {
            user_id: matrix_sdk::ruma::OwnedUserId::try_from(id).expect("a user id"),
            name: "Ana".to_owned(),
        }
    }

    #[test]
    fn sent_ban_names_user_room() {
        let words = sent_words("Ana", "Spam Bot");
        assert!(words.contains("Ana") && words.contains("Spam Bot"));
        assert!(!words.contains('{'));
    }

    #[test]
    fn confirmed_command_sends_without_parent() {
        skip_without_gtk!();
        let (server, room) = crate::test_support::mock_room_on_worker();
        let server = std::sync::Arc::new(server);
        let mount = std::sync::Arc::clone(&server);
        crate::support::runtime::block_on_worker(async move {
            let server = mount;
            server.mock_room_state_encryption().plain().mount().await;
            server
                .mock_room_send()
                .ok(matrix_sdk::ruma::event_id!("$sent"))
                .mount()
                .await;
        });
        let parent: gtk::Widget = gtk::Label::new(None).upcast();
        let weak = parent.downgrade();
        drop(parent);
        let route = Route {
            room,
            name: "Bot".to_owned(),
            alias_or_id: "#bot:example.org".to_owned(),
        };
        crate::matrix::set_session_active(true);
        let session = crate::matrix::current_session_generation();
        send(weak, route, "!ban @a:b".to_owned(), "Ana", session);
        let sent = crate::test_support::pump_until(|| {
            let server = std::sync::Arc::clone(&server);
            crate::support::runtime::block_on_worker(async move {
                server.server().received_requests().await
            })
            .unwrap_or_default()
            .iter()
            .any(|request| {
                request.method.as_str() == "PUT" && request.url.path().contains("/send/")
            })
        });
        assert!(sent);
    }

    #[test]
    fn ended_session_command_not_sent() {
        skip_without_gtk!();
        let (server, room) = crate::test_support::mock_room_on_worker();
        let server = std::sync::Arc::new(server);
        crate::matrix::set_session_active(true);
        let session = crate::matrix::current_session_generation();
        crate::matrix::retire_session_generation();
        let route = Route {
            room,
            name: "Bot".to_owned(),
            alias_or_id: "#bot:example.org".to_owned(),
        };
        send(
            glib::WeakRef::new(),
            route,
            "!ban @a:b".to_owned(),
            "Ana",
            session,
        );
        crate::test_support::pump_for(std::time::Duration::from_millis(200));
        let requests = crate::support::runtime::block_on_worker(async move {
            server.server().received_requests().await
        })
        .unwrap_or_default();
        assert!(!requests
            .iter()
            .any(|request| request.url.path().contains("/send/")));
    }

    #[test]
    fn room_without_bot_not_ready() {
        let refusal = ready(
            "!never-set-up:example.org",
            &target("@a:b"),
            user_id!("@me:b"),
            BotAction::Ban,
        );
        assert_eq!(refusal.err(), Some(Refusal::NotSetUp));
    }

    fn held(enabled: bool, room: &str, preset: &str) -> BotConfig {
        BotConfig {
            enabled,
            bot_room: room.to_owned(),
            preset: preset.to_owned(),
            ..BotConfig::default()
        }
    }

    #[test]
    fn disabled_settings_send_nothing() {
        assert_eq!(usable(None).err(), Some(Refusal::NotSetUp));
        assert_eq!(
            usable(Some(held(false, "!bots:b", "draupnir"))).err(),
            Some(Refusal::Off)
        );
    }

    #[test]
    fn bot_on_needs_room_template() {
        assert_eq!(
            usable(Some(held(true, " ", "draupnir"))).err(),
            Some(Refusal::NotSetUp)
        );
        assert!(matches!(
            usable(Some(held(true, "!bots:b", "custom"))).err(),
            Some(Refusal::Template(_))
        ));
        assert!(usable(Some(held(true, "!bots:b", "draupnir"))).is_ok());
    }

    #[test]
    fn self_target_refused_before_settings() {
        let refusal = ready(
            "!x:example.org",
            &target("@me:b"),
            user_id!("@me:b"),
            BotAction::Kick,
        );
        assert_eq!(refusal.err(), Some(Refusal::Yourself));
    }
}
