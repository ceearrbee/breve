//! Layout of a message notification: title and body line, with process-wide switches for the parts.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use matrix_sdk::ruma::events::room::message::MessageType;

pub(crate) static SHOW_ROOM: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(true)));
pub(crate) static SHOW_SPACE: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(true)));
pub(crate) static SHOW_SENDER_AVATAR: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(true)));

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    pub room: bool,
    pub space: bool,
    pub show_sender_avatar: bool,
}

impl Layout {
    pub(crate) fn current() -> Self {
        Self {
            room: SHOW_ROOM.load(Ordering::Relaxed),
            space: SHOW_SPACE.load(Ordering::Relaxed),
            show_sender_avatar: SHOW_SENDER_AVATAR.load(Ordering::Relaxed),
        }
    }
}

/// A DM takes the user's name. A group takes "Room · Space", or the sender when the room name is
/// off. A group body keeps its sender lead either way: a bubble stacks lines from several senders
/// under one title.
pub(crate) fn title(
    room: &str,
    space: Option<&str>,
    sender: &str,
    is_dm: bool,
    layout: Layout,
) -> String {
    if is_dm {
        return room.to_owned();
    }
    if !layout.room {
        return sender.to_owned();
    }
    match space.filter(|space| layout.space && !space.is_empty() && *space != room) {
        Some(space) => format!("{room} · {space}"),
        None => room.to_owned(),
    }
}

/// For notices about the room itself (invite, call, removal). The room name and avatar show
/// whatever the room switch says.
pub(crate) fn about_the_room(layout: Layout) -> Layout {
    Layout {
        room: true,
        ..layout
    }
}

/// The room avatar shows with the room name. A DM's fallback, the other user's avatar, is a sender
/// avatar and follows that switch.
pub(crate) fn is_showing_room_avatar(is_dm: bool, room_has_avatar: bool, layout: Layout) -> bool {
    if is_dm {
        room_has_avatar || layout.show_sender_avatar
    } else {
        layout.room
    }
}

/// Kind, then the caption if the sender wrote one. `None` for a message with text of its own.
pub(crate) fn media_line(msgtype: &MessageType) -> Option<String> {
    let (kind, caption) = match msgtype {
        MessageType::Image(content) => (gettextrs::gettext("Sent a picture"), content.caption()),
        MessageType::Video(content) => (gettextrs::gettext("Sent a video"), content.caption()),
        MessageType::Audio(content) => (gettextrs::gettext("Sent a sound"), content.caption()),
        MessageType::File(content) => (gettextrs::gettext("Sent a file"), content.caption()),
        MessageType::Location(_) => (gettextrs::gettext("Shared a location"), None),
        _ => return None,
    };
    let caption = caption.map(str::trim).filter(|caption| !caption.is_empty());
    Some(match caption {
        Some(caption) => format!("{kind}: {caption}"),
        None => kind,
    })
}

