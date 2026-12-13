//! One avatar lookup per sender, shared by that sender's rows that bind together. Opening a room
//! reads each member once.

use std::time::Duration;

use futures_util::future::FutureExt;
use gtk::gdk;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use super::{decode_avatar, member_avatar_synced_outcome, Deferral, ImageFetch};
use crate::support::session_scope::LocalScoped;
use crate::support::ttl::SharedCache;

#[derive(Debug, Clone)]
pub(crate) enum SenderAvatar {
    Loaded(gdk::Paintable),
    Deferred(Deferral),
    /// No avatar, or one that doesn't decode.
    Absent,
}

impl SenderAvatar {
    pub(crate) fn spends_attempt(&self) -> bool {
        !matches!(self, Self::Deferred(deferral) if !deferral.asked)
    }
}

type Lookup = crate::support::ttl::Lookup<SenderAvatar>;

// A loaded avatar is reused this long. A changed avatar shows in rows that bind after it.
const FRESH_FOR: Duration = Duration::from_secs(30);

thread_local! {
    // Keyed by room and member rather than account. Ending the session clears them.
    static LOOKUPS: LocalScoped<SharedCache<(String, String), SenderAvatar>> =
        const { LocalScoped::new(|| SharedCache::new(FRESH_FOR)) };
}

/// Only a loaded avatar is kept. Deferrals and missing avatars follow each row's retry rules.
pub(crate) fn sender_avatar(room: &Room, user_id: &OwnedUserId) -> Lookup {
    let key = (room.room_id().to_string(), user_id.to_string());
    let (room, user_id) = (room.clone(), user_id.clone());
    SharedCache::start(
        &LOOKUPS,
        key,
        |avatar| matches!(avatar, SenderAvatar::Loaded(_)),
        move || {
            async move {
                let outcome = crate::support::runtime::spawn_tokio(async move {
                    member_avatar_synced_outcome(&room, &user_id).await
                })
                .await
                .unwrap_or(ImageFetch::Failed);
                match outcome {
                    ImageFetch::Loaded(bytes) => decode_avatar(bytes)
                        .await
                        .map_or(SenderAvatar::Absent, SenderAvatar::Loaded),
                    ImageFetch::Deferred(deferral) => SenderAvatar::Deferred(deferral),
                    ImageFetch::Failed => SenderAvatar::Absent,
                }
            }
            .boxed_local()
        },
    )
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;

    use super::{sender_avatar, SenderAvatar, LOOKUPS};
    use crate::support::session_scope::LocalScopedKey;

    #[tokio::test]
    async fn session_end_drops_sender_avatars() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!gone:localhost")).await;
        let ana = user_id!("@alice:localhost").to_owned();
        let lookup = sender_avatar(&room, &ana);
        assert!(lookup.ptr_eq(&sender_avatar(&room, &ana)));
        crate::support::session_scope::end();
        assert!(
            !lookup.ptr_eq(&sender_avatar(&room, &ana)),
            "new account, new lookup"
        );
    }

    #[tokio::test]
    async fn lookup_shared_and_misses_dropped() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!avatar:localhost")).await;
        let ana = user_id!("@alice:localhost").to_owned();
        let bob = user_id!("@bob:localhost").to_owned();

        let lookup = sender_avatar(&room, &ana);
        assert!(
            lookup.ptr_eq(&sender_avatar(&room, &ana)),
            "one lookup per sender"
        );
        assert!(
            !lookup.ptr_eq(&sender_avatar(&room, &bob)),
            "other sender, new lookup"
        );

        let avatar = lookup.await;
        assert!(
            !matches!(avatar, SenderAvatar::Loaded(_)),
            "no member, no picture"
        );
        let kept = LOOKUPS.with_borrow(|lookups| {
            lookups.contains(&("!avatar:localhost".to_owned(), ana.to_string()))
        });
        assert!(!kept, "miss not kept");
    }

    #[tokio::test]
    async fn newer_lookup_survives_older_miss() {
        let server = MatrixMockServer::new().await;
        let room =
            crate::test_support::mock_joined_room(&server, room_id!("!newer:localhost")).await;
        let ana = user_id!("@alice:localhost").to_owned();
        let key = ("!newer:localhost".to_owned(), ana.to_string());

        let old = sender_avatar(&room, &ana);
        let newer = sender_avatar(&room, &user_id!("@bob:localhost").to_owned());
        LOOKUPS.with_borrow_mut(|lookups| lookups.put(key.clone(), newer));

        let _ = old.await;
        let kept = LOOKUPS.with_borrow(|lookups| lookups.contains(&key));
        assert!(kept, "the newer lookup stays");
    }
}
