//! Block a user by user ID from the Blocked users group, through the same path as `/ignore`.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{OwnedUserId, UserId};

use crate::domain::matrix_uri::{self, Target};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    Empty,
    NotAnId,
    Yourself,
}

/// Accepts a user ID or a link to a user.
pub(super) fn block_target(typed: &str, own: Option<&UserId>) -> Result<OwnedUserId, Refusal> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(Refusal::Empty);
    }
    let user = if let Some(Target::User(user)) = matrix_uri::parse(typed) {
        user
    } else {
        OwnedUserId::try_from(typed).map_err(|_| Refusal::NotAnId)?
    };
    if own == Some(&*user) {
        return Err(Refusal::Yourself);
    }
    Ok(user)
}

fn refusal_words(refusal: Refusal) -> String {
    match refusal {
        Refusal::Empty => gettextrs::gettext("Type a user ID, such as @name:example.org."),
        Refusal::NotAnId => {
            gettextrs::gettext("That isn't a user ID. Use the form @name:example.org.")
        }
        Refusal::Yourself => gettextrs::gettext("You can't block yourself."),
    }
}

impl super::AccountPages {
    pub(super) fn connect_block_button(&self) {
        let window = self.downgrade();
        self.imp().block_button.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.ask_to_block();
            }
        });
    }

    fn ask_to_block(&self) {
        self.ask_text(
            &gettextrs::gettext("Block a Person"),
            &gettextrs::gettext(
                "Breve hides messages and invites from this person. Type their user ID.",
            ),
            gtk::InputPurpose::FreeForm,
            &gettextrs::gettext("Block"),
            |window, text| window.block(&text),
        );
    }

    fn block(&self, typed: &str) {
        let Some(client) = self.client() else {
            return;
        };
        let user = match block_target(typed, client.user_id()) {
            Ok(user) => user,
            Err(refusal) => {
                self.toast(&refusal_words(refusal));
                return;
            }
        };
        let id = user.to_string();
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                let blocked = crate::matrix::set_ignored(&client, &id, true).await;
                (blocked, id)
            },
            |window, (blocked, id)| {
                if blocked {
                    window.toast(
                        &gettextrs::gettext("Breve now hides messages from {user}.")
                            .replace("{user}", &id),
                    );
                } else {
                    window.toast(&gettextrs::gettext("Breve can't block that person."));
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> OwnedUserId {
        OwnedUserId::try_from("@me:example.org").unwrap()
    }

    #[test]
    fn typed_user_id_is_target() {
        let target = block_target("  @alice:example.org ", Some(&me())).unwrap();
        assert_eq!(target, "@alice:example.org");
    }

    #[test]
    fn link_to_person_is_target() {
        let target = block_target("https://matrix.to/#/@alice:example.org", Some(&me())).unwrap();
        assert_eq!(target, "@alice:example.org");
    }

    #[test]
    fn blank_or_non_id_refused() {
        assert_eq!(block_target("   ", Some(&me())), Err(Refusal::Empty));
        assert_eq!(block_target("alice", Some(&me())), Err(Refusal::NotAnId));
        assert_eq!(
            block_target("#room:example.org", Some(&me())),
            Err(Refusal::NotAnId)
        );
    }

    #[test]
    fn user_can_t_block_themselves() {
        assert_eq!(
            block_target("@me:example.org", Some(&me())),
            Err(Refusal::Yourself)
        );
        assert!(block_target("@me:example.org", None).is_ok());
    }
}
