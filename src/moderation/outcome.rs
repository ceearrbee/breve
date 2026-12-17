//! Reports the result of a moderation action. Every surface goes through here.

use adw::prelude::*;

use super::Action;
use crate::matrix::moderation::{FlagOutcome, Report};

pub(crate) fn success(action: Action, name: &str, report: Report) -> String {
    let head = match action {
        Action::Kick => gettextrs::gettext("Removed {name} from the room."),
        Action::Ban => gettextrs::gettext("Banned {name}."),
        Action::Unban => gettextrs::gettext("Unbanned {name}."),
        Action::Delete if report.redacted == 0 && report.failed == 0 => {
            gettextrs::gettext("This device has no recent messages from {name}.")
        }
        Action::Delete => gettextrs::gettext("Deleted messages from {name}."),
    }
    .replace("{name}", name);
    let mut parts = vec![head];
    match report.flag {
        FlagOutcome::Applied => parts.push(
            gettextrs::gettext("The homeserver deleted every message from {name}.")
                .replace("{name}", name),
        ),
        FlagOutcome::Carried => parts.push(
            gettextrs::gettext(
                "The homeserver accepted the request to delete every message from {name}.",
            )
            .replace("{name}", name),
        ),
        FlagOutcome::NotAsked | FlagOutcome::Unsupported => {}
    }
    match (report.redacted, report.failed) {
        (0, 0) => {}
        (redacted, 0) => parts.push(redacted_count(redacted)),
        (redacted, failed) => {
            parts.push(redacted_count(redacted));
            parts.push(
                gettextrs::gettext("The homeserver rejected {count} of them.")
                    .replace("{count}", &failed.to_string()),
            );
        }
    }
    parts.join(" ")
}

// Counts only the messages this device has, matching the archive.
fn redacted_count(redacted: usize) -> String {
    gettextrs::ngettext(
        "Deleted {count} message on this device.",
        "Deleted {count} messages on this device.",
        number(redacted),
    )
    .replace("{count}", &redacted.to_string())
}

pub(crate) fn failure(action: Action, name: &str) -> String {
    match action {
        Action::Kick => gettextrs::gettext("Breve can't remove {name} from the room."),
        Action::Ban => gettextrs::gettext("Breve can't ban {name}."),
        Action::Unban => gettextrs::gettext("Breve can't unban {name}."),
        Action::Delete => gettextrs::gettext("Breve can't delete the messages from {name}."),
    }
    .replace("{name}", name)
}

pub(crate) fn people_count(count: usize) -> String {
    gettextrs::ngettext("{count} person", "{count} people", number(count))
        .replace("{count}", &count.to_string())
}

fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

pub(crate) fn group_success(action: Action, reports: &[Report]) -> String {
    let count = reports.len();
    let head = match action {
        Action::Ban => gettextrs::ngettext(
            "Banned {count} person.",
            "Banned {count} people.",
            number(count),
        ),
        _ => gettextrs::ngettext(
            "Removed {count} person from the room.",
            "Removed {count} people from the room.",
            number(count),
        ),
    };
    let mut parts = vec![head.replace("{count}", &count.to_string())];
    let all = |takes: &[FlagOutcome]| reports.iter().all(|report| takes.contains(&report.flag));
    if all(&[FlagOutcome::Applied]) {
        parts.push(gettextrs::gettext("The homeserver deleted their messages."));
    } else if all(&[FlagOutcome::Applied, FlagOutcome::Carried]) {
        parts.push(gettextrs::gettext(
            "The homeserver accepted the request to delete their messages.",
        ));
    }
    let redacted = reports.iter().map(|report| report.redacted).sum();
    let failed: usize = reports.iter().map(|report| report.failed).sum();
    if redacted > 0 || failed > 0 {
        parts.push(redacted_count(redacted));
    }
    if failed > 0 {
        parts.push(
            gettextrs::gettext("The homeserver rejected {count} of them.")
                .replace("{count}", &failed.to_string()),
        );
    }
    parts.join(" ")
}

pub(crate) fn group_failure(action: Action, failed: usize, asked: usize) -> String {
    match action {
        Action::Ban => gettextrs::ngettext(
            "Breve can't ban this person.",
            "Breve can't ban {failed} of {count} people.",
            number(asked),
        ),
        _ => gettextrs::ngettext(
            "Breve can't remove this person.",
            "Breve can't remove {failed} of {count} people.",
            number(asked),
        ),
    }
    .replace("{failed}", &failed.to_string())
    .replace("{count}", &asked.to_string())
}

/// Surfaces with no toasts already show the change and report nothing.
pub(crate) fn toast_outcome(parent: &impl IsA<gtk::Widget>, message: &str) {
    crate::support::widgets::toast_near(parent, message);
}

