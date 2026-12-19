//! Opens URLs. Links, `matrix.to` pages and notification rooms go to
//! [`MatrixClientApplication::route_uri`], and `/join` goes through [`join_room_or_alias`].

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{
    OwnedRoomAliasId, OwnedRoomOrAliasId, OwnedServerName, OwnedUserId, RoomId,
};
use matrix_sdk::Client;

use super::MatrixClientApplication;
use crate::domain::join_route::Route;
use crate::domain::matrix_uri::Target;

/// Which caller asked to join. A link names no reason on failure, but `/join` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    Link,
    Command,
}

impl Asked {
    fn failure(self, error: &crate::matrix::DirectoryError) -> String {
        match self {
            Self::Link => gettextrs::gettext("Couldn't join that room."),
            Self::Command => crate::matrix::join_failure_message(error.join_failure()),
        }
    }
}

// URLs that arrived before a session existed. `queue` runs on any thread, so a `Mutex` guards them.
static PENDING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Stores `uri` and schedules a drain on the main loop, in case `start_session` already ran.
/// Safe to call from any thread.
pub(crate) fn queue(uri: String) {
    hold(uri);
    // Every GTK widget below belongs to the main loop.
    glib::idle_add_once(|| {
        if let Some(app) = crate::application::instance() {
            app.drain_pending_uris();
        }
    });
}

// Only stores the URL, so tests need no main loop.
fn hold(uri: String) {
    if let Ok(mut pending) = PENDING.lock() {
        // A queue that grows past a few entries means something is wrong, so this drops the rest.
        if pending.len() < 8 {
            pending.push(uri);
        }
    }
}

fn taken() -> Vec<String> {
    PENDING
        .lock()
        .map(|mut pending| std::mem::take(&mut *pending))
        .unwrap_or_default()
}

/// Opens the room that a Matrix URL names, or offers to join it.
pub(crate) fn open_matrix_uri(uri: &str) {
    if let Some(app) = crate::application::instance() {
        app.route_uri(uri);
    }
}

/// Runs `/join`: a room the account holds opens, any other room shows the sheet before the join.
pub(crate) fn join_room_or_alias(target: &OwnedRoomOrAliasId, via: Vec<OwnedServerName>) {
    let Some(app) = crate::application::instance() else {
        return;
    };
    let Some(client) = app.imp().session.borrow().clone() else {
        return;
    };
    app.route_join(&client, target, via, Asked::Command);
}

// For a link another user wrote, such as one in a topic. A Matrix URL opens in Breve, and any
// other goes through [`crate::support::uri::open_link_from`].
fn open_link_from(widget: &impl IsA<gtk::Widget>, uri: &str) {
    if crate::domain::matrix_uri::parse(uri).is_some() {
        open_matrix_uri(uri);
    } else {
        crate::support::uri::open_link_from(widget, uri);
    }
}

/// GTK's default handler opens any scheme without asking. Route each link through
/// [`open_link_from`] instead.
pub(crate) fn route_label_links(label: &gtk::Label) {
    label.connect_activate_link(|label, uri| {
        open_link_from(label, uri);
        glib::Propagation::Stop
    });
}

impl MatrixClientApplication {
    pub(crate) fn route_uri(&self, uri: &str) {
        let Some(target) = crate::domain::matrix_uri::parse(uri) else {
            tracing::warn!("address names nothing Breve can open");
            if let Some(window) = self.roster_window() {
                window.toast(&gettextrs::gettext("Couldn't open that address."));
            }
            return;
        };
        let Some(client) = self.imp().session.borrow().clone() else {
            // `drain_pending_uris` opens it after the session starts.
            tracing::info!("address arrived before session; queued until session starts");
            queue(uri.to_owned());
            return;
        };
        let via = crate::domain::matrix_uri::join_target(uri)
            .map(|(_, via)| via)
            .unwrap_or_default();
        match target {
            Target::Room(id) => self.route_room(&client, &id, via, Asked::Link),
            Target::Alias(alias) => self.route_alias(&client, &alias, via, Asked::Link),
            Target::User(user) => self.route_user(&client, &user),
        }
    }

    fn route_join(
        &self,
        client: &Client,
        target: &OwnedRoomOrAliasId,
        via: Vec<OwnedServerName>,
        asked: Asked,
    ) {
        if let Ok(id) = RoomId::parse(target.as_str()) {
            self.route_room(client, &id, via, asked);
        } else if let Ok(alias) = OwnedRoomAliasId::try_from(target.as_str()) {
            self.route_alias(client, &alias, via, asked);
        }
    }

    fn route_room(&self, client: &Client, id: &RoomId, via: Vec<OwnedServerName>, asked: Asked) {
        let held = client
            .get_room(id)
            .map(|room| super::invite::membership_of(room.state()));
        match crate::domain::join_route::route(held) {
            Route::Open => {
                tracing::info!(
                    room = crate::logging::scoped(id),
                    "opening room from address"
                );
                self.open_room_now(id);
            }
            Route::Sheet => {
                tracing::info!("address names room not in account");
                self.offer_to_join(id.to_owned().into(), via, asked);
            }
        }
    }

