//! Rows for the rooms shared with a user, each with an avatar and a name.

use adw::prelude::*;
use matrix_sdk::Client;

use crate::matrix::MutualRoom;

/// Clicking the row opens a joined room in the main window, then runs `opened`.
pub(crate) fn room_row(
    client: &Client,
    room: &MutualRoom,
    opened: impl Fn(&adw::ActionRow) + 'static,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&room.name))
        .build();
    let avatar = adw::Avatar::new(
        crate::appearance::metrics().avatar_space_small,
        Some(&room.name),
        true,
    );
    avatar.add_css_class("room-avatar");
    load_avatar(&avatar, client, room);
    row.add_prefix(&avatar);
    if !room.joined {
        row.set_subtitle(&gettextrs::gettext("Not joined"));
        return row;
    }
    row.set_activatable(true);
    let chevron = gtk::Image::from_icon_name("go-next-symbolic");
    chevron.add_css_class("dimmed");
    row.add_suffix(&chevron);
    let room_id = room.room_id.to_string();
    row.connect_activated(move |row| {
        crate::application::open_room_now_from(row, &room_id);
        opened(row);
    });
    row
}

// Initials stay if the room has no avatar or this device doesn't know the room.
fn load_avatar(avatar: &adw::Avatar, client: &Client, room: &MutualRoom) {
    let Some(url) = client
        .get_room(&room.room_id)
        .and_then(|room| room.avatar_url())
    else {
        return;
    };
    load_mxc_avatar(avatar, client, url);
}

/// Initials stay if the image at `url` fails to load.
pub(crate) fn load_mxc_avatar(
    avatar: &adw::Avatar,
    client: &Client,
    url: matrix_sdk::ruma::OwnedMxcUri,
) {
    let client = client.clone();
    glib::spawn_future_local(weak!(avatar, async move {
        let bytes = crate::support::runtime::spawn_tokio(async move {
            crate::models::mxc_thumbnail(&client, &url).await
        })
        .await
        .unwrap_or_default();
        let Some(bytes) = bytes else {
            return;
        };
        if let Some(paintable) = crate::models::decode_avatar(bytes).await {
            avatar.set_custom_image(Some(&paintable));
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::room_row;
    use crate::matrix::MutualRoom;
    use adw::prelude::*;

    fn client() -> matrix_sdk::Client {
        let context = glib::MainContext::new();
        context.block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            server.client_builder().build().await
        }))
    }

    fn room(joined: bool) -> MutualRoom {
        MutualRoom {
            room_id: matrix_sdk::ruma::owned_room_id!("!shared:localhost"),
            name: "Birding".to_owned(),
            joined,
        }
    }

    #[test]
    fn shared_room_opens_when_joined() {
        skip_without_gtk!();
        let client = client();
        let joined = room_row(&client, &room(true), |_| {});
        assert_eq!(joined.title(), "Birding");
        assert!(joined.is_activatable());
        assert!(joined.subtitle().is_none_or(|text| text.is_empty()));

        let opened = std::rc::Rc::new(std::cell::Cell::new(false));
        let away = room_row(&client, &room(false), {
            let opened = opened.clone();
            move |_| opened.set(true)
        });
        assert!(!away.is_activatable());
        assert_eq!(away.subtitle().as_deref(), Some("Not joined"));
        adw::prelude::ActionRowExt::activate(&away);
        assert!(!opened.get(), "unjoined room stays shut");
    }

    #[test]
    fn shared_row_has_room_avatar() {
        skip_without_gtk!();
        let row = room_row(&client(), &room(true), |_| {});
        let avatar = crate::support::widgets::descendant::<adw::Avatar>(row.upcast_ref())
            .expect("the row has an avatar");
        let found = avatar.has_css_class("room-avatar");
        assert!(found, "room avatar");
    }
}
