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

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

pub(crate) use crate::matrix::moderation::Action;
use crate::matrix::moderation::{apply, Request};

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

#[cfg(test)]
mod tests {
    use super::*;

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
