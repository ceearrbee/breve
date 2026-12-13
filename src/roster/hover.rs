//! Hover card of a room for the buddy-list row and the Home card, plus pure helpers for its lines.

use gtk::prelude::*;

use crate::models::RoomObject;

// The user's note about the DM partner. `None` for a group room, an unresolved partner, or
// no note.
fn direct_note(room: &RoomObject) -> Option<String> {
    if !room.is_direct() {
        return None;
    }
    let user_id = room.direct_user_id();
    if user_id.is_empty() {
        return None;
    }
    crate::contacts::note(&user_id)
}

// Longer than the motion events of one tooltip, short enough that a later hover shows
// current data.
const CARD_FRESH_FOR: std::time::Duration = std::time::Duration::from_secs(2);

fn card_is_fresh(
    cached_room_id: &str,
    built: std::time::Instant,
    room_id: &str,
    now: std::time::Instant,
) -> bool {
    cached_room_id == room_id && now.duration_since(built) < CARD_FRESH_FOR
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Card {
    Room,
    Message,
}

/// `Message` when `(x, y)` is in the `bounds` of the preview line, else `Room`.
/// A keyboard tooltip has no position. It gets `Room`.
pub(crate) fn card_for_point(
    bounds: Option<gtk::graphene::Rect>,
    x: f64,
    y: f64,
    keyboard: bool,
) -> Card {
    #[expect(clippy::cast_possible_truncation)]
    let point = gtk::graphene::Point::new(x as f32, y as f32);
    match bounds {
        Some(bounds) if !keyboard && bounds.contains_point(&point) => Card::Message,
        _ => Card::Room,
    }
}

pub(crate) type CardCache =
    std::cell::RefCell<Option<(String, Card, std::time::Instant, gtk::Widget)>>;

/// Reuses `cache` while it is fresh and for the same room and card. GTK emits
/// `query-tooltip` on each motion while a tooltip shows.
pub(crate) fn cached_card(cache: &CardCache, room: &RoomObject, want: Card) -> gtk::Widget {
    let room_id = room.room_id();
    let now = std::time::Instant::now();
    if let Some((cached_id, cached_card, built, card)) = cache.borrow().as_ref() {
        if *cached_card == want && card_is_fresh(cached_id, *built, &room_id, now) {
            return card.clone();
        }
    }
    // With no message to show, the room card is shown.
    let card = match want {
        Card::Message => super::hover_message::message_hover_card(room),
        Card::Room => None,
    }
    .unwrap_or_else(|| room_hover_card(room));
    cache.replace(Some((room_id, want, now, card.clone())));
    card
}

fn room_call_line(room: &RoomObject) -> Option<gtk::Label> {
    let in_call = room.call_count();
    (in_call > 0).then(|| {
        gtk::Label::builder()
            .label(crate::domain::call_notice::mark_description(in_call))
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(34)
            .css_classes(["caption", "partner-status"])
            .build()
    })
}

pub(crate) fn room_hover_card(room: &RoomObject) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    card.set_margin_top(6);
    card.set_margin_bottom(6);
    card.set_margin_start(6);
    card.set_margin_end(6);

    let avatar = adw::Avatar::new(44, Some(&room.display_name()), true);
    avatar.set_custom_image(room.avatar().as_ref());
    avatar.set_valign(gtk::Align::Start);
    card.append(&avatar);

    let column = gtk::Box::new(gtk::Orientation::Vertical, 1);
    let name = gtk::Label::builder()
        .label(room.display_name())
        .xalign(0.0)
        .wrap(true)
        .css_classes(["heading"])
        .build();
    column.append(&name);

    let sdk_room = room.room();
    let subtitle = if room.is_direct() {
        sdk_room
            .as_ref()
            .and_then(crate::matrix::dm_partner)
            .map(|id| id.to_string())
    } else {
        sdk_room
            .as_ref()
            .map(|r| crate::domain::counts::members(r.active_members_count()))
    };
    if let Some(subtitle) = subtitle.filter(|s| !s.is_empty()) {
        column.append(
            &gtk::Label::builder()
                .label(subtitle)
                .xalign(0.0)
                .css_classes(["dimmed", "caption"])
                .build(),
        );
    }

    // The status comes from the room summary. The card sends no request.
    let partner_status = room.partner_status();
    if room.is_direct() && !partner_status.is_empty() {
        column.append(
            &gtk::Label::builder()
                .label(partner_status)
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(34)
                .lines(2)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["caption", "partner-status"])
                .build(),
        );
    }

    // `m.call` also comes from the room summary, and Breve doesn't publish call state.
    let partner_call = room.partner_call();
    if room.is_direct() && !partner_call.is_empty() {
        column.append(
            &gtk::Label::builder()
                .label(partner_call)
                .xalign(0.0)
                .css_classes(["caption", "partner-status"])
                .build(),
        );
    }

    if let Some(line) = room_call_line(room) {
        column.append(&line);
    }

    if let Some(note) = direct_note(room) {
        column.append(
            &gtk::Label::builder()
                .label(note)
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(34)
                .lines(4)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["caption"])
                .build(),
        );
    }

    if let Some(topic) = sdk_room
        .and_then(|r| r.topic())
        .filter(|t| !t.trim().is_empty())
    {
        column.append(
            &gtk::Label::builder()
                .label(crate::models::topic_to_pango_unlinked(&topic))
                .use_markup(true)
                .xalign(0.0)
                .wrap(true)
                .max_width_chars(34)
                .lines(4)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dimmed", "caption"])
                .build(),
        );
    }

    card.append(&column);
    card.upcast()
}

