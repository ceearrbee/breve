//! Report form for a room, message or user, sent to the homeserver's moderators.
//! A failed send shows its reason in the form and the user can send again.

use std::rc::Rc;

use adw::prelude::*;

pub(crate) enum Target {
    /// A joined room. The kind picks the wording: room, space or conversation.
    Room(matrix_sdk::Room, crate::shell::leave::LeaveKind),
    RoomId {
        client: matrix_sdk::Client,
        room_id: matrix_sdk::ruma::OwnedRoomId,
    },
    User {
        client: matrix_sdk::Client,
        user_id: matrix_sdk::ruma::OwnedUserId,
    },
    /// A message. The timeline sends it and shows the result, and the form closes after `send`.
    Message { send: Box<dyn Fn(Option<String>)> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Room,
    Space,
    Conversation,
    User,
    Message,
}

impl Kind {
    fn of(leave: crate::shell::leave::LeaveKind) -> Self {
        use crate::shell::leave::LeaveKind;
        match leave {
            LeaveKind::Room => Self::Room,
            LeaveKind::Space => Self::Space,
            LeaveKind::Direct => Self::Conversation,
        }
    }
}

impl Target {
    fn kind(&self) -> Kind {
        match self {
            Self::Room(_, leave) => Kind::of(*leave),
            Self::RoomId { .. } => Kind::Room,
            Self::User { .. } => Kind::User,
            Self::Message { .. } => Kind::Message,
        }
    }
}

pub(crate) fn words(kind: Kind) -> (String, String) {
    let title = match kind {
        Kind::Room => gettextrs::gettext("Report Room"),
        Kind::Space => gettextrs::gettext("Report Space"),
        Kind::Conversation => gettextrs::gettext("Report Conversation"),
        Kind::User => gettextrs::gettext("Report Person"),
        Kind::Message => gettextrs::gettext("Report Message"),
    };
    (
        title,
        gettextrs::gettext("Your homeserver's moderators receive the report and the reason."),
    )
}

pub(crate) fn reason_of(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub(crate) fn report(parent: &impl IsA<gtk::Widget>, target: Target, context: &str) {
    let (form, _) = build(target, context, parent.as_ref());
    super::dialog::present_over(&form.dialog, parent);
}

// `anchor` opened the form. A toast goes near it if the form closed before the answer arrived.
fn build(
    target: Target,
    context: &str,
    anchor: &gtk::Widget,
) -> (crate::support::dialog::Form, adw::EntryRow) {
    let (title, body) = words(target.kind());
    let form = crate::support::dialog::Form::new(&title, context, &gettextrs::gettext("_Report"));
    form.action.set_sensitive(true);
    let reason = adw::EntryRow::builder()
        .title(gettextrs::gettext("Reason"))
        .input_hints(crate::support::widgets::PROSE)
        .activates_default(true)
        .build();
    let failure = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .visible(false)
        .css_classes(["error"])
        .build();
    let group = adw::PreferencesGroup::builder().description(body).build();
    group.add(&reason);
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    page.append(&group);
    page.append(&failure);
    form.set_body(&page);

    let target = Rc::new(target);
    let anchor = anchor.downgrade();
    let dialog = form.dialog.downgrade();
    let entry = reason.downgrade();
    form.action.connect_clicked(move |button| {
        let (Some(dialog), Some(entry)) = (dialog.upgrade(), entry.upgrade()) else {
            return;
        };
        let reason = reason_of(&entry.text());
        match &*target {
            Target::Message { send } => {
                send(reason);
                dialog.close();
            }
            Target::Room(room, _) => {
                let room = room.clone();
                let work = crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::report_room(&room, reason.unwrap_or_default())
                        .await
                        .map_err(|error| error.to_string())
                });
                wait(&dialog, &anchor, button, &failure, work);
            }
            Target::RoomId { client, room_id } => {
                let (client, room_id) = (client.clone(), room_id.clone());
                let work = crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::report_room_by_id(&client, room_id, reason.unwrap_or_default())
                        .await
                        .map_err(|error| error.to_string())
                });
                wait(&dialog, &anchor, button, &failure, work);
            }
            Target::User { client, user_id } => {
                let (client, user_id) = (client.clone(), user_id.clone());
                let work = crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::report_user(&client, user_id, reason.unwrap_or_default())
                        .await
                        .map_err(|error| error.to_string())
                });
                wait(&dialog, &anchor, button, &failure, work);
            }
        }
    });
    (form, reason)
}

