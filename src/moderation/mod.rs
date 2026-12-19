//! Kick, ban, unban and delete over `matrix::moderation`: wording, confirm dialog, result.

pub(crate) mod bot;
pub(crate) mod dialog;
mod outcome;
mod power;
mod power_queue;
mod power_text;
mod rejoin;
pub(crate) mod report;

pub(crate) use outcome::{report_failure, report_refusal, write_then};
pub(crate) use power::{ask_level, ask_rule_level, change_power};
pub(crate) use rejoin::Rejoin;

use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

pub(crate) use crate::matrix::moderation::Action;
use crate::matrix::moderation::{apply, apply_many, Report, Request};

#[derive(Debug, Clone)]
pub(crate) struct Target {
    pub user_id: OwnedUserId,
    pub name: String,
}

impl Action {
    pub(crate) fn heading(self) -> String {
        match self {
            Self::Kick => gettextrs::gettext("Remove from Room"),
            Self::Ban => gettextrs::gettext("Ban"),
            Self::Unban => gettextrs::gettext("Unban"),
            Self::Delete => gettextrs::gettext("Delete Messages"),
        }
    }

    pub(crate) fn body(self, name: &str, rejoin: Rejoin) -> String {
        match self {
            Self::Kick | Self::Unban => rejoin.words("{name}"),
            Self::Ban => gettextrs::gettext("{name} can't join the room again."),
            Self::Delete => gettextrs::gettext(
                "Up to {count} recent messages from {name} on this device will be deleted.",
            )
            .replace(
                "{count}",
                &crate::matrix::moderation::REDACT_CAP.to_string(),
            ),
        }
        .replace("{name}", name)
    }

    pub(crate) fn verb(self) -> String {
        match self {
            Self::Kick => gettextrs::gettext("Remove"),
            Self::Ban => gettextrs::gettext("Ban"),
            Self::Unban => gettextrs::gettext("Unban"),
            Self::Delete => gettextrs::gettext("Delete"),
        }
    }

    /// Unban restores access and gets a normal confirm button.
    pub(crate) fn appearance(self) -> adw::ResponseAppearance {
        match self {
            Self::Unban => adw::ResponseAppearance::Suggested,
            Self::Kick | Self::Ban | Self::Delete => adw::ResponseAppearance::Destructive,
        }
    }
}

/// `can_redact` gates only the redaction control; `after` runs on the GTK thread after the change.
pub(crate) fn moderate(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    action: Action,
    target: Target,
    reason: &str,
    can_redact: bool,
    after: impl Fn() + 'static,
) {
    let parent = parent.as_ref().clone();
    let after: Rc<dyn Fn()> = Rc::new(after);
    let name = target.name.clone();
    let rejoin = Rejoin::of(room.join_rule().as_ref());
    dialog::confirm(
        &parent.clone(),
        action,
        &name,
        rejoin,
        reason,
        can_redact,
        move |choice| {
            let request = Request {
                action,
                user_id: target.user_id.clone(),
                reason: choice.reason.clone(),
                redact: choice.redact,
            };
            run(&parent, room.clone(), request, target.name.clone(), &after);
        },
    );
}

fn run(parent: &gtk::Widget, room: Room, request: Request, name: String, after: &Rc<dyn Fn()>) {
    let action = request.action;
    let after = after.clone();
    glib::spawn_future_local(weak!(parent, async move {
        let result =
            crate::support::runtime::spawn_tokio_try(async move { apply(&room, &request).await })
                .await;
        match result {
            Ok(report) => {
                outcome::toast_outcome(&parent, &outcome::success(action, &name, report));
                after();
            }
            Err(error) => outcome::report_failure(
                &parent,
                &outcome::failure(action, &name),
                &error.to_string(),
            ),
        }
    }));
}

// Gets the people a group action worked for.
type Done = Rc<dyn Fn(&[OwnedUserId])>;

/// Kicks or bans `people`, one request each. `begin` returns the flag that stops the rest, or
/// `None` to send nothing. `after` gets the people it worked for.
pub(crate) fn moderate_group(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    action: Action,
    people: Vec<Target>,
    can_redact: bool,
    begin: impl Fn() -> Option<Arc<AtomicBool>> + 'static,
    after: impl Fn(&[OwnedUserId]) + 'static,
) {
    let widget = parent.as_ref().clone();
    let after: Done = Rc::new(after);
    let rejoin = Rejoin::of(room.join_rule().as_ref());
    let listed = people.clone();
    dialog::confirm_group(parent, action, &listed, rejoin, can_redact, move |choice| {
        if let Some(stop) = begin() {
            run_group(
                &widget,
                room.clone(),
                action,
                &people,
                &choice,
                stop,
                &after,
            );
        }
    });
}

fn run_group(
    parent: &gtk::Widget,
    room: Room,
    action: Action,
    people: &[Target],
    choice: &dialog::Choice,
    stop: Arc<AtomicBool>,
    after: &Done,
) {
    let requests: Vec<Request> = people
        .iter()
        .map(|person| Request {
            action,
            user_id: person.user_id.clone(),
            reason: choice.reason.clone(),
            redact: choice.redact,
        })
        .collect();
    let (people, after) = (people.to_vec(), after.clone());
    glib::spawn_future_local(weak!(parent, async move {
        let results = crate::support::runtime::spawn_tokio(async move {
            apply_many(&room, &requests, crate::matrix::bulk::PACING, &stop).await
        })
        .await;
        let Ok(results) = results else {
            after(&[]);
            return;
        };
        let asked = results.len();
        let (done, reports, failed) = sort_results(people, results);
        if !done.is_empty() {
            outcome::toast_outcome(&parent, &outcome::group_success(action, &reports));
        }
        if !failed.is_empty() {
            outcome::report_refusal(
                &parent,
                &outcome::group_failure(action, failed.len(), asked),
                &failed.join("\n"),
            );
        }
        after(&done);
    }));
}

