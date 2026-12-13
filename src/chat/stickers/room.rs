//! Room pack (`im.ponies.room_emotes`). A user with the power to write it adds and removes
//! stickers, and a switch turns a room pack on in every room.

use matrix_sdk::ruma::{OwnedMxcUri, RoomId};
use matrix_sdk::{Client, Room};

use super::{image_info, mark_changed, unique_shortcode};
use crate::domain::image_packs::{PackImage, PackUsage};

/// Uploads an image and adds it as a sticker to the pack of `room` under
/// `state_key`. `dims` is the pixel width and height, or `None`.
pub(crate) async fn add_room_sticker(
    room: &Room,
    state_key: &str,
    body: String,
    mime: mime::Mime,
    data: Vec<u8>,
    dims: Option<(u32, u32)>,
) -> Result<(), String> {
    let info = image_info(&mime, data.len(), dims);
    let mxc = crate::matrix::media::upload_bytes(&room.client(), &mime, data).await?;
    crate::matrix::edit_room_pack(room, state_key, |images| {
        let code = unique_shortcode(images, &body);
        let mut image = PackImage::new(mxc);
        image.body = Some(body);
        image.info = Some(info);
        image.usage = std::iter::once(PackUsage::Sticker).collect();
        images.insert(code, image);
        true
    })
    .await?;
    mark_changed();
    Ok(())
}

pub(crate) async fn remove_room_sticker(
    room: &Room,
    state_key: &str,
    url: &OwnedMxcUri,
) -> Result<(), String> {
    crate::matrix::remove_room_image(room, state_key, url).await?;
    super::pending::note_removed(
        super::pending::PackKey::Room(room.room_id().to_owned(), state_key.to_owned()),
        url.clone(),
    );
    mark_changed();
    Ok(())
}

pub(crate) async fn set_pack_everywhere(
    client: &Client,
    room_id: &RoomId,
    state_key: &str,
    ponies: bool,
    on: bool,
) -> Result<(), String> {
    crate::matrix::set_pack_everywhere(client, room_id, state_key, ponies, on).await?;
    mark_changed();
    Ok(())
}
