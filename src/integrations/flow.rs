//! Per-room flow to the integration manager page. It runs discovery, consent, token and terms.
//! No step logs the token.

use adw::prelude::*;
use matrix_sdk::Room;

use crate::matrix::integrations::discovery::{self, Manager};
use crate::matrix::integrations::terms::{self, Policy};
use crate::matrix::integrations::token::{self, Token};
use crate::matrix::integrations::ui_url;
use crate::matrix::integrations::{register, Consent, Error};

use super::consent;

pub(crate) async fn find_manager(room: &Room) -> Option<Manager> {
    let client = room.client();
    crate::support::runtime::spawn_tokio(async move { discovery::discover(&client).await })
        .await
        .unwrap_or_default()
}

/// `parent` hosts the dialogs and toasts.
pub(crate) fn manage(parent: &gtk::Widget, room: Room, room_name: String, manager: Manager) {
    let Some(user) = room.client().user_id().map(ToString::to_string) else {
        return;
    };
    if let Some(consent) = Consent::given(&manager, &user, &consent::stored()) {
        signed_in(parent, room, room_name, manager, consent);
        return;
    }
    let body = consent_body(&host_of(&manager.api_url));
    let dialog = crate::support::widgets::alert(
        Some(&gettextrs::gettext("Use the Integration Manager?")),
        Some(&body),
        &[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("allow", &gettextrs::gettext("Allow")),
        ],
    );
    dialog.set_response_appearance("allow", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    let parent_weak = parent.downgrade();
    dialog.connect_response(None, move |_, response| {
        if response != "allow" {
            return;
        }
        consent::allow(&user, &manager.api_url);
        let (Some(parent), Some(consent)) = (
            parent_weak.upgrade(),
            Consent::given(&manager, &user, &consent::stored()),
        ) else {
            return;
        };
        signed_in(
            &parent,
            room.clone(),
            room_name.clone(),
            manager.clone(),
            consent,
        );
    });
    dialog.present(Some(parent));
}

fn signed_in(
    parent: &gtk::Widget,
    room: Room,
    room_name: String,
    manager: Manager,
    consent: Consent,
) {
    let parent_weak = parent.downgrade();
    glib::spawn_future_local(async move {
        let client = room.client();
        let (m, c) = (manager.clone(), consent.clone());
        let result = crate::support::runtime::spawn_tokio_try(async move {
            let token = token_for(&client, &m, &c).await?;
            let pending = pending_terms(&client, &m, &c).await?;
            Ok::<_, Error>((token, pending))
        })
        .await;
        let Some(parent) = parent_weak.upgrade() else {
            return;
        };
        match result {
            Ok((token, pending)) if pending.is_empty() => {
                open_page(&parent, &room, &room_name, &manager, &token);
            }
            Ok((token, pending)) => {
                ask_terms(&parent, room, room_name, manager, consent, token, pending);
            }
            Err(error) => fail(&parent, &error),
        }
    });
}

/// Reuses the stored token if the manager accepts it, else registers one. Deletes a refused token.
pub(super) async fn token_for(
    client: &matrix_sdk::Client,
    manager: &Manager,
    consent: &Consent,
) -> Result<Token, Error> {
    let user = consent.user();
    if let Some(kept) = token::load(user, &manager.api_url).await? {
        // Unsigned terms don't invalidate the token, so the terms step follows.
        match register::check(manager, consent, &kept).await {
            Ok(true) | Err(Error::TermsNotSigned) => return Ok(kept),
            // Registration replaces the item, and a failure here stops nothing.
            Ok(false) => crate::logging::warn_err(
                "failed to delete refused manager token",
                token::forget(user, &manager.api_url).await,
            ),
            Err(error) => return Err(error),
        }
    }
    register::register(client, manager, consent).await
}

pub(super) async fn pending_terms(
    client: &matrix_sdk::Client,
    manager: &Manager,
    consent: &Consent,
) -> Result<Vec<Policy>, Error> {
    let policies = terms::terms(manager, consent, &language()).await?;
    let accepted = terms::accepted_terms(client).await?;
    Ok(terms::pending(&policies, &accepted))
}

fn language() -> String {
    glib::language_names()
        .first()
        .map_or_else(|| "en".to_owned(), |name| primary_language(name.as_str()))
}

// `en_US.UTF-8` gives `en`, and `C` and `POSIX` do too.
fn primary_language(locale: &str) -> String {
    let code: String = locale
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_lowercase();
    if code.is_empty() || code == "c" || code == "posix" {
        "en".to_owned()
    } else {
        code
    }
}

fn ask_terms(
    parent: &gtk::Widget,
    room: Room,
    room_name: String,
    manager: Manager,
    consent: Consent,
    token: Token,
    pending: Vec<Policy>,
) {
    let dialog = adw::AlertDialog::new(
        Some(&gettextrs::gettext("Accept the Terms?")),
        Some(&gettextrs::gettext(
            "Review and accept the integration manager's terms before continuing.",
        )),
    );
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for policy in &pending {
        let label = format!("{} ({})", policy.name, policy.version);
        list.append(&gtk::LinkButton::with_label(&policy.url, &label));
    }
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[
        ("cancel", &gettextrs::gettext("Cancel")),
        ("accept", &gettextrs::gettext("Accept")),
    ]);
    dialog.set_response_appearance("accept", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    crate::support::dialog::close_on_ctrl_w(&dialog);
    let parent_weak = parent.downgrade();
    dialog.connect_response(None, move |_, response| {
        if response != "accept" {
            return;
        }
        let urls = accepted_urls(&pending);
        let (room, room_name, manager, consent, token) = (
            room.clone(),
            room_name.clone(),
            manager.clone(),
            consent.clone(),
            token.clone(),
        );
        let parent_weak = parent_weak.clone();
        glib::spawn_future_local(async move {
            let client = room.client();
            let (m, t) = (manager.clone(), token.clone());
            let result = crate::support::runtime::spawn_tokio_try(async move {
                terms::accept(&client, &m, &consent, &t, &urls).await
            })
            .await;
            let Some(parent) = parent_weak.upgrade() else {
                return;
            };
            match result {
                Ok(()) => open_page(&parent, &room, &room_name, &manager, &token),
                Err(error) => fail(&parent, &error),
            }
        });
    });
    dialog.present(Some(parent));
}

// Every URL of each policy. Accepting one language counts for all.
fn accepted_urls(pending: &[Policy]) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for url in pending.iter().flat_map(|policy| policy.all_urls.iter()) {
        if !urls.contains(url) {
            urls.push(url.clone());
        }
    }
    urls
}