// The people it worked for, their reports, and a line for each refusal. `results` is shorter than
// `people` after a stop, and the people with no result are in none of these.
fn sort_results(
    people: Vec<Target>,
    results: Vec<Result<Report, impl std::fmt::Display>>,
) -> (Vec<OwnedUserId>, Vec<Report>, Vec<String>) {
    let (mut done, mut reports, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for (person, result) in people.into_iter().zip(results) {
        match result {
            Ok(report) => {
                done.push(person.user_id);
                reports.push(report);
            }
            Err(error) => {
                tracing::warn!(%error, "homeserver refused change");
                let why = crate::domain::error_text::reason(&error.to_string());
                failed.push(format!("{} ({}): {why}", person.name, person.user_id));
            }
        }
    }
    (done, reports, failed)
}

/// Mutes `people` in one write, after a question that names them and anyone who loses a role.
pub(crate) fn mute_group(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    people: &[Target],
    demoted: &[String],
    after: impl Fn(bool) + 'static,
) {
    let heading = gettextrs::gettext("Mute {people}?")
        .replace("{people}", &outcome::people_count(people.len()));
    let mut body = gettextrs::gettext("They can read the room but can't send messages.");
    if !demoted.is_empty() {
        body.push_str("\n\n");
        body.push_str(
            &gettextrs::gettext("These people lose their role: {names}.")
                .replace("{names}", &demoted.join(", ")),
        );
    }
    let user_ids = ids_of(people);
    let (owner, after) = (parent.as_ref().clone(), Rc::new(after));
    let dialog = crate::support::widgets::confirm_dialog(
        &heading,
        &body,
        &gettextrs::gettext("Mute in Room"),
        adw::ResponseAppearance::Destructive,
        move || {
            let after = after.clone();
            let to = crate::matrix::power::UserLevel::Mute;
            change_group(&owner, room.clone(), user_ids.clone(), to, move |done| {
                after(done);
            });
        },
    );
    dialog.set_extra_child(Some(&dialog::people_list(people)));
    dialog::present_over(dialog.upcast_ref(), parent);
}

pub(crate) fn unmute_group(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    people: &[Target],
    after: impl Fn(bool) + 'static,
) {
    let to = crate::matrix::power::UserLevel::Unmute;
    change_group(parent, room, ids_of(people), to, after);
}

fn ids_of(people: &[Target]) -> Vec<OwnedUserId> {
    people.iter().map(|person| person.user_id.clone()).collect()
}

// The levels are read after the user asked, so a refusal names nobody.
fn change_group(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    user_ids: Vec<OwnedUserId>,
    to: crate::matrix::power::UserLevel,
    after: impl Fn(bool) + 'static,
) {
    let change = crate::matrix::power::Change::People { user_ids, to };
    let name = gettextrs::gettext("One of these people");
    change_power(parent, room, &name, change, move |done| {
        after(done.is_some());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_kicked_people_count_as_done() {
        let person = |name: &str| Target {
            user_id: OwnedUserId::try_from(format!("@{name}:example.org")).expect("a user id"),
            name: name.to_owned(),
        };
        let people = vec![person("alice"), person("bob"), person("carol")];
        let results = vec![Err("no power"), Ok(Report::default())];
        let (done, reports, failed) = sort_results(people, results);
        assert_eq!(done, ["@bob:example.org"]);
        assert_eq!(reports.len(), 1);
        assert_eq!(failed.len(), 1, "carol was not reached: {failed:?}");
        assert!(failed[0].starts_with("alice (@alice:example.org): "));
    }

    #[test]
    fn only_unban_is_not_destructive() {
        assert_eq!(
            Action::Unban.appearance(),
            adw::ResponseAppearance::Suggested
        );
        for action in [Action::Kick, Action::Ban, Action::Delete] {
            assert_eq!(action.appearance(), adw::ResponseAppearance::Destructive);
        }
    }

    #[test]
    fn each_action_has_own_wording() {
        assert_eq!(Action::Kick.verb(), "Remove");
        assert_eq!(Action::Ban.verb(), "Ban");
        assert_eq!(Action::Unban.verb(), "Unban");
        assert!(Action::Ban.heading().contains("Ban"));
        assert_eq!(Action::Unban.heading(), "Unban");
        let open = Rejoin::Open;
        assert_eq!(
            Action::Kick.body("Alice", open),
            "Alice can join the room again."
        );
        assert_eq!(
            Action::Ban.body("Alice", open),
            "Alice can't join the room again."
        );
        assert_eq!(
            Action::Unban.body("Alice", Rejoin::Invite),
            "Alice needs an invite to join the room again."
        );
        assert_eq!(
            Action::Delete.body("Alice", open),
            "Up to 50 recent messages from Alice on this device will be deleted."
        );
    }
}