fn wait(
    dialog: &adw::Dialog,
    anchor: &glib::WeakRef<gtk::Widget>,
    button: &gtk::Button,
    failure: &gtk::Label,
    work: impl std::future::Future<Output = Result<(), String>> + 'static,
) {
    button.set_sensitive(false);
    failure.set_visible(false);
    let (dialog, button, failure) = (dialog.downgrade(), button.downgrade(), failure.downgrade());
    let anchor = anchor.clone();
    glib::spawn_future_local(async move {
        let result = work.await;
        if let Err(error) = &result {
            tracing::warn!(%error, "homeserver rejected report");
        }
        let open = dialog.upgrade().filter(|dialog| dialog.parent().is_some());
        let Some(dialog) = open else {
            if let Some(anchor) = anchor.upgrade() {
                super::outcome::toast_outcome(&anchor, &result_words(&result));
            }
            return;
        };
        match result {
            Ok(()) => {
                let parent = dialog.parent();
                dialog.close();
                if let Some(parent) = parent {
                    super::outcome::toast_outcome(&parent, &result_words(&Ok(())));
                }
            }
            Err(error) => {
                if let Some(failure) = failure.upgrade() {
                    failure.set_text(&failure_words(&error));
                    failure.set_visible(true);
                }
                if let Some(button) = button.upgrade() {
                    button.set_sensitive(true);
                }
            }
        }
    });
}

fn result_words(result: &Result<(), String>) -> String {
    match result {
        Ok(()) => gettextrs::gettext("Report sent"),
        Err(error) => failure_words(error),
    }
}

fn failure_words(error: &str) -> String {
    format!(
        "{} {}",
        gettextrs::gettext("The homeserver didn't accept the report."),
        crate::domain::error_text::reason(error)
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn each_kind_has_own_title() {
        let kinds = [
            Kind::Room,
            Kind::Space,
            Kind::Conversation,
            Kind::User,
            Kind::Message,
        ];
        let titles = kinds.map(|kind| words(kind).0);
        for (at, title) in titles.iter().enumerate() {
            assert!(title.starts_with("Report "));
            assert!(!titles[..at].contains(title), "{title} repeats");
        }
        assert_eq!(words(Kind::Space).0, "Report Space");
        assert_eq!(words(Kind::Conversation).0, "Report Conversation");
    }

    #[test]
    fn blank_reason_is_no_reason() {
        assert_eq!(reason_of(""), None);
        assert_eq!(reason_of("  \n "), None);
        assert_eq!(reason_of("  spam "), Some("spam".to_owned()));
    }

    #[test]
    fn failure_says_what_and_why() {
        let words = failure_words("[403 / M_FORBIDDEN] no");
        assert!(words.starts_with("The homeserver didn't accept the report."));
        assert!(!words.contains("M_FORBIDDEN"), "{words}");
    }

    #[test]
    fn result_words_name_sent_or_refused() {
        assert_eq!(result_words(&Ok(())), "Report sent");
        let refused = result_words(&Err("[403 / M_FORBIDDEN] no".to_owned()));
        assert!(refused.starts_with("The homeserver didn't accept the report."));
    }

    type Sent = Rc<RefCell<Vec<Option<String>>>>;

    fn message_form() -> (crate::support::dialog::Form, adw::EntryRow, Sent) {
        let sent: Sent = Rc::default();
        let seen = sent.clone();
        let report = Box::new(move |reason: Option<String>| seen.borrow_mut().push(reason));
        let anchor = gtk::Box::default();
        let (form, reason) = build(
            Target::Message { send: report },
            "Lounge",
            anchor.upcast_ref(),
        );
        (form, reason, sent)
    }

    #[test]
    fn message_report_sends_trimmed_reason() {
        skip_without_gtk!();
        let (form, reason, sent) = message_form();
        assert!(sent.borrow().is_empty(), "nothing sent yet");
        assert!(form.action.is_sensitive(), "reason optional");
        assert_eq!(form.title.subtitle(), "Lounge");
        reason.set_text("  spam ");
        form.action.emit_clicked();
        assert_eq!(*sent.borrow(), vec![Some("spam".to_owned())]);
    }

    #[test]
    fn message_report_omits_empty_reason() {
        skip_without_gtk!();
        let (form, _reason, sent) = message_form();
        form.action.emit_clicked();
        assert_eq!(*sent.borrow(), vec![None]);
    }
}