/// The line for an event with no text (sticker, poll, undecryptable message). Any other event says
/// only that a message came.
pub(crate) fn stand_in(event: Option<&serde_json::Value>) -> String {
    event
        .and_then(crate::domain::directory::peek_lines::line_of)
        .filter(|line| line.stands_in)
        .map_or_else(|| gettextrs::gettext("New message"), |line| line.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::message::{
        FileMessageEventContent, ImageMessageEventContent, TextMessageEventContent,
    };
    use matrix_sdk::ruma::mxc_uri;
    use serde_json::json;

    const ALL: Layout = Layout {
        room: true,
        space: true,
        show_sender_avatar: true,
    };

    #[test]
    fn group_title_names_room_space() {
        assert_eq!(
            title("Design", Some("Studio"), "Ana", false, ALL),
            "Design · Studio"
        );
        assert_eq!(title("Design", None, "Ana", false, ALL), "Design");
        assert_eq!(title("Design", Some(""), "Ana", false, ALL), "Design");
        assert_eq!(title("Studio", Some("Studio"), "Ana", false, ALL), "Studio");
        let no_space = Layout {
            space: false,
            ..ALL
        };
        assert_eq!(
            title("Design", Some("Studio"), "Ana", false, no_space),
            "Design"
        );
    }

    #[test]
    fn room_off_title_is_sender() {
        let no_room = Layout { room: false, ..ALL };
        assert_eq!(
            title("Design", Some("Studio"), "Ana", false, no_room),
            "Ana"
        );
    }

    #[test]
    fn each_picture_follows_its_switch() {
        let no_room = Layout { room: false, ..ALL };
        let no_sender = Layout {
            show_sender_avatar: false,
            ..ALL
        };
        assert!(is_showing_room_avatar(false, true, ALL));
        assert!(!is_showing_room_avatar(false, true, no_room));
        // A DM with no avatar of its own falls back to the other user's.
        assert!(is_showing_room_avatar(true, false, ALL));
        assert!(!is_showing_room_avatar(true, false, no_sender));
        assert!(is_showing_room_avatar(true, true, no_sender));
        assert!(is_showing_room_avatar(true, true, no_room));
    }

    #[test]
    fn room_notice_always_names_room() {
        let no_room = about_the_room(Layout { room: false, ..ALL });
        assert_eq!(
            title("Design", Some("Studio"), "Design", false, no_room),
            "Design · Studio"
        );
        assert!(is_showing_room_avatar(false, true, no_room));
        let no_sender = about_the_room(Layout {
            show_sender_avatar: false,
            ..ALL
        });
        assert!(!is_showing_room_avatar(true, false, no_sender));
        let no_space = about_the_room(Layout {
            space: false,
            ..ALL
        });
        assert_eq!(
            title("Design", Some("Studio"), "Design", false, no_space),
            "Design"
        );
    }

    #[test]
    fn direct_message_title_is_person() {
        assert_eq!(title("Ana", Some("Studio"), "Ana", true, ALL), "Ana");
        let no_room = Layout { room: false, ..ALL };
        assert_eq!(title("Ana", None, "Ana", true, no_room), "Ana");
    }

    #[test]
    fn media_line_names_kind_caption() {
        let plain = ImageMessageEventContent::plain(
            "IMG_2041.jpg".into(),
            mxc_uri!("mxc://x.org/a").into(),
        );
        assert_eq!(
            media_line(&MessageType::Image(plain.clone())).as_deref(),
            Some("Sent a picture")
        );
        let mut captioned = plain;
        captioned.filename = Some("IMG_2041.jpg".into());
        captioned.body = "The view from the top".into();
        assert_eq!(
            media_line(&MessageType::Image(captioned)).as_deref(),
            Some("Sent a picture: The view from the top")
        );
        let file =
            FileMessageEventContent::plain("notes.pdf".into(), mxc_uri!("mxc://x.org/f").into());
        assert_eq!(
            media_line(&MessageType::File(file)).as_deref(),
            Some("Sent a file")
        );
        let text = MessageType::Text(TextMessageEventContent::plain("hi"));
        assert_eq!(media_line(&text), None);
    }

    #[test]
    fn textless_event_gets_stand_in() {
        let event = |kind: &str, content: serde_json::Value| json!({"type": kind, "sender": "@alice:example.org", "event_id": "$e", "content": content});
        assert_eq!(
            stand_in(Some(&event(
                "m.sticker",
                json!({"body": "cat", "url": "mxc://x/s"})
            ))),
            "Sent a sticker"
        );
        assert_eq!(
            stand_in(Some(&event(
                "m.room.encrypted",
                json!({"algorithm": "m.megolm.v1.aes-sha2"})
            ))),
            "An encrypted message"
        );
        assert_eq!(
            stand_in(Some(&event("m.poll.start", json!({"m.text": "x"})))),
            "Started a poll"
        );
        // A text message is not a stand-in, and no event says only that a message came.
        assert_eq!(
            stand_in(Some(&event(
                "m.room.message",
                json!({"msgtype": "m.text", "body": "hi"})
            ))),
            "New message"
        );
        assert_eq!(stand_in(None), "New message");
    }
}