    // Resolves the alias through the homeserver's directory, not by trusting a room that claims
    // it.
    fn route_alias(
        &self,
        client: &Client,
        alias: &OwnedRoomAliasId,
        via: Vec<OwnedServerName>,
        asked: Asked,
    ) {
        let (client, lookup) = (client.clone(), alias.clone());
        let alias = alias.clone();
        let stamp = crate::support::generation::start_open();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::alias_opens(&client, &lookup).await },
            move |app, opens| {
                app.alias_resolved(opens, alias, via, asked, stamp);
            },
        );
    }

    /// Opens or offers the room of a resolved alias. Returns `false` if a later open or a
    /// sign-out came during the lookup.
    pub(super) fn alias_resolved(
        &self,
        opens: crate::matrix::AliasOpens,
        alias: OwnedRoomAliasId,
        via: Vec<OwnedServerName>,
        asked: Asked,
        stamp: u64,
    ) -> bool {
        if !crate::support::generation::is_latest_open(stamp) {
            return false;
        }
        match opens {
            crate::matrix::AliasOpens::Room(room_id) => {
                tracing::info!("address resolves to room in account");
                self.open_room_now(&room_id);
            }
            crate::matrix::AliasOpens::Join => {
                tracing::info!("address names room not in account");
                self.offer_to_join(alias.into(), via, asked);
            }
        }
        true
    }

    // Opens the DM with the user, or the new-DM search with the user filled in if there is none.
    fn route_user(&self, client: &Client, user: &OwnedUserId) {
        if let Some(room) = client.get_dm_room(user) {
            self.open_room_now(room.room_id());
            return;
        }
        let Some(window) = self.roster_window() else {
            return;
        };
        crate::new_conversation::present_new_dm(&window, client.clone(), user.as_str());
    }

    // The sheet comes first: other members see the join. The title is the target until
    // the summary loads. The real target shows whatever the link text says.
    fn offer_to_join(&self, target: OwnedRoomOrAliasId, via: Vec<OwnedServerName>, asked: Asked) {
        let Some(client) = self.imp().session.borrow().clone() else {
            return;
        };
        let Some(anchor) = self
            .active_window()
            .or_else(|| self.roster_window().map(Cast::upcast))
        else {
            return;
        };
        let sheet = crate::dialogs::join_sheet::Target {
            room_or_alias_id: target.clone(),
            via: via.clone(),
            name: target.to_string(),
            ask: false,
        };
        let held = client.clone();
        crate::dialogs::join_sheet::present(
            &anchor,
            client,
            sheet,
            weak!(self as app, move |choices| app.join_from_sheet(
                held.clone(),
                target.clone(),
                via.clone(),
                choices,
                asked
            )),
        );
    }

    // The join finishes later, but the open stamp is taken now.
    fn join_from_sheet(
        &self,
        client: Client,
        target: OwnedRoomOrAliasId,
        via: Vec<OwnedServerName>,
        choices: crate::dialogs::join_sheet::Choices,
        asked: Asked,
    ) {
        if choices.ask {
            self.ask_from_sheet(client, target, via, choices, asked);
            return;
        }
        let stamp = crate::support::generation::start_open();
        let session = crate::matrix::current_session_generation();
        let held = client.clone();
        let (room, servers) = (target.clone(), via.clone());
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::join_public_room(&client, &target, &via).await },
            move |app, joined| match joined {
                // The choices and the toast belong to the account that joined.
                _ if !crate::matrix::session_is(session) => {}
                Ok(room_id) => {
                    if let Some(room) = held.get_room(&room_id) {
                        crate::dialogs::join_sheet::apply_after_join(room, &choices);
                    }
                    app.open_room_after(&room_id, stamp, None);
                }
                Err(error) => {
                    tracing::warn!(%error, "joining from address failed");
                    let request =
                        weak!(app, move |choices: &crate::dialogs::join_sheet::Choices| {
                            if crate::matrix::session_is(session) {
                                app.ask_from_sheet(
                                    held.clone(),
                                    room.clone(),
                                    servers.clone(),
                                    choices.clone(),
                                    asked,
                                );
                            }
                        });
                    if !crate::dialogs::join_sheet::offer_request(
                        app.active_window().as_ref(),
                        choices,
                        error.join_failure(),
                        request,
                    ) {
                        crate::support::toast::toast_in_active_window(&asked.failure(&error));
                    }
                }
            },
        );
    }

    // The room opens only once a member accepts.
    fn ask_from_sheet(
        &self,
        client: Client,
        target: OwnedRoomOrAliasId,
        via: Vec<OwnedServerName>,
        choices: crate::dialogs::join_sheet::Choices,
        asked: Asked,
    ) {
        let reason = choices.reason.clone();
        let session = crate::matrix::current_session_generation();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::knock_public_room(&client, &target, via, reason).await },
            move |_, sent| match sent {
                _ if !crate::matrix::session_is(session) => {}
                Ok(room_id) => {
                    crate::dialogs::join_sheet::apply_after_ask(room_id.as_str(), &choices);
                    crate::support::toast::toast_in_active_window(&gettextrs::gettext(
                        "Request to join sent.",
                    ));
                }
                Err(error) => {
                    tracing::warn!(%error, "asking to join from address failed");
                    crate::support::toast::toast_in_active_window(&asked.failure(&error));
                }
            },
        );
    }

    /// Each URL goes back through [`Self::route_uri`], which doesn't queue while a session is up.
    pub(crate) fn drain_pending_uris(&self) {
        if self.imp().session.borrow().is_none() {
            return;
        }
        for uri in taken() {
            self.route_uri(&uri);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{hold, taken};

    #[test]
    fn queue_returns_held_then_empties() {
        let _ = taken();
        hold("matrix:r/one:example.org".to_owned());
        hold("matrix:r/two:example.org".to_owned());
        assert_eq!(
            taken(),
            ["matrix:r/one:example.org", "matrix:r/two:example.org"]
        );
        assert!(taken().is_empty());
    }

    #[test]
    fn queue_stops_at_limit() {
        let _ = taken();
        for index in 0..40 {
            hold(format!("matrix:r/room{index}:example.org"));
        }
        assert_eq!(taken().len(), 8);
    }
}
