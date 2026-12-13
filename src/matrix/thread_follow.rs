//! Follow a thread (MSC4306) with the SDK's `Room::subscribe_thread` and `unsubscribe_thread`.
//! They work without `ThreadingSupport::Enabled { with_subscriptions: true }`, which stays off.

use matrix_sdk::ruma::api::{FeatureFlag, SupportedVersions};
use matrix_sdk::ruma::{EventId, OwnedEventId};
use matrix_sdk::{Client, Room};

use super::support::{self, Endpoint, Verdict};

pub(super) const FEATURE: &str = "org.matrix.msc4306";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FollowError {
    Unsupported,
    Failed,
}

from_panicked!(FollowError, |_| Self::Failed);

fn offers_thread_follow(supported: &SupportedVersions) -> bool {
    supported.features.contains(&FeatureFlag::from(FEATURE))
}

// False if it once said `M_UNRECOGNIZED`, or if `/versions` fails.
async fn thread_follow_offered(client: &Client) -> bool {
    if support::not_served(client.homeserver().as_ref(), Endpoint::ThreadSubscription) {
        return false;
    }
    client
        .supported_versions()
        .await
        .is_ok_and(|supported| offers_thread_follow(&supported))
}

pub(crate) async fn is_following(room: &Room, thread_root: &EventId) -> Result<bool, FollowError> {
    let client = room.client();
    if !thread_follow_offered(&client).await {
        return Err(FollowError::Unsupported);
    }
    // A thread with no subscription answers 404, which the SDK reads as none.
    match room.fetch_thread_subscription(thread_root.to_owned()).await {
        Ok(subscription) => Ok(subscription.is_some()),
        Err(error) => Err(failure(&client, &error)),
    }
}

/// Following by hand turns an automatic subscription into a manual one.
pub(crate) async fn set_following(
    room: &Room,
    thread_root: OwnedEventId,
    follow: bool,
) -> Result<(), FollowError> {
    let client = room.client();
    if !thread_follow_offered(&client).await {
        return Err(FollowError::Unsupported);
    }
    let result = if follow {
        room.subscribe_thread(thread_root, None).await
    } else {
        room.unsubscribe_thread(thread_root).await
    };
    result.map_err(|error| failure(&client, &error))
}

// `M_UNRECOGNIZED` means no route, and that answer is kept for six hours.
fn failure(client: &Client, error: &matrix_sdk::Error) -> FollowError {
    if let matrix_sdk::Error::Http(http) = error {
        if support::is_unrecognized(http) {
            support::record(
                client.homeserver().as_ref(),
                Endpoint::ThreadSubscription,
                Verdict::NotServed,
            );
            return FollowError::Unsupported;
        }
    }
    tracing::warn!(%error, "failed to change thread subscription");
    FollowError::Failed
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn versions(features: &[&str]) -> SupportedVersions {
        let features: BTreeMap<String, bool> = features
            .iter()
            .map(|flag| ((*flag).to_owned(), true))
            .collect();
        SupportedVersions::from_parts(&["v1.12".to_owned()], &features)
    }

    #[test]
    fn only_msc4306_flag_offers_follow() {
        assert!(offers_thread_follow(&versions(&["org.matrix.msc4306"])));
        assert!(!offers_thread_follow(&versions(&[])));
        assert!(!offers_thread_follow(&versions(&["org.matrix.msc4308"])));
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::ruma::{event_id, owned_event_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;

    use super::*;

    async fn room(server: &MatrixMockServer) -> Room {
        server.mock_room_state_encryption().plain().mount().await;
        let client = server.client_builder().no_server_versions().build().await;
        server
            .sync_joined_room(&client, room_id!("!thread:localhost"))
            .await
    }

    #[async_test]
    async fn test_no_feature_offers_no_follow() {
        let server = MatrixMockServer::new().await;
        server.mock_versions().ok().mount().await;
        let room = room(&server).await;
        server
            .mock_room_put_thread_subscription()
            .ok()
            .expect(0)
            .mount()
            .await;

        assert_eq!(
            is_following(&room, event_id!("$root")).await,
            Err(FollowError::Unsupported)
        );
        assert_eq!(
            set_following(&room, owned_event_id!("$root"), true).await,
            Err(FollowError::Unsupported),
            "no request goes out"
        );
    }

    #[async_test]
    async fn test_followed_thread_reads_as_followed() {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_thread_subscriptions()
            .ok()
            .mount()
            .await;
        let room = room(&server).await;
        server
            .mock_room_get_thread_subscription()
            .ok(false)
            .mount()
            .await;

        assert_eq!(is_following(&room, event_id!("$root")).await, Ok(true));
    }

    #[async_test]
    async fn test_unsubscribed_thread_reads_not_followed() {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_thread_subscriptions()
            .ok()
            .mount()
            .await;
        let room = room(&server).await;
        // The server answers 404 and a Matrix error for a thread with no subscription.
        server
            .mock_room_get_thread_subscription()
            .respond_with(
                wiremock::ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({"errcode": "M_NOT_FOUND", "error": "No"})),
            )
            .mount()
            .await;

        assert_eq!(is_following(&room, event_id!("$root")).await, Ok(false));
    }

    #[async_test]
    async fn test_follow_unfollow_send_requests() {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_thread_subscriptions()
            .ok()
            .mount()
            .await;
        let room = room(&server).await;
        server
            .mock_room_put_thread_subscription()
            .ok()
            .expect(1)
            .mount()
            .await;
        server
            .mock_room_delete_thread_subscription()
            .ok()
            .expect(1)
            .mount()
            .await;

        assert_eq!(
            set_following(&room, owned_event_id!("$root"), true).await,
            Ok(())
        );
        assert_eq!(
            set_following(&room, owned_event_id!("$root"), false).await,
            Ok(())
        );
    }

    #[async_test]
    async fn test_refused_follow_is_failure() {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_thread_subscriptions()
            .ok()
            .mount()
            .await;
        let room = room(&server).await;
        server
            .mock_room_put_thread_subscription()
            .respond_with(
                wiremock::ResponseTemplate::new(403)
                    .set_body_json(serde_json::json!({"errcode": "M_FORBIDDEN", "error": "No"})),
            )
            .mount()
            .await;

        assert_eq!(
            set_following(&room, owned_event_id!("$root"), true).await,
            Err(FollowError::Failed)
        );
        assert!(
            !support::not_served(
                room.client().homeserver().as_ref(),
                Endpoint::ThreadSubscription
            ),
            "route not marked missing"
        );
    }

    #[async_test]
    async fn test_missing_route_not_asked_again() {
        let server = MatrixMockServer::new().await;
        server
            .mock_versions()
            .with_thread_subscriptions()
            .ok()
            .mount()
            .await;
        let room = room(&server).await;
        server
            .mock_room_put_thread_subscription()
            .error_unrecognized()
            .expect(1)
            .mount()
            .await;

        assert_eq!(
            set_following(&room, owned_event_id!("$root"), true).await,
            Err(FollowError::Unsupported)
        );
        // The second call asks nothing: the mock takes one request.
        assert_eq!(
            set_following(&room, owned_event_id!("$root"), true).await,
            Err(FollowError::Unsupported)
        );
    }
}
