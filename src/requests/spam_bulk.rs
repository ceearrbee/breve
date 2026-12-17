//! Decline All on the Possible Spam row: one question, with the option to block each sender, then
//! the declines one at a time (`crate::matrix::invite_bulk`).

use adw::prelude::*;
use matrix_sdk::{Client, Room};

pub(super) fn question(count: usize) -> (String, String) {
    let n = u32::try_from(count).unwrap_or(u32::MAX);
    (
        gettextrs::ngettext(
            "Decline {n} Possible Spam Invite?",
            "Decline {n} Possible Spam Invites?",
            n,
        )
        .replace("{n}", &count.to_string()),
        gettextrs::gettext(
            "Breve declines each invite. Decline and Block also blocks each person who sent one, so their messages are hidden.",
        ),
    )
}

/// `None` if all succeeded.
pub(super) fn outcome(declined: crate::matrix::Declined) -> Option<String> {
    let mut parts = Vec::new();
    if declined.failed > 0 {
        let n = u32::try_from(declined.failed).unwrap_or(u32::MAX);
        parts.push(
            gettextrs::ngettext(
                "{n} invite couldn't be declined. Try again later.",
                "{n} invites couldn't be declined. Try again later.",
                n,
            )
            .replace("{n}", &declined.failed.to_string()),
        );
    }
    if declined.block_failed {
        parts.push(gettextrs::gettext("Couldn't block the senders."));
    } else if declined.sender_unknown > 0 {
        let n = u32::try_from(declined.sender_unknown).unwrap_or(u32::MAX);
        parts.push(
            gettextrs::ngettext(
                "Couldn't identify the sender of {n} invite to block them.",
                "Couldn't identify the senders of {n} invites to block them.",
                n,
            )
            .replace("{n}", &declined.sender_unknown.to_string()),
        );
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub(super) fn attach(row: &adw::ExpanderRow, client: &Client, suspects: &[Room]) {
    let button = gtk::Button::builder()
        .label(gettextrs::gettext("Decline All…"))
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("destructive-action");
    row.add_suffix(&button);
    let client = client.clone();
    let suspects = suspects.to_vec();
    let row = row.downgrade();
    button.connect_clicked(move |button| {
        let (heading, body) = question(suspects.len());
        let dialog = crate::support::widgets::alert(
            Some(&heading),
            Some(&body),
            &[
                ("cancel", &gettextrs::gettext("Cancel")),
                ("decline", &gettextrs::gettext("Decline All")),
                ("block", &gettextrs::gettext("Decline and Block")),
            ],
        );
        dialog.set_response_appearance("decline", adw::ResponseAppearance::Destructive);
        dialog.set_response_appearance("block", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        let (client, suspects, row) = (client.clone(), suspects.clone(), row.clone());
        dialog.connect_response(
            None,
            weak!(button, move |_, answer| {
                let block = match answer {
                    "decline" => false,
                    "block" => true,
                    _ => return,
                };
                run(&button, &client, suspects.clone(), block, row.clone());
            }),
        );
        dialog.present(Some(button));
    });
}

// Hides the row if every invite was declined.
fn run(
    button: &gtk::Button,
    client: &Client,
    suspects: Vec<Room>,
    block: bool,
    row: glib::WeakRef<adw::ExpanderRow>,
) {
    button.set_sensitive(false);
    let client = client.clone();
    crate::support::widgets::on_tokio(
        button,
        async move { crate::matrix::decline_all_invites(&client, suspects, block).await },
        move |button, declined| {
            button.set_sensitive(true);
            let Ok(declined) = declined else { return };
            match outcome(declined) {
                Some(words) => {
                    crate::support::widgets::refocus(button);
                    crate::support::widgets::toast_near(button, &words);
                }
                None => {
                    if let Some(row) = row.upgrade() {
                        row.set_visible(false);
                    }
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{outcome, question};
    use crate::matrix::Declined;

    #[test]
    fn question_counts_invites() {
        assert_eq!(question(1).0, "Decline 1 Possible Spam Invite?");
        assert_eq!(question(3).0, "Decline 3 Possible Spam Invites?");
        assert!(question(3).1.contains("blocks each person"));
    }

    #[test]
    fn only_failure_is_reported() {
        let all = Declined {
            failed: 0,
            block_failed: false,
            sender_unknown: 0,
        };
        assert_eq!(outcome(all), None);
        let some = outcome(Declined {
            failed: 2,
            block_failed: true,
            sender_unknown: 0,
        })
        .expect("a statement");
        assert!(some.contains("2 invites couldn't be declined") && some.contains("block"));
        let unknown = outcome(Declined {
            sender_unknown: 1,
            ..all
        })
        .expect("an unknown sender is stated");
        assert!(unknown.contains("sender of 1 invite"));
    }
}