// Opens the manager page in a Breve window, so no browser history keeps the token in the URL.
// The page has no widget API but gets a widget's navigation guards. A build without a web
// view opens the browser instead, and the consent text says which.
fn open_page(parent: &gtk::Widget, room: &Room, room_name: &str, manager: &Manager, token: &Token) {
    let theme = if adw::StyleManager::default().is_dark() {
        "dark"
    } else {
        "light"
    };
    let url = match ui_url::manager_page(manager, token, room.room_id(), room_name, theme) {
        Ok(url) => url,
        Err(error) => {
            fail(parent, &error);
            return;
        }
    };
    #[cfg(feature = "web-embed")]
    {
        let Ok(page) = url::Url::parse(&url) else {
            fail(parent, &Error::Malformed);
            return;
        };
        let account = room
            .client()
            .user_id()
            .map(ToString::to_string)
            .unwrap_or_default();
        let host = crate::widgets_embed::page_host(
            &account,
            MANAGER_PAGE,
            &page,
            &gettextrs::gettext("Integration Manager"),
        );
        crate::widgets_embed::host_in_window(parent, &host);
    }
    #[cfg(not(feature = "web-embed"))]
    crate::support::uri::open_from(parent, &url);
}

// Key for the manager page, and only one opens per account.
#[cfg(feature = "web-embed")]
const MANAGER_PAGE: &str = "integration-manager";

// This toasts the failure, and the log gets the error kind but never a token.
fn fail(parent: &gtk::Widget, error: &Error) {
    tracing::warn!(%error, "integration manager flow failed");
    if let Some(text) = failure_text(error) {
        crate::support::widgets::toast_near(parent, &text);
    }
}

