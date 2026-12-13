//! Warning for an invite from a possible spammer. A one-line button opens the details and the
//! decline dialog offers Decline and Block first. The user decides. Rules: `domain::invite_risk`.

use adw::prelude::*;
use matrix_sdk::Room;

use crate::domain::invite_risk::Risk;

// CSS class for a line from a ban or a rule.
const STRONG: &str = "warning";
// CSS class for a line from a name check alone.
const SOFT: &str = "dimmed";

/// Ban-list rooms from the Moderation page of each joined room.
pub(crate) fn list_rooms(room: &Room) -> Vec<String> {
    crate::moderation::bot::list::list_rooms(&room.client())
}

/// Moves `invite` to Possible Spam if a stored ban or rule names the inviter. Sends no request.
pub(crate) fn check(invite: &Room) {
    let lookup = crate::models::invite_risk::stored(invite, list_rooms);
    glib::spawn_future_local(async move {
        lookup.await;
    });
}

/// Hidden until [`show`] gives it a risk.
pub(crate) fn line() -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .visible(false)
        .halign(gtk::Align::Start)
        .css_classes(["flat", "invite-risk"])
        .build();
    button.set_always_show_arrow(false);
    button
}

/// Hides `button` if nothing is known.
pub(crate) fn show(button: &gtk::MenuButton, risk: &Risk) {
    let Some(words) = risk.line() else {
        button.set_visible(false);
        return;
    };
    let strong = risk.folds();
    let content = gtk::Box::builder().spacing(6).build();
    let icon = gtk::Image::from_icon_name(if strong {
        "dialog-warning-symbolic"
    } else {
        "dialog-question-symbolic"
    });
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    content.append(&icon);
    content.append(
        &gtk::Label::builder()
            .label(&words)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );
    button.set_child(Some(&content));
    let (on, off) = if strong {
        (STRONG, SOFT)
    } else {
        (SOFT, STRONG)
    };
    button.add_css_class(on);
    button.remove_css_class(off);
    let details = risk.details();
    button.set_popover(Some(&details_popover(&details)));
    button.update_property(&[gtk::accessible::Property::Label(&words)]);
    button.set_tooltip_text(Some(&gettextrs::gettext("Show why")));
    button.set_visible(true);
}

fn details_popover(details: &[String]) -> gtk::Popover {
    let lines = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    for detail in details {
        lines.append(&detail_label(detail, false));
    }
    lines.append(&detail_label(&decide_words(), true));
    gtk::Popover::builder().child(&lines).build()
}

fn detail_label(text: &str, dim: bool) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(48)
        .build();
    if dim {
        label.add_css_class("dimmed");
    }
    label
}

/// Shows `note` instead of a risk, such as when some rooms didn't answer. It isn't a warning.
pub(crate) fn show_note(button: &gtk::MenuButton, note: &str) {
    let content = gtk::Box::builder().spacing(6).build();
    let icon = gtk::Image::from_icon_name("dialog-information-symbolic");
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    content.append(&icon);
    content.append(
        &gtk::Label::builder()
            .label(note)
            .xalign(0.0)
            .wrap(true)
            .build(),
    );
    button.set_child(Some(&content));
    button.remove_css_class(STRONG);
    button.add_css_class(SOFT);
    button.set_popover(None::<&gtk::Popover>);
    button.set_tooltip_text(None);
    button.update_property(&[gtk::accessible::Property::Label(note)]);
    button.set_visible(true);
}

pub(crate) fn decide_words() -> String {
    gettextrs::gettext("Nothing is declined or blocked automatically. You decide.")
}

pub(crate) struct DeclinePrompt {
    pub heading: String,
    pub body: String,
    pub decline: String,
    pub block: String,
}

impl DeclinePrompt {
    pub(crate) fn for_room(room: &str) -> Self {
        let (heading, body, decline) = decline_words(room, false);
        let (_, _, block) = decline_words(room, true);
        Self {
            heading,
            body,
            decline,
            block,
        }
    }
}

const NAME_CHARS: usize = 128;

/// Heading, body and button label. The room name comes from the homeserver and is truncated.
pub(crate) fn decline_words(room: &str, block: bool) -> (String, String, String) {
    let room = crate::support::chars::prefix(room, NAME_CHARS);
    if block {
        (
            gettextrs::gettext("Decline and Block?"),
            gettextrs::gettext(
                "You'll decline the invite to {room} and block the person who invited you. \
                 You won't get more messages or invites from them.",
            )
            .replace("{room}", room),
            gettextrs::gettext("Decline and Block"),
        )
    } else {
        (
            gettextrs::gettext("Decline the Invite?"),
            gettextrs::gettext("You'll decline the invite to {room}.").replace("{room}", room),
            gettextrs::gettext("Decline"),
        )
    }
}

