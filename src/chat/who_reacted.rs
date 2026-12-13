//! Who Reacted: each reaction to a message with the users who sent it. A moderator can
//! remove another user's reaction, which redacts it.

use adw::prelude::*;
use matrix_sdk::ruma::{OwnedEventId, OwnedUserId};
use matrix_sdk::Room;

use crate::new_conversation::{form_window, set_page};

pub(crate) struct Reactions {
    pub event_id: OwnedEventId,
    pub by_key: Vec<(String, Vec<String>)>,
    pub can_remove_others: bool,
}

/// An image reaction has no text of its own.
pub(super) fn key_heading(key: &str, count: usize) -> String {
    let shown = if super::row::reactions::is_mxc_key(key) {
        gettextrs::gettext("A picture")
    } else {
        shown_text(key)
    };
    format!("{shown} · {count}")
}

const SHOWN_MAX: usize = 64;

// `text` as the dialog shows it: no control or hidden characters, and truncated. Another
// user wrote it.
fn shown_text(text: &str) -> String {
    crate::support::chars::visible(crate::support::chars::prefix(text.trim(), SHOWN_MAX))
}

/// A moderator can remove any reaction, while users take back their own with the chip.
pub(super) fn removable(can_remove_others: bool, sender: &str, own: &str) -> bool {
    can_remove_others && sender != own
}

pub(crate) fn present(parent: &impl IsA<gtk::Widget>, room: &Room, shown: &Reactions) {
    let window = form_window(&gettextrs::gettext("Who Reacted"));
    let page = adw::PreferencesPage::new();
    set_page(&window, &page);
    let own = room.own_user_id().to_string();
    for (key, senders) in &shown.by_key {
        let group = adw::PreferencesGroup::builder()
            .title(glib::markup_escape_text(&key_heading(key, senders.len())))
            .build();
        for sender in senders {
            group.add(&reactor_row(&window, room, shown, key, sender, &own));
        }
        page.add(&group);
    }
    window.present(Some(parent));
}

fn reactor_row(
    window: &adw::Dialog,
    room: &Room,
    shown: &Reactions,
    key: &str,
    sender: &str,
    own: &str,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&shown_text(sender)))
        .build();
    // The name loads from the store, with no request.
    if let Ok(user) = OwnedUserId::try_from(sender) {
        let lookup = room.clone();
        let id = sender.to_owned();
        crate::support::widgets::on_tokio_ok(
            &row,
            async move {
                lookup
                    .get_member_no_sync(&user)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|member| member.display_name().map(str::to_owned))
            },
            move |row, name| {
                if let Some(name) = name {
                    row.set_title(&glib::markup_escape_text(&shown_text(&name)));
                    row.set_subtitle(&glib::markup_escape_text(&id));
                }
            },
        );
    }
    if removable(shown.can_remove_others, sender, own) {
        let remove = gtk::Button::builder()
            .label(gettextrs::gettext("Remove"))
            .valign(gtk::Align::Center)
            .css_classes(["flat", "destructive-action"])
            .build();
        crate::support::widgets::name_control(
            &remove,
            &gettextrs::gettext("Remove the reaction from {person}")
                .replace("{person}", &shown_text(sender)),
        );
        let (room, target, key, sender) = (
            room.clone(),
            shown.event_id.clone(),
            key.to_owned(),
            sender.to_owned(),
        );
        remove.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            row,
            move |button| {
                ask_remove(&window, &row, button, &room, &target, &key, &sender);
            }
        ));
        row.add_suffix(&remove);
    }
    row
}

// A redaction can't be undone.
fn ask_remove(
    window: &adw::Dialog,
    row: &adw::ActionRow,
    button: &gtk::Button,
    room: &Room,
    target: &OwnedEventId,
    key: &str,
    sender: &str,
) {
    let (room, target, key, sender) = (
        room.clone(),
        target.clone(),
        key.to_owned(),
        sender.to_owned(),
    );
    let (row, button) = (row.downgrade(), button.downgrade());
    let dialog = crate::support::widgets::confirm_dialog(
        &gettextrs::gettext("Remove This Reaction?"),
        &gettextrs::gettext("Removes the reaction for everyone in the room."),
        &gettextrs::gettext("Remove"),
        adw::ResponseAppearance::Destructive,
        move || {
            let (Some(row), Some(button)) = (row.upgrade(), button.upgrade()) else {
                return;
            };
            button.set_sensitive(false);
            let Ok(user) = OwnedUserId::try_from(sender.as_str()) else {
                return;
            };
            let (room, target, key) = (room.clone(), target.clone(), key.clone());
            crate::support::widgets::on_tokio_try(
                &row,
                async move { crate::matrix::remove_reaction(&room, &target, &user, &key, None).await },
                move |row, result| match result {
                    Ok(()) => row.set_visible(false),
                    Err(error) => {
                        button.set_sensitive(true);
                        tracing::warn!(%error, "failed to remove a reaction");
                        let words = match error {
                            crate::matrix::ReactionRemoveError::NotFound => gettextrs::gettext(
                                "Breve couldn't find this reaction. It may be gone already.",
                            ),
                            crate::matrix::ReactionRemoveError::Failed(_) => {
                                gettextrs::gettext("The homeserver couldn't remove the reaction")
                            }
                        };
                        crate::support::widgets::toast_near(row, &words);
                    }
                },
            );
        },
    );
    dialog.present(Some(window));
}

#[cfg(test)]
mod tests {
    #[test]
    fn moderator_removes_other_reaction_only() {
        assert!(super::removable(
            true,
            "@bob:example.org",
            "@alice:example.org"
        ));
        assert!(!super::removable(
            true,
            "@alice:example.org",
            "@alice:example.org"
        ));
        assert!(!super::removable(
            false,
            "@bob:example.org",
            "@alice:example.org"
        ));
    }

    #[test]
    fn image_reaction_heading_says_picture() {
        assert_eq!(super::key_heading("👍", 2), "👍 · 2");
        assert_eq!(super::key_heading("mxc://x/y", 1), "A picture · 1");
        let long = "x".repeat(200);
        assert_eq!(
            super::key_heading(&long, 1).chars().count(),
            64 + " · 1".chars().count()
        );
    }
}