/// Alert dialog for a refusal to a user action. `error` goes in the details, without its URLs,
/// which name the homeserver and the room.
pub(crate) fn report_failure(parent: &impl IsA<gtk::Widget>, message: &str, error: &str) {
    let error = &crate::domain::error_text::redact_urls(error);
    tracing::warn!(%error, "homeserver refused change");
    let dialog = adw::AlertDialog::new(
        Some(message),
        Some(&crate::domain::error_text::reason(error)),
    );
    let details = gtk::Label::builder()
        .label(error)
        .wrap(true)
        .selectable(true)
        .xalign(0.0)
        .css_classes(["caption", "dimmed"])
        .build();
    let expander = gtk::Expander::builder()
        .label(gettextrs::gettext("Details"))
        .child(&details)
        .build();
    dialog.set_extra_child(Some(&expander));
    dialog.add_response("close", &gettextrs::gettext("Close"));
    dialog.set_default_response(Some("close"));
    dialog.set_close_response("close");
    crate::support::dialog::close_on_ctrl_w(&dialog);
    super::dialog::present_over(dialog.upcast_ref(), parent);
}

/// Used when Breve refuses before any request and has no error text to show.
pub(crate) fn report_refusal(parent: &impl IsA<gtk::Widget>, heading: &str, words: &str) {
    let dialog = crate::support::widgets::alert(
        Some(heading),
        Some(words),
        &[("close", &gettextrs::gettext("Close"))],
    );
    dialog.set_default_response(Some("close"));
    super::dialog::present_over(dialog.upcast_ref(), parent);
}

/// Runs `write` on the tokio runtime. A refusal shows [`report_failure`] with `message`.
/// `then` runs after either result while `owner` lives. Without `owner`, a refusal is a toast.
pub(crate) fn write_then<W, T, E, Fut>(
    owner: &W,
    message: String,
    write: Fut,
    then: impl FnOnce(&W) + 'static,
) where
    W: IsA<gtk::Widget> + glib::object::ObjectType,
    T: Send + 'static,
    E: std::fmt::Display + Send + 'static,
    Fut: std::future::Future<Output = Result<T, E>> + Send + 'static,
{
    let gone_message = message.clone();
    crate::support::widgets::after_request(
        owner,
        crate::support::runtime::spawn_tokio(write),
        move |owner, result| {
            if let Some(error) = refusal(result) {
                report_failure(owner, &message, &error);
            }
            then(owner);
        },
        move |result| {
            if let Some(error) = refusal(result) {
                crate::support::toast::toast_in_active_window(&gone_words(&gone_message, &error));
            }
        },
    );
}

// Toast text for a refusal after its window closed. The error itself is only logged.
fn gone_words(message: &str, error: &str) -> String {
    let error = &crate::domain::error_text::redact_urls(error);
    tracing::warn!(%error, "homeserver refused change");
    format!("{message} {}", crate::domain::error_text::reason(error))
}

