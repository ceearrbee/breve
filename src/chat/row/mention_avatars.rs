//! Avatar beside each mention in a row's body. The label reserves space with a Pango shape before
//! the name, and on each allocation a pooled avatar is placed over it and follows rewraps.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, pango};

use super::ChatRow;
use crate::models::MentionAvatar;

const PAD: i32 = 1;

pub(crate) fn mention_avatar_size(line: i32) -> i32 {
    (line * 9 / 10).max(12)
}

/// `room` is the `(x, y, height)` rectangle in pixels that Pango reports for the shape.
pub(crate) fn avatar_rect(room: (i32, i32, i32), mention_avatar: i32) -> (i32, i32) {
    let (x, y, height) = room;
    (x + PAD, y + (height - mention_avatar) / 2)
}

impl super::imp::ChatRow {
    pub(super) fn setup_mention_avatars(&self, obj: &ChatRow) {
        self.content_overlay
            .connect_get_child_position(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                None,
                move |overlay, child| obj.avatar_rectangle(overlay, child)
            ));
    }
}

impl ChatRow {
    /// No-op for a row that had no avatars and has none now.
    pub(super) fn place_mention_avatars(&self, mention_avatars: Vec<MentionAvatar>) {
        let imp = self.imp();
        if mention_avatars.is_empty() && imp.mention_avatars.borrow().is_empty() {
            return;
        }
        let label = &imp.body_label;
        let (ascent, descent) = line_metrics(&label.get());
        let mention_avatar = mention_avatar_size((ascent + descent) / pango::SCALE);
        if mention_avatars.is_empty() {
            label.set_attributes(None);
        } else {
            let room = pango::Rectangle::new(
                0,
                -ascent,
                (mention_avatar + 2 * PAD) * pango::SCALE,
                ascent + descent,
            );
            let attributes = pango::AttrList::new();
            for mark in &mention_avatars {
                let mut shape = pango::AttrShape::new(&room, &room);
                shape.set_start_index(mark.index);
                shape.set_end_index(mark.index + u32::try_from('\u{202F}'.len_utf8()).unwrap_or(3));
                attributes.insert(shape);
            }
            label.set_attributes(Some(&attributes));
        }
        self.fill_avatar_pool(&mention_avatars, mention_avatar);
        imp.mention_avatars.replace(mention_avatars);
        imp.content_overlay.queue_allocate();
    }

    fn fill_avatar_pool(&self, mention_avatars: &[MentionAvatar], size: i32) {
        let imp = self.imp();
        let missing = mention_avatars
            .len()
            .saturating_sub(imp.avatar_pool.borrow().len());
        for _ in 0..missing {
            let avatar = pooled_avatar(size);
            imp.content_overlay.add_overlay(&avatar);
            imp.avatar_pool.borrow_mut().push(avatar);
        }
        let pool = imp.avatar_pool.borrow().clone();
        let room = imp.room.borrow().clone();
        for (at, avatar) in pool.iter().enumerate() {
            let Some(mention_avatar) = mention_avatars.get(at) else {
                avatar.set_visible(false);
                continue;
            };
            avatar.set_size(size);
            avatar.set_visible(true);
            show_mention_avatar(avatar, &mention_avatar.user_id, room.clone());
        }
    }

    // Over the space the avatar's shape reserves in the body label; `None` for other children.
    fn avatar_rectangle(
        &self,
        overlay: &gtk::Overlay,
        child: &gtk::Widget,
    ) -> Option<gdk::Rectangle> {
        let imp = self.imp();
        let at = imp
            .avatar_pool
            .borrow()
            .iter()
            .position(|avatar| avatar.upcast_ref::<gtk::Widget>() == child)?;
        let index = imp.mention_avatars.borrow().get(at)?.index;
        let label = &imp.body_label;
        let layout = label.layout();
        let room = layout.index_to_pos(i32::try_from(index).ok()?);
        let (x, y) = label.layout_offsets();
        let size = child.downcast_ref::<adw::Avatar>()?.size();
        let (left, top) = avatar_rect(
            (
                x + room.x() / pango::SCALE,
                y + room.y() / pango::SCALE,
                room.height() / pango::SCALE,
            ),
            size,
        );
        #[expect(clippy::cast_precision_loss)]
        let point =
            label.compute_point(overlay, &gtk::graphene::Point::new(left as f32, top as f32))?;
        #[expect(clippy::cast_possible_truncation)]
        Some(gdk::Rectangle::new(
            point.x().round() as i32,
            point.y().round() as i32,
            size,
            size,
        ))
    }
}