// `None` for a stopped task, whose own toast already told the user.
fn failure_text(error: &Error) -> Option<String> {
    Some(gettextrs::gettext(match error {
        Error::Insecure => "The integration manager's address isn't secure.",
        Error::OpenId(_) => "Your homeserver didn't let you sign in to the integration manager.",
        Error::Unauthorized => "The integration manager didn't accept the token. Try again.",
        Error::TermsNotSigned => "Accept the terms of the integration manager first.",
        Error::Request(_) | Error::Malformed => {
            "The integration manager sent an invalid response. Try again later."
        }
        Error::AccountData(_) => "Your homeserver didn't save the accepted terms. Try again.",
        Error::Keyring(_) => "The keyring didn't save the integration manager's token.",
        Error::Stopped(_) => return None,
    }))
}

/// A text that doesn't parse comes back whole.
pub(super) fn host_of(api_url: &str) -> String {
    url::Url::parse(api_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| api_url.to_owned())
}

fn consent_body(host: &str) -> String {
    consent_words(host, cfg!(feature = "web-embed"))
}

// `in_breve` is true when the build has a web view, so the page then opens in Breve
// and no history keeps its URL.
fn consent_words(host: &str, in_breve: bool) -> String {
    let text = if in_breve {
        gettextrs::gettext(
            "Breve will send your user ID, an OpenID token, the room ID and name, and a \
             manager token to {}. The page opens in a Breve window and can add widgets \
             and bots to this room.",
        )
    } else {
        gettextrs::gettext(
            "Breve will send your user ID, an OpenID token, the room ID and name, and a \
             manager token to {}. It opens in your web browser, so its URL (including \
             the token) will be saved in your browser history. This service can add \
             widgets and bots to this room.",
        )
    };
    text.replace("{}", host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(urls: &[&str]) -> Policy {
        Policy {
            id: "terms_of_service".to_owned(),
            version: "1".to_owned(),
            name: "Terms".to_owned(),
            url: urls[0].to_owned(),
            all_urls: urls.iter().map(|url| (*url).to_owned()).collect(),
        }
    }

    #[test]
    fn consent_names_everything_sent() {
        for in_breve in [false, true] {
            let body = consent_words("scalar.example", in_breve);
            for part in [
                "user ID",
                "OpenID token",
                "room ID and name",
                "manager token",
            ] {
                assert!(body.contains(part), "{part:?} is missing");
            }
            assert_eq!(body.contains("including the token"), !in_breve);
            assert_eq!(body.contains("browser history"), !in_breve);
            assert_eq!(body.contains("Breve window"), in_breve);
        }
        assert_eq!(
            consent_body("h"),
            consent_words("h", cfg!(feature = "web-embed"))
        );
    }

    #[test]
    fn failure_text_omits_sign_in() {
        for error in [
            Error::Insecure,
            Error::OpenId(String::new()),
            Error::Unauthorized,
            Error::TermsNotSigned,
            Error::Request(String::new()),
            Error::Malformed,
            Error::AccountData(String::new()),
            Error::Keyring(String::new()),
        ] {
            let text = failure_text(&error).expect("a failure text");
            assert!(!text.contains("sign-in"), "{error:?}");
        }
    }

    #[test]
    fn consent_names_host_only() {
        let body = consent_body(&host_of("https://scalar.example/api"));
        assert!(body.contains("scalar.example"));
        assert!(!body.contains("/api"));
        assert_eq!(host_of("not an address"), "not an address");
    }

    #[test]
    fn acceptance_covers_each_language_once() {
        let pending = vec![
            policy(&["https://a/en", "https://a/de"]),
            policy(&["https://a/de", "https://b/en"]),
        ];
        assert_eq!(
            accepted_urls(&pending),
            vec!["https://a/en", "https://a/de", "https://b/en"]
        );
        assert!(accepted_urls(&[]).is_empty());
    }

    #[test]
    fn language_is_primary_code() {
        assert_eq!(primary_language("de_DE.UTF-8"), "de");
        assert_eq!(primary_language("pt-BR"), "pt");
        assert_eq!(primary_language("C"), "en");
        assert_eq!(primary_language("POSIX"), "en");
        assert_eq!(primary_language(""), "en");
    }

    #[test]
    fn failure_text_omits_error_detail() {
        let text = failure_text(&Error::Request("token=secret".to_owned())).unwrap_or_default();
        assert!(!text.contains("secret"));
        let text = failure_text(&Error::OpenId("https://hs/x".to_owned())).unwrap_or_default();
        assert!(!text.contains("https"));
    }

    #[test]
    fn stopped_flow_no_toast() {
        assert_eq!(
            failure_text(&Error::Stopped(crate::support::runtime::Panicked)),
            None
        );
    }
}
