//! Link previews per room, from the account data `org.matrix.room.preview_urls` that Element also
//! writes. A preview sends the URL to the homeserver, so check [`previews_off_loaded`] first.

use crate::support::session_scope::Scoped;
use std::collections::BTreeMap;

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::ruma::events::RoomAccountDataEvent;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk::{Client, Room};
use serde::{Deserialize, Serialize};

/// `{"disable": true}` turns the room's previews off. An absent or false value defers to the app
/// setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "org.matrix.room.preview_urls", kind = RoomAccountData)]
pub(crate) struct PreviewUrlsEventContent {
    #[serde(default)]
    disable: bool,
}

#[derive(Default)]
struct Known(BTreeMap<OwnedRoomId, bool>);

impl Known {
    fn set(&mut self, room: &RoomId, off: bool) {
        self.0.insert(room.to_owned(), off);
    }

    // A store value only fills a gap, and a newer value from sync stays.
    fn fill(&mut self, room: &RoomId, off: bool) -> bool {
        *self.0.entry(room.to_owned()).or_insert(off)
    }

    fn get(&self, room: &RoomId) -> Option<bool> {
        self.0.get(room).copied()
    }
}

// Per-room choice for this session. It is cleared at session end so no choice reaches the next
// account.
static KNOWN: Scoped<Known> = Scoped::new(|| Known(BTreeMap::new()));

fn known() -> std::sync::MutexGuard<'static, Known> {
    KNOWN.lock()
}

pub(crate) fn watch(client: &Client) {
    // The handler can outlive the session. It writes for its own session only.
    let session = crate::support::session_scope::generation();
    client.add_event_handler(
        move |event: RoomAccountDataEvent<PreviewUrlsEventContent>, room: Room| async move {
            if let Some(mut known) = KNOWN.lock_in(session).filter(|_| super::session_active()) {
                known.set(room.room_id(), event.content.disable);
            }
        },
    );
}

/// An unread room has no answer, so the app setting decides. Requests use [`previews_off_loaded`].
pub(crate) fn previews_off(room_id: &RoomId) -> bool {
    known().get(room_id) == Some(true)
}

/// A failed read says "off": a preview that goes out can't be taken back.
pub(crate) async fn previews_off_loaded(room: &Room) -> bool {
    if let Some(off) = known().get(room.room_id()) {
        return off;
    }
    let session = crate::support::session_scope::generation();
    match room.account_data_static::<PreviewUrlsEventContent>().await {
        Ok(stored) => {
            let off = stored
                .and_then(|raw| raw.deserialize().ok())
                .is_some_and(|event| event.content.disable);
            match KNOWN.lock_in(session).filter(|_| super::session_active()) {
                Some(mut known) => known.fill(room.room_id(), off),
                None => off,
            }
        }
        Err(error) => {
            tracing::warn!(%error, "failed to read room link preview setting");
            true
        }
    }
}

pub(crate) async fn set_previews_off(room: &Room, off: bool) -> Result<(), matrix_sdk::Error> {
    let session = crate::support::session_scope::generation();
    room.set_account_data(PreviewUrlsEventContent { disable: off })
        .await?;
    if let Some(mut known) = KNOWN.lock_in(session).filter(|_| super::session_active()) {
        known.set(room.room_id(), off);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::room_id;

    #[test]
    fn event_reads_form_that_element_writes() {
        let off: PreviewUrlsEventContent =
            serde_json::from_str(r#"{"disable": true}"#).expect("it reads");
        assert!(off.disable);
        let on: PreviewUrlsEventContent =
            serde_json::from_str(r#"{"disable": false}"#).expect("it reads");
        assert!(!on.disable);
        let bare: PreviewUrlsEventContent = serde_json::from_str("{}").expect("it reads");
        assert!(!bare.disable);
    }

    #[test]
    fn event_writes_form_that_element_reads() {
        let content = PreviewUrlsEventContent { disable: true };
        assert_eq!(
            serde_json::to_value(&content).expect("it writes"),
            serde_json::json!({"disable": true})
        );
    }

    #[test]
    fn room_known_after_value_comes() {
        let room = room_id!("!a:example.org");
        let mut known = Known::default();
        assert_eq!(known.get(room), None);
        known.set(room, true);
        assert_eq!(known.get(room), Some(true));
        known.set(room, false);
        assert_eq!(known.get(room), Some(false));
        assert_eq!(known.get(room_id!("!b:example.org")), None);
    }

    #[test]
    fn store_fill_skips_newer_value() {
        let room = room_id!("!a:example.org");
        let mut known = Known::default();
        known.set(room, true);
        assert!(known.fill(room, false), "sync value stays");
        let other = room_id!("!b:example.org");
        assert!(!known.fill(other, false), "empty takes store");
        assert_eq!(known.get(other), Some(false));
    }

    #[test]
    fn late_old_session_value_excluded() {
        let room = room_id!("!late:example.org");
        let old = crate::support::session_scope::generation();
        crate::support::session_scope::end();
        if let Some(mut known) = KNOWN.lock_in(old) {
            known.set(room, true);
        }
        assert!(!previews_off(room));
    }

    #[matrix_sdk_test::async_test]
    async fn test_write_after_sign_out_ignored() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};

        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!write:localhost")).await;
        wiremock::Mock::given(method("PUT"))
            .and(path_regex(
                r"/account_data/org\.matrix\.room\.preview_urls$",
            ))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .mount(server.server())
            .await;

        crate::matrix::set_session_active(true);
        set_previews_off(&room, true)
            .await
            .expect("the write goes out");
        assert!(previews_off(room.room_id()));

        crate::support::session_scope::end();
        crate::matrix::set_session_active(false);
        set_previews_off(&room, true)
            .await
            .expect("the write goes out");
        assert!(!previews_off(room.room_id()), "no session, no value");
    }

    #[test]
    fn sign_out_forgets_every_room() {
        let room = room_id!("!sign-out:example.org");
        known().set(room, true);
        assert!(previews_off(room));
        crate::support::session_scope::end();
        assert!(!previews_off(room));
    }
}
