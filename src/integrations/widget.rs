//! A widget that the integration manager serves gets the manager token in its URL (Element
//! does the same). Without it the manager answers 403. No step logs the URL.

use adw::prelude::*;
use matrix_sdk::Room;
use url::Url;

use crate::matrix::integrations::discovery::Manager;
use crate::matrix::integrations::widget_url::{belongs_to, with_token};
use crate::matrix::integrations::Consent;

use super::consent;
use super::flow::{find_manager, host_of, pending_terms, token_for};

/// Runs `open` with `url` plus the manager token when the manager serves the widget. Without a
/// kept consent it asks if `may_ask` and otherwise opens nothing. A refusal or failure opens the
/// bare URL.
pub(crate) fn open_with_token(
    parent: &gtk::Widget,
    room: &Room,
    url: &Url,
    may_ask: bool,
    open: impl Fn(&gtk::Widget, &Url) + 'static,
) {
    let (room, url, parent_weak) = (room.clone(), url.clone(), parent.downgrade());
    glib::spawn_future_local(async move {
        let manager = find_manager(&room)
            .await
            .filter(|manager| belongs_to(manager, &url));
        let (Some(parent), user) = (
            parent_weak.upgrade(),
            room.client().user_id().map(ToString::to_string),
        ) else {
            return;
        };
        let (Some(manager), Some(user)) = (manager, user) else {
            open(&parent, &url);
            return;
        };
        if let Some(consent) = Consent::given(&manager, &user, &consent::stored()) {
            with_consent(&parent, room, url, manager, consent, open);
            return;
        }
        if may_ask {
            ask(&parent, room, url, manager, user, open);
        }
    });
}

fn ask(
    parent: &gtk::Widget,
    room: Room,
    url: Url,
    manager: Manager,
    user: String,
    open: impl Fn(&gtk::Widget, &Url) + 'static,
) {
    let dialog = crate::support::widgets::alert(
        Some(&gettextrs::gettext("Use the Integration Manager?")),
        Some(&consent_words(&host_of(&manager.api_url))),
        &[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("allow", &gettextrs::gettext("Allow")),
        ],
    );
    dialog.set_response_appearance("allow", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    let parent_weak = parent.downgrade();
    let open = std::rc::Rc::new(open);
    dialog.connect_response(None, move |_, response| {
        let Some(parent) = parent_weak.upgrade() else {
            return;
        };
        if response == "allow" {
            consent::allow(&user, &manager.api_url);
        }
        let open = std::rc::Rc::clone(&open);
        let open = move |parent: &gtk::Widget, url: &Url| open(parent, url);
        match Consent::given(&manager, &user, &consent::stored()) {
            Some(consent) if response == "allow" => {
                with_consent(
                    &parent,
                    room.clone(),
                    url.clone(),
                    manager.clone(),
                    consent,
                    open,
                );
            }
            _ => open(&parent, &url),
        }
    });
    dialog.present(Some(parent));
}

fn with_consent(
    parent: &gtk::Widget,
    room: Room,
    url: Url,
    manager: Manager,
    consent: Consent,
    open: impl Fn(&gtk::Widget, &Url) + 'static,
) {
    let parent_weak = parent.downgrade();
    glib::spawn_future_local(async move {
        let client = room.client();
        let result = crate::support::runtime::spawn_tokio_try(async move {
            let token = token_for(&client, &manager, &consent).await?;
            let unsigned = !pending_terms(&client, &manager, &consent).await?.is_empty();
            Ok::<_, crate::matrix::integrations::Error>((token, unsigned))
        })
        .await;
        let Some(parent) = parent_weak.upgrade() else {
            return;
        };
        match result {
            Ok((token, unsigned)) => {
                // The manager refuses the token until its terms are accepted.
                if unsigned {
                    crate::support::widgets::toast_near(&parent, &terms_hint());
                }
                open(&parent, &with_token(&url, &token));
            }
            Err(error) => {
                tracing::warn!(%error, "no manager token for widget");
                open(&parent, &url);
            }
        }
    });
}

fn terms_hint() -> String {
    gettextrs::gettext(
        "Accept the integration manager's terms first under Files and Widgets › Manage Integrations.",
    )
}

fn consent_words(host: &str) -> String {
    gettextrs::gettext(
        "This widget comes from the integration manager at {}, and it needs a manager token. \
         To get one, Breve sends your user ID and an OpenID identity token from your homeserver \
         to {}. The widget's address contains the token.",
    )
    .replace("{}", host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_names_host_and_data() {
        let body = consent_words("dim.example");
        assert_eq!(body.matches("dim.example").count(), 2);
        for part in [
            "user ID",
            "OpenID identity token",
            "manager token",
            "contains the token",
        ] {
            assert!(body.contains(part), "{part:?} is missing");
        }
    }
}
