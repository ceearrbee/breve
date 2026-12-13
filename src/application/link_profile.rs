//! Forwards a `matrix:` URL to the profile whose account is on its homeserver
//! ([`crate::domain::profile_link`]). Only the main desktop file handles `matrix:`.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::Client;

use super::MatrixClientApplication;
use crate::domain::profile_link::{profile_for_link, Known, LinkProfile};
use crate::profile::account::{self, Account};
use crate::profile::store::{self, Roots};
use crate::profile::{Profile, ProfileName};

type Key = Option<ProfileName>;

impl MatrixClientApplication {
    /// Needs no window. A forward shows nothing here.
    pub(super) fn link_route(&self, uri: &str) -> (String, LinkProfile<Key>) {
        let live = self.imp().session.borrow().clone();
        let live_server = live
            .as_ref()
            .and_then(Client::user_id)
            .map(|user| user.server_name().to_string());
        let here = crate::profile::current().name().cloned();
        decide(uri, &account::all(&Roots::live()), &here, live_server)
    }

    pub(super) fn follow_link(&self, uri: &str, to: LinkProfile<Key>) {
        match to {
            LinkProfile::Here => self.route_uri(uri),
            LinkProfile::Forward(key) => {
                tracing::info!("forwarding address to another profile");
                self.forward_to(&key, uri);
            }
            LinkProfile::Ask(keys) => self.ask_profile(uri, keys),
        }
    }

    // If the profile doesn't start, the URL opens here.
    fn forward_to(&self, key: &Key, uri: &str) {
        let profile = profile_in(&store::list(&Roots::live()), key);
        self.forward_profile(profile, uri);
    }

    fn forward_profile(&self, profile: Profile, uri: &str) {
        let shown = title_of(&profile);
        let target = hopped(uri);
        let uri = uri.to_owned();
        let app = self.clone();
        // A process with no window yet must not quit before the forward finishes.
        let hold = self.hold();
        glib::spawn_future_local(async move {
            let _hold = hold;
            let finished = crate::support::runtime::spawn_blocking_tokio(move || {
                crate::profile::launcher::spawn_and_watch(&profile, Some(&target))
            })
            .await;
            if opens_here(
                finished
                    .ok()
                    .and_then(Result::ok)
                    .map(crate::profile::open_outcome)
                    .as_ref(),
            ) {
                tracing::warn!("profile failed to start for address; opening here");
                app.activate();
                app.route_uri(&uri);
                if let Some(window) = app.roster_window() {
                    window.toast(
                        &gettextrs::gettext(
                            "The profile “{}” didn't open, so the address opened in this profile.",
                        )
                        .replace("{}", &shown),
                    );
                }
            }
        });
    }

    // Several other profiles match the URL's homeserver, so the user picks one or opens it here.
    fn ask_profile(&self, uri: &str, keys: Vec<Key>) {
        let Some(window) = self.roster_window() else {
            return;
        };
        let dialog = crate::support::widgets::alert(Some(&gettextrs::gettext("Open in Which Profile?")),
            Some(&gettextrs::gettext(
                "More than one profile has an account on this address's homeserver. Select the profile to open it in.",
            )), &[("cancel", &gettextrs::gettext("_Cancel")), ("here", &gettextrs::gettext("Open in _This Profile"))]);
        let list = crate::support::widgets::boxed_list();
        let records = account::all(&Roots::live());
        let entries = store::list(&Roots::live());
        for key in keys {
            let user = records
                .iter()
                .find(|(each, _)| *each == key)
                .map(|(_, account)| account.user_id.clone())
                .unwrap_or_default();
            let profile = profile_in(&entries, &key);
            list.append(&profile_row(&dialog, self, profile, &user, uri));
        }
        dialog.set_extra_child(Some(&list));
        let (app, uri) = (self.clone(), uri.to_owned());
        dialog.connect_response(Some("here"), move |_, _| app.route_uri(&uri));
        dialog.present(Some(&window));
    }
}

fn profile_row(
    dialog: &adw::AlertDialog,
    app: &MatrixClientApplication,
    profile: Profile,
    user: &str,
    uri: &str,
) -> adw::ActionRow {
    // Show the label and user ID as plain text, not markup.
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(title_of(&profile))
        .subtitle(user)
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let (dialog, app, uri) = (dialog.downgrade(), app.clone(), uri.to_owned());
    row.connect_activated(move |_| {
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
        app.forward_profile(profile.clone(), &uri);
    });
    row
}

fn title_of(profile: &Profile) -> String {
    if profile.is_default() {
        gettextrs::gettext("Main")
    } else {
        profile.label()
    }
}

// The caller reads the store once for all rows and passes `entries`.
fn profile_in(entries: &[store::Entry], key: &Key) -> Profile {
    let Some(name) = key else {
        return Profile::default();
    };
    entries
        .iter()
        .find(|entry| entry.name == *name)
        .map_or_else(
            || Profile::named(name.clone(), false, None),
            store::Entry::profile,
        )
}

// Marks a URL that one profile already forwarded to another. The mark lives in the URL: a
// running profile receives it over D-Bus, and the environment can't carry a flag.
const HOP: &str = "x-breve-hop:";