#[cfg(test)]
mod tests {
    use super::{card_for_point, direct_note, Card};

    #[test]
    fn only_dm_card_carries_note() {
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_is_direct(true);
        room.set_direct_user_id("@alice:example.org");
        assert_eq!(direct_note(&room), None);

        assert!(crate::contacts::set_card(
            "@alice:example.org",
            "",
            "Met at work",
            None
        ));
        assert_eq!(direct_note(&room).as_deref(), Some("Met at work"));

        room.set_is_direct(false);
        assert_eq!(direct_note(&room), None);

        // A direct message whose partner the SDK has not resolved yet.
        room.set_is_direct(true);
        room.set_direct_user_id("");
        assert_eq!(direct_note(&room), None);
    }

    #[test]
    fn preview_line_hover_picks_message() {
        let line = gtk::graphene::Rect::new(48.0, 20.0, 200.0, 16.0);
        assert_eq!(
            card_for_point(Some(line), 100.0, 28.0, false),
            Card::Message
        );
        assert_eq!(card_for_point(Some(line), 100.0, 8.0, false), Card::Room);
        assert_eq!(card_for_point(Some(line), 100.0, 44.0, false), Card::Room);
        assert_eq!(card_for_point(Some(line), 20.0, 28.0, false), Card::Room);
        assert_eq!(card_for_point(Some(line), 100.0, 28.0, true), Card::Room);
        // No preview line at all (a resting row shows a stamp instead).
        assert_eq!(card_for_point(None, 100.0, 28.0, false), Card::Room);
    }

    #[test]
    fn fresh_card_reused_same_room() {
        use super::{card_is_fresh, CARD_FRESH_FOR};
        use std::time::Instant;

        let built = Instant::now();
        assert!(card_is_fresh(
            "!a:example.org",
            built,
            "!a:example.org",
            built
        ));
        assert!(!card_is_fresh(
            "!a:example.org",
            built,
            "!b:example.org",
            built
        ));
        // A later hover rebuilds. The member count stays current.
        assert!(!card_is_fresh(
            "!a:example.org",
            built,
            "!a:example.org",
            built + CARD_FRESH_FOR
        ));
    }
}