fn refusal<T, E: std::fmt::Display>(
    result: Result<Result<T, E>, crate::support::runtime::Panicked>,
) -> Option<String> {
    match result {
        Ok(Ok(_)) => None,
        Ok(Err(error)) => Some(error.to_string()),
        Err(panicked) => Some(panicked.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::pump;

    #[test]
    fn late_refusal_explains() {
        let words = gone_words(
            "Breve can't ban Ana.",
            "[403 / M_FORBIDDEN] You don't have permission to ban !room:example.org",
        );
        assert!(words.starts_with("Breve can't ban Ana. "));
        assert!(!words.contains("M_FORBIDDEN"));
        assert!(!words.contains("!room:example.org"));
    }

    fn report(redacted: usize, failed: usize) -> Report {
        Report {
            redacted,
            failed,
            flag: FlagOutcome::NotAsked,
        }
    }

    #[test]
    fn outcome_words_state_homeserver_deletion() {
        let applied = Report {
            flag: FlagOutcome::Applied,
            ..report(0, 0)
        };
        assert_eq!(
            success(Action::Ban, "Ana", applied),
            "Banned Ana. The homeserver deleted every message from Ana."
        );
        let carried = Report {
            flag: FlagOutcome::Carried,
            ..report(2, 0)
        };
        assert_eq!(
            success(Action::Ban, "Ana", carried),
            "Banned Ana. The homeserver accepted the request to delete every message from Ana. \
             Deleted 2 messages on this device."
        );
        let unsupported = Report {
            flag: FlagOutcome::Unsupported,
            ..report(1, 0)
        };
        assert_eq!(
            success(Action::Kick, "Ana", unsupported),
            "Removed Ana from the room. Deleted 1 message on this device."
        );
    }

    #[test]
    fn each_action_names_its_user() {
        assert_eq!(
            success(Action::Kick, "Ana", report(0, 0)),
            "Removed Ana from the room."
        );
        assert_eq!(success(Action::Ban, "Ana", report(0, 0)), "Banned Ana.");
        assert_eq!(success(Action::Unban, "Ana", report(0, 0)), "Unbanned Ana.");
    }

    #[test]
    fn group_outcome_adds_up_deletions() {
        assert_eq!(
            group_success(Action::Ban, &[report(0, 0)]),
            "Banned 1 person."
        );
        assert_eq!(
            group_success(Action::Kick, &[report(2, 0), report(1, 1), report(0, 0)]),
            "Removed 3 people from the room. Deleted 3 messages on this device. \
             The homeserver rejected 1 of them."
        );
        let flagged = |flag| Report {
            flag,
            ..report(0, 0)
        };
        let (gone, asked) = (flagged(FlagOutcome::Applied), flagged(FlagOutcome::Carried));
        assert_eq!(
            group_success(Action::Ban, &[gone, gone]),
            "Banned 2 people. The homeserver deleted their messages."
        );
        assert_eq!(
            group_success(Action::Ban, &[gone, asked]),
            "Banned 2 people. The homeserver accepted the request to delete their messages."
        );
        assert_eq!(
            group_success(Action::Ban, &[gone, flagged(FlagOutcome::Unsupported)]),
            "Banned 2 people.",
            "the homeserver didn't do it for everyone"
        );
        assert_eq!(
            group_failure(Action::Ban, 1, 3),
            "Breve can't ban 1 of 3 people."
        );
        assert_eq!(
            group_failure(Action::Ban, 1, 1),
            "Breve can't ban this person."
        );
    }

    #[test]
    fn deletion_states_device_holdings() {
        assert_eq!(
            success(Action::Delete, "Ana", report(3, 0)),
            "Deleted messages from Ana. Deleted 3 messages on this device."
        );
        assert_eq!(
            success(Action::Delete, "Ana", report(0, 0)),
            "This device has no recent messages from Ana."
        );
        assert_eq!(
            failure(Action::Delete, "Ana"),
            "Breve can't delete the messages from Ana."
        );
    }

    #[test]
    fn outcome_words_state_redacted_count() {
        assert_eq!(
            success(Action::Ban, "Ana", report(3, 0)),
            "Banned Ana. Deleted 3 messages on this device."
        );
        assert_eq!(
            success(Action::Ban, "Ana", report(1, 0)),
            "Banned Ana. Deleted 1 message on this device."
        );
    }

    #[test]
    fn words_state_refused_redactions() {
        assert_eq!(
            success(Action::Kick, "Ana", report(2, 1)),
            "Removed Ana from the room. Deleted 2 messages on this device. \
             The homeserver rejected 1 of them."
        );
    }

    #[test]
    fn failure_names_action_and_person() {
        assert_eq!(failure(Action::Ban, "Ana"), "Breve can't ban Ana.");
        assert_eq!(
            failure(Action::Kick, "Ana"),
            "Breve can't remove Ana from the room."
        );
    }

    #[test]
    fn message_goes_to_window_toast() {
        skip_without_gtk!();
        let toasts = adw::ToastOverlay::new();
        let label = gtk::Label::new(None);
        toasts.set_child(Some(&label));
        assert_eq!(
            crate::support::widgets::toast_overlay_near(&label).as_ref(),
            Some(&toasts),
            "finds surface toasts"
        );
        toast_outcome(&label, "Breve banned Ana.");
        pump();
        let alone = gtk::Label::new(None);
        assert!(crate::support::widgets::toast_overlay_near(&alone).is_none());
        toast_outcome(&alone, "Breve banned Ana.");
    }

    #[test]
    fn refusal_shows_error_dialog() {
        skip_without_gtk!();
        let window = adw::Window::builder()
            .content(&gtk::Box::new(gtk::Orientation::Vertical, 0))
            .build();
        window.present();
        pump();
        let error = "[403 / M_FORBIDDEN] for url (https://hs.example.org/_matrix/client/v3/rooms/!r:example.org/ban)";
        report_failure(&window, "Breve can't ban Ana.", error);
        pump();
        let dialog = window.visible_dialog().and_downcast::<adw::AlertDialog>();
        let details = dialog
            .and_then(|dialog| dialog.extra_child())
            .and_downcast::<gtk::Expander>()
            .and_then(|expander| expander.child())
            .and_downcast::<gtk::Label>()
            .expect("the details");
        assert_eq!(details.label(), "[403 / M_FORBIDDEN] for url an address");
    }

    fn shown_window() -> adw::Window {
        let window = adw::Window::builder()
            .content(&gtk::Box::new(gtk::Orientation::Vertical, 0))
            .build();
        window.present();
        pump();
        window
    }

    #[test]
    fn refused_write_dialog_then_reload() {
        skip_without_gtk!();
        let window = shown_window();
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = ran.clone();
        write_then(
            &window,
            "Breve can't change this space.".to_owned(),
            async { Err::<(), _>("M_FORBIDDEN".to_owned()) },
            move |_| seen.set(true),
        );
        assert!(crate::test_support::pump_until(|| ran.get()));
        assert!(window.visible_dialog().is_some());
    }

    #[test]
    fn written_change_reloads_no_dialog() {
        skip_without_gtk!();
        let window = shown_window();
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = ran.clone();
        write_then(
            &window,
            "Breve can't change this space.".to_owned(),
            async { Ok::<(), String>(()) },
            move |_| seen.set(true),
        );
        assert!(crate::test_support::pump_until(|| ran.get()));
        pump();
        assert!(window.visible_dialog().is_none());
    }
}