/// Shows the name now and the image once it arrives, if `avatar` still shows `user_id`.
/// An avatar already showing that user keeps its image.
pub(crate) fn show_mention_avatar(
    avatar: &adw::Avatar,
    user_id: &str,
    room: Option<matrix_sdk::Room>,
) {
    // The image can differ per room, so the key holds the room too.
    let key = avatar_key(user_id, room.as_ref());
    if avatar.widget_name() == key {
        return;
    }
    avatar.set_widget_name(&key);
    let name = crate::matrix::user_display_name(user_id)
        .unwrap_or_else(|| super::local_part(user_id).to_owned());
    avatar.set_text(Some(&name));
    avatar.set_custom_image(gdk::Paintable::NONE);
    let (Some(room), Ok(user)) = (room, matrix_sdk::ruma::OwnedUserId::try_from(user_id)) else {
        return;
    };
    let lookup = crate::models::sender_avatar(&room, &user);
    let avatar = avatar.downgrade();
    glib::spawn_future_local(async move {
        if let crate::models::SenderAvatar::Loaded(picture) = lookup.await {
            if let Some(avatar) = avatar.upgrade() {
                if avatar.widget_name() == key.as_str() {
                    avatar.set_custom_image(Some(&picture));
                }
            }
        }
    });
}

// Stored as the avatar's widget name.
fn avatar_key(user_id: &str, room: Option<&matrix_sdk::Room>) -> String {
    match room {
        Some(room) => format!("{} {user_id}", room.room_id()),
        None => user_id.to_owned(),
    }
}

pub(crate) fn pooled_avatar(size: i32) -> adw::Avatar {
    glib::Object::builder::<adw::Avatar>()
        .property("accessible-role", gtk::AccessibleRole::Presentation)
        .property("size", size)
        .property("show-initials", true)
        .property("can-target", false)
        .property("css-classes", ["mention-avatar"].to_value())
        .build()
}

/// Ascent and descent in Pango units. Zoom and text scale are in the font, so avatars follow them.
pub(crate) fn line_metrics(widget: &impl IsA<gtk::Widget>) -> (i32, i32) {
    let metrics = widget.pango_context().metrics(None, None);
    (metrics.ascent(), metrics.descent())
}

#[cfg(test)]
mod tests {
    use super::{avatar_rect, mention_avatar_size};

    #[test]
    fn avatar_key_holds_room() {
        let rooms = glib::MainContext::new().block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let one = server
                .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!one:localhost"))
                .await;
            let two = server
                .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!two:localhost"))
                .await;
            (server, one, two)
        }));
        let (_server, one, two) = rooms;
        assert_ne!(
            super::avatar_key("@alice:example.org", Some(&one)),
            super::avatar_key("@alice:example.org", Some(&two))
        );
        assert_eq!(
            super::avatar_key("@alice:example.org", None),
            "@alice:example.org"
        );
    }

    #[test]
    fn avatar_sits_under_line() {
        assert_eq!(mention_avatar_size(20), 18);
        assert_eq!(mention_avatar_size(10), 12, "never under 12 pixels");
        assert_eq!(mention_avatar_size(40), 36, "a zoomed line");
    }

    #[test]
    fn avatar_centered_in_label_slot() {
        assert_eq!(avatar_rect((100, 20, 22), 18), (101, 22));
        assert_eq!(avatar_rect((0, 0, 18), 18), (1, 0));
    }
}
