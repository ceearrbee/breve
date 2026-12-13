//! Sets a room's notification mode and priority tags. If the homeserver refuses the change,
//! the control reverts to the room's current value.

use gtk::prelude::*;
use matrix_sdk::Room;

use crate::matrix::NotifMode;

/// Setting one tag clears the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tag {
    Favourite,
    LowPriority,
}

/// `(favorite, low priority)`.
pub(crate) type Tags = (bool, bool);

pub(crate) fn tags_after(tags: Tags, tag: Tag, on: bool) -> Tags {
    match (tag, on) {
        (Tag::Favourite, true) => (true, false),
        (Tag::Favourite, false) => (false, tags.1),
        (Tag::LowPriority, true) => (false, true),
        (Tag::LowPriority, false) => (tags.0, false),
    }
}

/// On failure, a toast appears near `near` and `revert` gets the mode the room still has.
pub(crate) fn set_notif<W: IsA<gtk::Widget>>(
    near: &W,
    room: Room,
    mode: NotifMode,
    revert: impl FnOnce(&W, NotifMode) + 'static,
) {
    let reread = Room::clone(&room);
    crate::support::widgets::on_tokio(
        near,
        async move {
            let error = crate::matrix::set_room_notif(&room, mode).await.err()?;
            tracing::warn!(%error, "failed to change notification mode");
            Some(crate::matrix::room_notif_mode(&room).await)
        },
        move |near, held| {
            let Ok(held) = held else {
                // The write's outcome is unknown and the control shows what the room has.
                crate::support::widgets::on_tokio_ok(
                    near,
                    async move { crate::matrix::room_notif_mode(&reread).await },
                    revert,
                );
                return;
            };
            if let Some(held) = held {
                crate::support::widgets::toast_near(
                    near,
                    &gettextrs::gettext("Couldn't change the notification setting"),
                );
                revert(near, held);
            }
        },
    );
}

/// On failure, a toast appears near `near` and `revert` gets the tags the room still has.
pub(crate) fn set_tag<W: IsA<gtk::Widget>>(
    near: &W,
    room: Room,
    tag: Tag,
    on: bool,
    revert: impl FnOnce(&W, Tags) + 'static,
) {
    let reread = Room::clone(&room);
    crate::support::widgets::on_tokio(near, write_tag(room, tag, on), move |near, held| {
        let Ok(held) = held else {
            // The write's outcome is unknown and the control shows what the room has.
            revert(near, (reread.is_favourite(), reread.is_low_priority()));
            return;
        };
        if let Some(held) = held {
            crate::support::widgets::toast_near(
                near,
                &gettextrs::gettext("Couldn't make the change"),
            );
            revert(near, held);
        }
    });
}

// `None` if the write succeeded, otherwise the tags the room has.
async fn write_tag(room: Room, tag: Tag, on: bool) -> Option<Tags> {
    let result = match tag {
        Tag::Favourite => crate::matrix::set_favourite(&room, on).await,
        Tag::LowPriority => crate::matrix::set_low_priority(&room, on).await,
    };
    let error = result.err()?;
    tracing::warn!(%error, "failed to change room tag");
    Some((room.is_favourite(), room.is_low_priority()))
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    #[test]
    fn turning_tag_on_clears_other() {
        use super::{tags_after, Tag};
        assert_eq!(
            tags_after((false, true), Tag::Favourite, true),
            (true, false)
        );
        assert_eq!(
            tags_after((true, false), Tag::LowPriority, true),
            (false, true)
        );
        assert_eq!(
            tags_after((true, false), Tag::Favourite, false),
            (false, false)
        );
        assert_eq!(
            tags_after((false, true), Tag::LowPriority, false),
            (false, false)
        );
        assert_eq!(
            tags_after((false, false), Tag::Favourite, false),
            (false, false)
        );
    }

    #[async_test]
    async fn test_refused_tag_returns_room_tags() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!tag:localhost"),
        )
        .await;
        Mock::given(method("PUT"))
            .and(path_regex(r"/tags/m\.favourite"))
            .respond_with(ResponseTemplate::new(500))
            .mount(server.server())
            .await;
        assert_eq!(
            super::write_tag(room.clone(), super::Tag::Favourite, true).await,
            Some((false, false))
        );
        Mock::given(method("PUT"))
            .and(path_regex(r"/tags/m\.lowpriority"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .mount(server.server())
            .await;
        assert_eq!(
            super::write_tag(room, super::Tag::LowPriority, true).await,
            None
        );
    }
}
