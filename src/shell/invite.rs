//! Answers an invite from the invite dialog, the buddy list or the Requests window.
//! What happens after a join or decline is the same for all three.

use matrix_sdk::Room;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    /// `stamp` identifies the open that this click started.
    Join {
        stamp: u64,
    },
    Decline,
}

impl Reply {
    /// A join starts a new open and any pending search-hit lookup goes stale at once. The room
    /// opens only if this click is still the latest.
    pub(crate) fn of_click(accept: bool) -> Self {
        if accept {
            Self::Join {
                stamp: crate::support::generation::start_open(),
            }
        } else {
            Self::Decline
        }
    }

    fn accepts(self) -> bool {
        matches!(self, Self::Join { .. })
    }
}

/// After a join the room opens. After either reply, every buddy list drops the invites that
/// the homeserver dropped. Call it on the main context only.
pub(crate) async fn respond(room: Room, reply: Reply) -> Result<(), String> {
    let room_id = room.room_id().to_owned();
    crate::support::runtime::spawn_tokio_try(write(room, reply.accepts())).await?;
    crate::models::refilter_dropped_invites();
    if let Reply::Join { stamp } = reply {
        crate::application::open_room_when_done(room_id.as_str(), stamp);
    }
    Ok(())
}

// Any `Err` is already logged.
async fn write(room: Room, accept: bool) -> Result<(), String> {
    let result = if accept {
        crate::matrix::join_room(&room).await
    } else {
        crate::matrix::leave_room(&room).await
    };
    result.map_err(|error| {
        tracing::warn!(%error, accept, "failed to answer invite");
        error.to_string()
    })
}

pub(crate) fn failure(accept: bool) -> String {
    if accept {
        gettextrs::gettext("Couldn't join the room")
    } else {
        gettextrs::gettext("Couldn't decline the invite")
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;

    use super::Reply;

    #[test]
    fn join_click_starts_open() {
        let before = crate::support::generation::start_open();
        assert_eq!(Reply::of_click(false), Reply::Decline);
        assert!(crate::support::generation::is_latest_open(before));
        let Reply::Join { stamp } = Reply::of_click(true) else {
            panic!("expected a join");
        };
        assert!(!crate::support::generation::is_latest_open(before));
        assert!(crate::support::generation::is_latest_open(stamp));
    }

    #[async_test]
    async fn test_refused_join_is_error() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!inv:localhost"),
        )
        .await;
        assert!(super::write(room, true).await.is_err());
        assert_ne!(super::failure(true), super::failure(false));
    }
}