// Returns the URL without its hop mark, and where it goes. The live session takes priority over
// its record. A forwarded URL opens here, so stale records can't bounce it back and forth.
fn decide(
    uri: &str,
    records: &[(Key, Account)],
    here: &Key,
    live_server: Option<String>,
) -> (String, LinkProfile<Key>) {
    if let Some(plain) = uri.strip_prefix(HOP) {
        return (plain.to_owned(), LinkProfile::Here);
    }
    let profiles = known_profiles(records, here, live_server);
    (uri.to_owned(), profile_for_link(uri, &profiles))
}

fn hopped(uri: &str) -> String {
    format!("{HOP}{uri}")
}

pub(super) fn needs_window(to: &LinkProfile<Key>) -> bool {
    !matches!(to, LinkProfile::Forward(_))
}

// A forward that didn't start opens the URL here so it isn't lost.
fn opens_here(outcome: Option<&crate::profile::OpenOutcome>) -> bool {
    !matches!(outcome, Some(crate::profile::OpenOutcome::Started))
}

// The live session takes priority over its record, which an earlier run wrote.
fn known_profiles(
    records: &[(Key, Account)],
    here: &Key,
    live_server: Option<String>,
) -> Vec<Known<Key>> {
    let mut known: Vec<Known<Key>> = records
        .iter()
        .filter(|(key, _)| live_server.is_none() || key != here)
        .filter_map(|(key, account)| {
            Some(Known {
                key: key.clone(),
                server: account.server()?,
                this: key == here,
            })
        })
        .collect();
    if let Some(server) = live_server {
        known.push(Known {
            key: here.clone(),
            server,
            this: true,
        });
    }
    known
}

/// Writes this profile's account record for other profiles to read.
pub(super) fn note_account(client: &Client) {
    let Some(user) = client.user_id() else {
        return;
    };
    let record = Account {
        user_id: user.to_string(),
        homeserver: client.homeserver().to_string(),
    };
    crate::logging::warn_err(
        "failed to write profile account record",
        account::write(&Roots::live(), crate::profile::current().name(), &record),
    );
}

/// After sign-out, no URL is forwarded to this profile.
pub(super) fn forget_account() {
    crate::logging::warn_err(
        "failed to remove profile account record",
        account::remove(&Roots::live(), crate::profile::current().name()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> Key {
        ProfileName::parse("work").unwrap().named()
    }

    fn record(key: Key, user: &str) -> (Key, Account) {
        (
            key,
            Account {
                user_id: user.to_owned(),
                homeserver: "https://example.org/".to_owned(),
            },
        )
    }

    fn other(user: &str) -> (Key, Account) {
        record(None, user)
    }

    #[test]
    fn profile_in_reads_entries() {
        let entries = [store::Entry {
            name: work().expect("a named profile"),
            label: Some("Office".to_owned()),
            isolated: true,
        }];
        let found = profile_in(&entries, &work());
        assert_eq!(found.label(), "Office");
        assert_eq!(profile_in(&[], &work()).label(), "work");
        assert!(profile_in(&entries, &None).is_default());
    }

    #[test]
    fn forward_needs_no_window() {
        assert!(!needs_window(&LinkProfile::Forward(work())));
        assert!(needs_window(&LinkProfile::Here));
        assert!(needs_window(&LinkProfile::Ask(vec![None, work()])));
    }

    #[test]
    fn failed_forward_opens_address_here() {
        use crate::profile::OpenOutcome;
        assert!(!opens_here(Some(&OpenOutcome::Started)));
        for failed in [
            None,
            Some(OpenOutcome::NoProfile),
            Some(OpenOutcome::Busy),
            Some(OpenOutcome::Failed),
        ] {
            assert!(opens_here(failed.as_ref()), "{failed:?}");
        }
    }

    #[test]
    fn forwarded_address_not_sent_back() {
        let records = [other("@me:s.org"), record(work(), "@me:s.org")];
        let uri = "matrix:r/x:s.org";
        let (first, to) = decide(uri, &records, &None, Some("a.org".to_owned()));
        assert_eq!(first, uri);
        assert_eq!(to, LinkProfile::Forward(work()));
        let unmarked = decide(uri, &records, &work(), Some("b.org".to_owned()));
        assert_eq!(
            unmarked.1,
            LinkProfile::Forward(None),
            "unmarked address loops"
        );
        let (second, to) = decide(&hopped(uri), &records, &work(), Some("b.org".to_owned()));
        assert_eq!(second, uri, "hop mark removed");
        assert_eq!(to, LinkProfile::Here);
    }

    #[test]
    fn live_session_replaces_record() {
        let records = [
            record(None, "@me:old.example"),
            record(work(), "@me:work.example"),
        ];
        let known = known_profiles(&records, &None, Some("new.example".to_owned()));
        let servers: Vec<(&Key, &str, bool)> = known
            .iter()
            .map(|each| (&each.key, each.server.as_str(), each.this))
            .collect();
        assert_eq!(
            servers,
            [
                (&work(), "work.example", false),
                (&None, "new.example", true)
            ]
        );
    }

    #[test]
    fn no_session_profile_record_counts() {
        let records = [
            record(None, "@me:home.org"),
            record(work(), "not a user id"),
        ];
        let known = known_profiles(&records, &work(), None);
        assert_eq!(known.len(), 1, "malformed user ID");
        assert_eq!(known[0].server, "home.org");
        assert!(!known[0].this);
    }
}
