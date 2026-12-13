//! Finds the joined rooms where the user's own member event has a name or avatar that differs from
//! the account profile, for the Account page.

use matrix_sdk::ruma::{MxcUri, OwnedMxcUri, OwnedRoomId};
use matrix_sdk::Client;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RoomProfile {
    pub room_id: OwnedRoomId,
    pub room_name: String,
    /// The user's name in the room, if it differs from the account name.
    pub name: Option<String>,
    /// The user's avatar in the room, if it differs from the account avatar.
    pub avatar_mxc: Option<OwnedMxcUri>,
}

/// A failed account part (`Err`) finds no difference, or every room would look like its own.
pub(crate) fn differences<E>(
    member_name: Option<&str>,
    member_avatar_url: Option<&MxcUri>,
    account_name: Result<Option<&str>, E>,
    account_avatar_url: Result<Option<&MxcUri>, E>,
) -> (Option<String>, Option<OwnedMxcUri>) {
    let name = account_name
        .ok()
        .and_then(|account| member_name.filter(|name| Some(*name) != account))
        .map(ToOwned::to_owned);
    let avatar_mxc = account_avatar_url
        .ok()
        .and_then(|account| member_avatar_url.filter(|avatar_mxc| Some(*avatar_mxc) != account))
        .map(ToOwned::to_owned);
    (name, avatar_mxc)
}

/// Reads the account profile from the homeserver and member events from the store.
pub(crate) async fn own_room_profiles(client: &Client) -> Vec<RoomProfile> {
    let Some(me) = client.user_id().map(ToOwned::to_owned) else {
        return Vec::new();
    };
    // The error text can hold the request path, which names the user, so only the kind is logged.
    let account_name = super::account::account_name(client)
        .await
        .inspect_err(|error| {
            let error = crate::support::net::describe_sdk(error);
            tracing::warn!(%error, "failed to read account name");
        });
    let account_avatar_url = super::account::account_avatar_url(client)
        .await
        .inspect_err(|error| {
            let error = crate::support::net::describe_sdk(error);
            tracing::warn!(%error, "failed to read account picture");
        });
    let mut out = Vec::new();
    for room in client.joined_rooms() {
        let Ok(Some(member)) = room.get_member_no_sync(&me).await else {
            continue;
        };
        let (name, picture) = differences(
            member.display_name(),
            member.avatar_url(),
            account_name.as_ref().map(Option::as_deref),
            account_avatar_url.as_ref().map(Option::as_deref),
        );
        if name.is_none() && picture.is_none() {
            continue;
        }
        out.push(RoomProfile {
            room_id: room.room_id().to_owned(),
            room_name: super::room_label(&room),
            name,
            avatar_mxc: picture,
        });
    }
    out.sort_by_cached_key(|profile| profile.room_name.to_lowercase());
    out
}

/// Ticks on each own member event from sync. The list can reload after a write lands.
pub(crate) fn watch_own_member(
    client: &Client,
) -> (
    tokio::sync::mpsc::UnboundedReceiver<()>,
    matrix_sdk::event_handler::EventHandlerDropGuard,
) {
    use matrix_sdk::ruma::events::room::member::OriginalSyncRoomMemberEvent;
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    let me = client.user_id().map(ToOwned::to_owned);
    let handle = client.add_event_handler(move |event: OriginalSyncRoomMemberEvent| {
        if me.as_ref() == Some(&event.state_key) {
            let _ = tx.send(());
        }
        std::future::ready(())
    });
    (rx, client.event_handler_drop_guard(handle))
}

#[cfg(test)]
mod tests {
    use super::differences;
    use matrix_sdk::ruma::mxc_uri;

    #[test]
    fn name_or_picture_difference_counts() {
        let a = mxc_uri!("mxc://x/a");
        let b = mxc_uri!("mxc://x/b");
        let both = differences(
            Some("Nick"),
            Some(b),
            Ok::<_, ()>(Some("Ana")),
            Ok::<_, ()>(Some(a)),
        );
        assert_eq!(both, (Some("Nick".to_owned()), Some(b.to_owned())));
        let same = differences(
            Some("Ana"),
            Some(a),
            Ok::<_, ()>(Some("Ana")),
            Ok::<_, ()>(Some(a)),
        );
        assert_eq!(same, (None, None));
        let no_account = differences(Some("Nick"), Some(b), Ok::<_, ()>(None), Ok::<_, ()>(None));
        assert_eq!(no_account, (Some("Nick".to_owned()), Some(b.to_owned())));
    }

    #[test]
    fn failed_avatar_read_skips_only_avatar() {
        let a = mxc_uri!("mxc://x/a");
        let b = mxc_uri!("mxc://x/b");
        // The name check still runs where only the avatar read failed.
        assert_eq!(
            differences(Some("Nick"), Some(b), Ok::<_, ()>(Some("Ana")), Err(())),
            (Some("Nick".to_owned()), None)
        );
        assert_eq!(
            differences(Some("Nick"), Some(b), Err(()), Ok::<_, ()>(Some(a))),
            (None, Some(b.to_owned()))
        );
    }

    #[test]
    fn nameless_member_has_no_differences() {
        let a = mxc_uri!("mxc://x/a");
        assert_eq!(
            differences(None, None, Ok::<_, ()>(Some("Ana")), Ok::<_, ()>(Some(a))),
            (None, None)
        );
    }

    #[matrix_sdk_test::async_test]
    async fn test_only_own_event_wakes_watch() {
        use matrix_sdk::ruma::{room_id, user_id};
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use matrix_sdk_test::event_factory::EventFactory;
        use matrix_sdk_test::JoinedRoomBuilder;

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let me = client.user_id().expect("signed in").to_owned();
        let id = room_id!("!room:localhost");
        let f = EventFactory::new().room(id);
        let (mut changes, _guard) = super::watch_own_member(&client);

        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id)
                    .add_timeline_event(f.member(user_id!("@other:localhost")).display_name("B")),
            )
            .await;
        assert!(changes.try_recv().is_err(), "other member");

        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id).add_timeline_event(f.member(&me).display_name("Nick")),
            )
            .await;
        assert!(changes.try_recv().is_ok(), "own event wakes");
    }
}
