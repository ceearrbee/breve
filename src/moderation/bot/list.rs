//! Add to Ban List and Remove from Ban List: a rule in the list room that the bot watches.
//! The bot bans the user in each room it protects, and Breve changes no membership itself.

use adw::prelude::*;
use matrix_sdk::Room;

use super::config::{self, BotConfig};
use super::route::{self, Refusal, Route};
use crate::matrix::policy::{self, FoundRule, PolicyError};
use crate::moderation::{outcome, Target};

thread_local! {
    // (list room, user ID) pairs with a rule write in flight.
    static WRITING: std::cell::RefCell<std::collections::HashSet<(String, String)>> =
        std::cell::RefCell::default();
}

// A rule write for one user in one list. A second write for the user waits until this drops.
struct Writing((String, String));

impl Writing {
    fn start(list: &Room, user_id: &str) -> Option<Self> {
        let key = || (list.room_id().to_string(), user_id.to_owned());
        WRITING
            .with_borrow_mut(|writing| writing.insert(key()))
            .then(|| Self(key()))
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        WRITING.with_borrow_mut(|writing| writing.remove(&self.0));
    }
}

pub(crate) fn has_list(room_id: &str) -> bool {
    config::load(room_id).is_some_and(|config| config.enabled && config.has_list())
}

/// The warning on an invite reads these lists.
pub(crate) fn list_rooms(client: &matrix_sdk::Client) -> Vec<String> {
    let mut lists: Vec<String> = config::all()
        .into_iter()
        .filter(|(_, config)| config.enabled && config.has_list())
        .filter(|(room, _)| {
            crate::matrix::room_by_id(client, room)
                .is_some_and(|room| room.state() == matrix_sdk::RoomState::Joined)
        })
        .map(|(_, config)| config.list_room)
        .collect();
    lists.sort();
    lists.dedup();
    lists
}

fn ready(room: &Room, target: &Target) -> Result<BotConfig, Refusal> {
    route::refuse_self(&target.user_id, room.own_user_id())?;
    let config = config::load(room.room_id().as_str()).ok_or(Refusal::NotSetUp)?;
    if !config.enabled {
        return Err(Refusal::Off);
    }
    if !config.has_list() {
        return Err(Refusal::NoList);
    }
    Ok(config)
}

fn refuse(parent: &gtk::Widget, refusal: &Refusal) {
    outcome::report_refusal(
        parent,
        &gettextrs::gettext("Breve can't use the ban list"),
        &refusal.words(),
    );
}

// Each refusal shows in a notice first.
fn with_list(
    parent: &impl IsA<gtk::Widget>,
    room: &Room,
    target: &Target,
    then: impl FnOnce(&gtk::Widget, Route, BotConfig) + 'static,
) {
    let parent = parent.as_ref().clone();
    let config = match ready(room, target) {
        Ok(config) => config,
        Err(refusal) => return refuse(&parent, &refusal),
    };
    let client = room.client();
    glib::spawn_future_local(weak!(parent, async move {
        let Ok(checked) = ({
            let config = config.clone();
            crate::support::runtime::spawn_tokio(async move {
                route::resolve_list(&client, &config).await
            })
            .await
        }) else {
            return;
        };
        match checked {
            Ok(route) => then(&parent, route, config),
            Err(refusal) => refuse(&parent, &refusal),
        }
    }));
}

pub(crate) fn add(parent: &impl IsA<gtk::Widget>, room: &Room, target: Target) {
    let held = target.clone();
    with_list(parent, room, &held, move |parent, route, config| {
        let reason = gtk::Entry::builder()
            .text(&config.reason)
            .placeholder_text(gettextrs::gettext("Reason (optional)"))
            .input_hints(crate::support::widgets::PROSE)
            .build();
        reason.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Reason",
        ))]);
        let body = gettextrs::gettext(
            "Adds a rule in {room} to ban {name}. Bots watching this list will ban {name} in rooms they protect.",
        )
        .replace("{room}", &route.name)
        .replace("{name}", &target.name);
        let (parent_weak, field) = (parent.downgrade(), reason.clone());
        let dialog = crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Add {name} to Ban List?").replace("{name}", &target.name),
            &body,
            &gettextrs::gettext("Add to Ban List"),
            adw::ResponseAppearance::Destructive,
            move || {
                if let Some(parent) = parent_weak.upgrade() {
                    write_rule(
                        &parent,
                        route.clone(),
                        target.clone(),
                        field.text().trim().to_owned(),
                    );
                }
            },
        );
        dialog.set_extra_child(Some(&reason));
        crate::moderation::dialog::present_over(dialog.upcast_ref(), parent);
    });
}

// The dialog has closed while a write for the same user is in flight. Tell the user with a toast.
fn toast_busy(parent: &gtk::Widget) {
    crate::support::widgets::toast_near(parent, &gettextrs::gettext("Saving changes"));
}

