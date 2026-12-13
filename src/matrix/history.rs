//! Pages older history from `/messages` straight to the caller, bypassing the event cache so an
//! open timeline doesn't grow. The SDK decrypts each event this device has a key for.

use std::collections::HashMap;

use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::api::client::filter::RoomEventFilter;
use matrix_sdk::ruma::events::{AnyStateEvent, StateEvent};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedUserId, UInt, UserId};
use matrix_sdk::Room;

#[derive(Debug)]
pub(crate) struct HistoryPage {
    pub chunk: Vec<TimelineEvent>,
    /// Member events a lazy-loading filter sends with the page.
    pub state: Vec<Raw<AnyStateEvent>>,
    pub next: Option<String>,
}

/// Pages back `limit` events from token `from` through `filter`. `None` starts at the newest.
pub(crate) async fn page_back(
    room: &Room,
    from: Option<String>,
    limit: u32,
    filter: RoomEventFilter,
) -> matrix_sdk::Result<HistoryPage> {
    let mut options = MessagesOptions::backward().from(from.as_deref());
    options.limit = UInt::from(limit);
    options.filter = filter;
    let messages = room.messages(options).await?;
    Ok(HistoryPage {
        next: next_token(from.as_deref(), messages.end),
        chunk: messages.chunk,
        state: messages.state,
    })
}

/// A homeserver that echoes the given token would make a load ask forever, so that answer ends the
/// history.
pub(crate) fn next_token(previous: Option<&str>, end: Option<String>) -> Option<String> {
    end.filter(|end| previous != Some(end.as_str()))
}

#[derive(Debug, Default)]
pub(crate) struct SenderNames {
    known: HashMap<OwnedUserId, String>,
    // Names from page member events, for members missing from the store.
    sent: HashMap<OwnedUserId, String>,
}

impl SenderNames {
    pub(crate) fn learn(&mut self, state: &[Raw<AnyStateEvent>]) {
        for raw in state {
            if let Ok(AnyStateEvent::RoomMember(StateEvent::Original(member))) = raw.deserialize() {
                if let Some(name) = member.content.displayname {
                    self.sent.insert(member.state_key, name);
                }
            }
        }
    }

    /// Resolves via the store, then a page member event, then the user ID. A name another member
    /// also holds gets the user ID appended. Two senders never look the same.
    pub(crate) async fn name(&mut self, room: &Room, user: &UserId) -> String {
        if let Some(name) = self.known.get(user) {
            return name.clone();
        }
        let stored = room.get_member_no_sync(user).await.ok().flatten();
        let name = if let Some(member) = stored
            .as_ref()
            .filter(|member| member.display_name().is_some())
        {
            super::names::name_or_id_marked(
                member.display_name(),
                member.name_ambiguous(),
                user.as_str(),
            )
        } else {
            let display = self.sent.get(user).map(String::as_str);
            super::names::name_or_id_marked(display, self.sent_twice(user), user.as_str())
        };
        self.known.insert(user.to_owned(), name.clone());
        name
    }

    fn sent_twice(&self, user: &UserId) -> bool {
        self.sent.get(user).is_some_and(|name| {
            self.sent
                .iter()
                .any(|(other, held)| other != user && held == name)
        })
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use matrix_sdk_test::event_factory::EventFactory;

    use super::*;

    #[test]
    fn unchanged_token_ends_history() {
        assert_eq!(
            next_token(None, Some("t1".to_owned())).as_deref(),
            Some("t1")
        );
        assert_eq!(
            next_token(Some("t1"), Some("t2".to_owned())).as_deref(),
            Some("t2")
        );
        assert_eq!(next_token(Some("t1"), Some("t1".to_owned())), None);
        assert_eq!(next_token(Some("t1"), None), None);
    }

    #[async_test]
    async fn test_sender_name_page_or_id() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let bob = user_id!("@bob:localhost");
        let member = EventFactory::new()
            .room(room_id)
            .member(bob)
            .display_name("Bob")
            .into_raw();

        let mut names = SenderNames::default();
        names.learn(&[member]);
        assert_eq!(names.name(&room, bob).await, "Bob");
        let carol = user_id!("@carol:localhost");
        assert_eq!(names.name(&room, carol).await, "@carol:localhost");
    }

    #[async_test]
    async fn test_page_senders_same_name_differ() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id).await;
        let f = EventFactory::new().room(room_id);
        let (a, b) = (user_id!("@alice:localhost"), user_id!("@dave:localhost"));
        let mut names = SenderNames::default();
        names.learn(&[
            f.member(a).display_name("Alice").into_raw(),
            f.member(b).display_name("Alice").into_raw(),
        ]);
        assert_eq!(names.name(&room, a).await, "Alice (@alice:localhost)");
        assert_eq!(names.name(&room, b).await, "Alice (@dave:localhost)");
    }

    #[async_test]
    async fn test_stored_members_same_name_differ() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let f = EventFactory::new().room(room_id);
        let (a, b) = (user_id!("@alice:localhost"), user_id!("@dave:localhost"));
        let room = server
            .sync_room(
                &client,
                matrix_sdk_test::JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.member(a).display_name("Alice"))
                    .add_state_event(f.member(b).display_name("Alice")),
            )
            .await;
        let mut names = SenderNames::default();
        assert_eq!(names.name(&room, a).await, "Alice (@alice:localhost)");
        assert_eq!(names.name(&room, b).await, "Alice (@dave:localhost)");
    }
}