const DIALOG_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Asks before declining `invite`. The dialog opens once the stored data is read (no request) or
/// after [`DIALOG_WAIT`]. If a ban or rule names the inviter, the dialog says so and makes Decline
/// and Block the default. It then asks the homeserver (which opens the invite) and shows what it
/// finds in the body only. No button moves under the pointer.
///
/// `then` gets `Some(true)` for Decline and Block, `Some(false)` for Decline, and `None` for Cancel
/// or when the parent is gone. The caller then restores its buttons.
pub(crate) fn decline_dialog(
    parent: &impl IsA<gtk::Widget>,
    invite: &Room,
    words: DeclinePrompt,
    then: impl Fn(Option<bool>) + 'static,
) {
    let stored = crate::models::invite_risk::stored(invite, list_rooms);
    let asked = crate::models::invite_risk::asked(invite, list_rooms);
    let parent = parent.as_ref().downgrade();
    glib::spawn_future_local(async move {
        let known = glib::future_with_timeout(DIALOG_WAIT, stored)
            .await
            .ok()
            .flatten()
            .map(|stored| stored.risk)
            .unwrap_or_default();
        let Some(parent) = parent.upgrade().filter(|parent| parent.root().is_some()) else {
            then(None);
            return;
        };
        let dialog = crate::support::widgets::alert(
            Some(&words.heading),
            Some(&words.body),
            &[
                ("cancel", &gettextrs::gettext("Cancel")),
                ("decline", &words.decline),
            ],
        );
        dialog.set_response_appearance("decline", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.connect_response(None, move |_, response| match response {
            "decline" => then(Some(false)),
            "block" => then(Some(true)),
            _ => then(None),
        });
        state_risk(&dialog, &words.body, &words.block, &known, true);
        dialog.present(Some(&parent));
        let Some(asked) = asked.await else {
            return;
        };
        // A closed dialog has no parent, so skip the update.
        if dialog.parent().is_some() {
            state_risk(&dialog, &words.body, &words.block, &asked.risk, false);
        }
    });
}

// Shows `risk` in the body of `dialog`. While `before` is true (the dialog isn't shown yet), a ban
// or rule makes Decline and Block the default. Afterwards only the body changes: a new
// button could move the others under the pointer.
fn state_risk(dialog: &adw::AlertDialog, body: &str, block: &str, risk: &Risk, before: bool) {
    dialog.set_body(&dialog_body(body, risk));
    if before && risk.folds() && !dialog.has_response("block") {
        dialog.add_response("block", block);
        dialog.set_response_appearance("block", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("decline", adw::ResponseAppearance::Default);
        dialog.set_default_response(Some("block"));
    }
}

pub(crate) fn dialog_body(body: &str, risk: &Risk) -> String {
    let Some(line) = risk.line() else {
        return body.to_owned();
    };
    let mut text = format!("{body}\n\n{line}.");
    for detail in risk.details() {
        text.push_str("\n• ");
        text.push_str(&detail);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::invite_risk::{Ban, Look};

    fn banned() -> Risk {
        Risk {
            bans: vec![Ban {
                room_id: "!a:example.org".to_owned(),
                room: "Book club".to_owned(),
                reason: Some("spam".to_owned()),
            }],
            ..Risk::default()
        }
    }

    #[test]
    fn body_adds_warning_to_text() {
        assert_eq!(
            dialog_body("Breve declines.", &Risk::default()),
            "Breve declines."
        );
        assert_eq!(
            dialog_body("Breve declines.", &banned()),
            "Breve declines.\n\nBanned in 1 of your rooms.\n• Banned in Book club: spam"
        );
    }

    #[test]
    fn ban_strong_name_check_soft() {
        skip_without_gtk!();
        let button = line();
        show(&button, &Risk::default());
        assert!(!button.is_visible());
        show(&button, &banned());
        assert!(button.is_visible());
        assert!(button.has_css_class(STRONG));
        let soft = Risk {
            looks: vec![Look::Scam],
            ..Risk::default()
        };
        show(&button, &soft);
        assert!(button.has_css_class(SOFT));
        assert!(!button.has_css_class(STRONG));
    }

    #[test]
    fn ban_after_open_changes_body() {
        skip_without_gtk!();
        let dialog = adw::AlertDialog::new(Some("Decline?"), Some("Breve declines."));
        dialog.add_responses(&[("cancel", "Cancel"), ("decline", "Decline")]);
        dialog.set_default_response(Some("cancel"));
        let quiet = Risk::default();
        state_risk(
            &dialog,
            "Breve declines.",
            "Decline and Block",
            &quiet,
            true,
        );
        assert!(!dialog.has_response("block"));
        state_risk(
            &dialog,
            "Breve declines.",
            "Decline and Block",
            &banned(),
            false,
        );
        assert!(!dialog.has_response("block"), "no button moves");
        assert_eq!(
            dialog.default_response().as_deref(),
            Some("cancel"),
            "default kept"
        );
        assert!(dialog.body().contains("Book club"));
    }

    #[test]
    fn ban_known_before_open_default() {
        skip_without_gtk!();
        let dialog = adw::AlertDialog::new(Some("Decline?"), Some("Breve declines."));
        dialog.add_responses(&[("cancel", "Cancel"), ("decline", "Decline")]);
        state_risk(
            &dialog,
            "Breve declines.",
            "Decline and Block",
            &banned(),
            true,
        );
        assert_eq!(dialog.default_response().as_deref(), Some("block"));
    }

    #[test]
    fn decline_dialog_names_room() {
        let (heading, body, verb) = decline_words("Book club", false);
        assert_eq!(heading, "Decline the Invite?");
        assert!(body.contains("Book club"));
        assert_eq!(verb, "Decline");
        let (_, body, verb) = decline_words("Book club", true);
        assert!(body.contains("block the person"));
        assert_eq!(verb, "Decline and Block");
        let long = "x".repeat(10_000);
        assert!(decline_words(&long, true).1.chars().count() < 400);
        assert_eq!(
            DeclinePrompt::for_room("Book club").block,
            "Decline and Block"
        );
    }
}