fn write_rule(parent: &gtk::Widget, route: Route, target: Target, reason: String) {
    let Some(writing) = Writing::start(&route.room, target.user_id.as_str()) else {
        toast_busy(parent);
        return;
    };
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let _writing = writing;
        let (list, user) = (route.room.clone(), target.user_id.clone());
        let written = crate::support::runtime::spawn_tokio_try(async move {
            policy::add_user_ban_rule(&list, &user, &reason).await
        })
        .await;
        let heading = gettextrs::gettext("Couldn't add {name} to the ban list.")
            .replace("{name}", &target.name);
        match written {
            Ok(()) => outcome::toast_outcome(
                &parent,
                &gettextrs::gettext("Added {name} to the ban list in {room}.")
                    .replace("{name}", &target.name)
                    .replace("{room}", &route.name),
            ),
            Err(PolicyError::Glob) => outcome::report_refusal(
                &parent,
                &heading,
                &gettextrs::gettext(
                    "The ID contains * or ?, which a rule reads as a pattern. The rule can also ban other people.",
                ),
            ),
            Err(error) => outcome::report_failure(&parent, &heading, &error.to_string()),
        }
    });
}

pub(crate) fn remove(parent: &impl IsA<gtk::Widget>, room: &Room, target: Target) {
    let held = target.clone();
    with_list(parent, room, &held, move |parent, route, _| {
        let parent = parent.clone();
        glib::spawn_future_local(async move {
            let (list, user) = (route.room.clone(), target.user_id.clone());
            let found = crate::support::runtime::spawn_tokio_try(async move {
                policy::find_user_rules(&list, &user).await
            })
            .await;
            match found {
                Ok(rules) if rules.is_empty() => outcome::report_refusal(
                    &parent,
                    &gettextrs::gettext("The ban list has no rule for {name}")
                        .replace("{name}", &target.name),
                    &gettextrs::gettext(
                        "No rule in {room} matches this exact ID. Remove any matching pattern rule in the list room.",
                    )
                    .replace("{room}", &route.name),
                ),
                Ok(rules) => confirm_removal(&parent, route, target, rules),
                Err(error) => outcome::report_failure(
                    &parent,
                    &gettextrs::gettext("Couldn't read the ban list."),
                    &error.to_string(),
                ),
            }
        });
    });
}

fn confirm_removal(parent: &gtk::Widget, route: Route, target: Target, rules: Vec<FoundRule>) {
    let body = gettextrs::ngettext(
        "Removes {count} rule for {name} from {room}. Other lists can still ban {name}.",
        "Removes {count} rules for {name} from {room}. Other lists can still ban {name}.",
        u32::try_from(rules.len()).unwrap_or(u32::MAX),
    )
    .replace("{count}", &rules.len().to_string())
    .replace("{name}", &target.name)
    .replace("{room}", &route.name);
    let parent_weak = parent.downgrade();
    crate::support::widgets::confirm(
        parent,
        &gettextrs::gettext("Remove {name} from Ban List?").replace("{name}", &target.name),
        &body,
        &gettextrs::gettext("Remove from Ban List"),
        move || {
            if let Some(parent) = parent_weak.upgrade() {
                remove_rules(&parent, route.clone(), target.clone(), rules.clone());
            }
        },
    );
}

fn remove_rules(parent: &gtk::Widget, route: Route, target: Target, rules: Vec<FoundRule>) {
    let Some(writing) = Writing::start(&route.room, target.user_id.as_str()) else {
        toast_busy(parent);
        return;
    };
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let _writing = writing;
        let list = route.room.clone();
        let all = rules.len();
        // Try every rule. One refusal doesn't stop the rest.
        let removed = crate::support::runtime::spawn_tokio(async move {
            let mut first_error = None;
            let mut done = 0;
            for rule in &rules {
                match policy::remove_rule(&list, rule).await {
                    Ok(()) => done += 1,
                    Err(error) => {
                        first_error.get_or_insert(error);
                    }
                }
            }
            match first_error {
                Some(error) => Err((done, error)),
                None => Ok(()),
            }
        })
        .await
        .unwrap_or_else(|panicked| Err((0, PolicyError::from(panicked))));
        match removed {
            Ok(()) => outcome::toast_outcome(
                &parent,
                &gettextrs::gettext("Removed {name} from the ban list in {room}.")
                    .replace("{name}", &target.name)
                    .replace("{room}", &route.name),
            ),
            Err((0, error)) => outcome::report_failure(
                &parent,
                &gettextrs::gettext("Couldn't remove {name} from the ban list.")
                    .replace("{name}", &target.name),
                &error.to_string(),
            ),
            Err((done, error)) => outcome::report_failure(
                &parent,
                &gettextrs::gettext("Removed {done} of {all} rules for {name}.")
                    .replace("{done}", &done.to_string())
                    .replace("{all}", &all.to_string())
                    .replace("{name}", &target.name),
                &error.to_string(),
            ),
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn second_write_same_user_waits() {
        let (_server, list) =
            glib::MainContext::new().block_on(crate::test_support::on_runtime(async {
                let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
                let room = crate::test_support::mock_joined_room(
                    &server,
                    matrix_sdk::ruma::room_id!("!list:localhost"),
                )
                .await;
                (server, room)
            }));
        let first = super::Writing::start(&list, "@spam:example.org").expect("the first write");
        assert!(super::Writing::start(&list, "@spam:example.org").is_none());
        assert!(super::Writing::start(&list, "@other:example.org").is_some());
        drop(first);
        assert!(super::Writing::start(&list, "@spam:example.org").is_some());
    }
}
