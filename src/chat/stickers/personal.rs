//! Personal pack (`im.ponies.user_emotes`): add, remove and import.

use matrix_sdk::ruma::{OwnedMxcUri, RoomAliasId, RoomId, RoomOrAliasId};
use matrix_sdk::Client;

use super::{image_info, mark_changed, unique_shortcode};

mod edit;
use crate::domain::image_packs::{AccountImagePackEventContent, PackImage, PackUsage};
pub(crate) use edit::{edit_personal, export_zip, fetch_personal_pack, import_zip};

type Images = std::collections::BTreeMap<String, PackImage>;

// Loads the personal pack to change it, or an empty one if the homeserver has none. A write
// replaces the whole pack, so a failed read or an unparsable pack is an error, never empty.
async fn load_personal(client: &Client) -> Result<AccountImagePackEventContent, String> {
    use crate::support::account_data::{load, Loaded};
    match load::<AccountImagePackEventContent>(client).await {
        Loaded::Content(content) => Ok(content),
        Loaded::Missing => Ok(AccountImagePackEventContent::default()),
        Loaded::Unknown => Err("the personal sticker pack is not known".to_owned()),
    }
}

// Each edit writes the whole pack back, so two at once would lose one change.
static PERSONAL_EDIT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// The store has our own last write only after the sync brings it back.
async fn fetch_personal(client: &Client) -> Result<AccountImagePackEventContent, String> {
    match client
        .account()
        .fetch_account_data_static::<AccountImagePackEventContent>()
        .await
    {
        Ok(Some(raw)) => raw.deserialize().map_err(|error| error.to_string()),
        Ok(None) => Ok(AccountImagePackEventContent::default()),
        Err(error) => Err(error.to_string()),
    }
}

/// `dims` is the pixel width and height, or `None`.
pub(crate) async fn add_personal_sticker(
    client: &Client,
    body: String,
    mime: mime::Mime,
    data: Vec<u8>,
    dims: Option<(u32, u32)>,
) -> Result<(), String> {
    let info = image_info(&mime, data.len(), dims);
    // Read first, so a pack that isn't known costs no upload.
    load_personal(client).await?;
    let mxc = crate::matrix::media::upload_bytes(client, &mime, data).await?;
    let _edit = PERSONAL_EDIT.lock().await;
    let mut content = fetch_personal(client).await?;
    let code = unique_shortcode(&content.images, &body);
    let mut image = PackImage::new(mxc);
    image.body = Some(body);
    image.info = Some(info);
    image.usage = std::iter::once(PackUsage::Sticker).collect();
    content.images.insert(code, image);
    client
        .account()
        .set_account_data(content)
        .await
        .map_err(|error| error.to_string())?;
    mark_changed();
    Ok(())
}

pub(crate) async fn remove_personal_sticker(
    client: &Client,
    url: &OwnedMxcUri,
) -> Result<(), String> {
    let _edit = PERSONAL_EDIT.lock().await;
    let mut content = fetch_personal(client).await?;
    if !drop_sticker_use(&mut content.images, url) {
        return Ok(()); // nothing matched, such as a room-pack sticker
    }
    client
        .account()
        .set_account_data(content)
        .await
        .map_err(|error| error.to_string())?;
    super::pending::note_removed(super::pending::PackKey::Personal, url.clone());
    mark_changed();
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Imported {
    pub added: usize,
    /// Joined the room for the copy, then left.
    pub left: bool,
    pub leave_failed: bool,
}

/// Joins the room if the account isn't in it. With `leave_after`, leaves again after
/// the copy, even if the copy failed.
pub(crate) async fn import_pack(
    client: &Client,
    reference: &str,
    leave_after: bool,
) -> Result<Imported, String> {
    let id = <&RoomOrAliasId>::try_from(reference.trim())
        .map_err(|_| "Not a valid room id or alias".to_owned())?;
    let joined_before = already_joined(client, id).await;
    let room = client
        .join_room_by_id_or_alias(id, &[])
        .await
        .map_err(|error| error.to_string())?;
    crate::matrix::forget_image_packs(room.room_id());
    let copied = copy_packs(client, &room).await;
    let (mut left, mut leave_failed) = (false, false);
    if leaves_after(joined_before, leave_after) {
        match crate::matrix::leave_room(&room).await {
            Ok(()) => left = true,
            Err(error) => {
                tracing::warn!(%error, "failed to leave room of imported pack");
                leave_failed = true;
            }
        }
        crate::matrix::forget_image_packs(room.room_id());
    }
    copied.map(|added| Imported {
        added,
        left,
        leave_failed,
    })
}

async fn copy_packs(client: &Client, room: &matrix_sdk::Room) -> Result<usize, String> {
    let packs = crate::matrix::all_room_image_packs(room).await?;
    let _edit = PERSONAL_EDIT.lock().await;
    let mut content = fetch_personal(client).await?;
    let added = packs
        .iter()
        .map(|pack| merge_pack(&mut content.images, &pack.pack.images))
        .sum::<usize>();
    if added > 0 {
        let urls: Vec<OwnedMxcUri> = content
            .images
            .values()
            .filter(|image| super::serves(&image.usage, &PackUsage::Sticker))
            .map(|image| image.url.clone())
            .collect();
        client
            .account()
            .set_account_data(content)
            .await
            .map_err(|error| error.to_string())?;
        super::pending::note_added(&super::pending::PackKey::Personal, &urls);
        mark_changed();
    }
    Ok(added)
}

// True if the account has a membership in the room `id` names that leaving could end: joined,
// invited or a request to join. An alias resolves first, and a room joined by another alias isn't
// new. An unknown answer counts as joined, so the import never leaves the room.
async fn already_joined(client: &Client, id: &RoomOrAliasId) -> bool {
    let room_id = match <&RoomId>::try_from(id.as_str()) {
        Ok(room_id) => Some(room_id.to_owned()),
        Err(_) => match <&RoomAliasId>::try_from(id.as_str()) {
            Ok(alias) => client
                .resolve_room_alias(alias)
                .await
                .ok()
                .map(|resolved| resolved.room_id),
            Err(_) => None,
        },
    };
    room_id.is_none_or(|room_id| {
        is_joined_or_pending(client.get_room(&room_id).map(|room| room.state()))
    })
}

// True if `state` is a membership the leave after the import must not end: joined, or an
// invite or request to join, which leaving spends.
fn is_joined_or_pending(state: Option<matrix_sdk::RoomState>) -> bool {
    matches!(
        state,
        Some(
            matrix_sdk::RoomState::Joined
                | matrix_sdk::RoomState::Invited
                | matrix_sdk::RoomState::Knocked
        )
    )
}

fn leaves_after(joined_before: bool, wants_leave: bool) -> bool {
    wants_leave && !joined_before
}

/// Drops the sticker usage of the images at `url`: a sticker-only image is removed, and one that
/// is also an emoticon stays as one. Returns `true` if something changed.
pub(super) fn drop_sticker_use(images: &mut Images, url: &OwnedMxcUri) -> bool {
    let mut changed = false;
    images.retain(|_, image| {
        if &image.url != url || !super::serves(&image.usage, &PackUsage::Sticker) {
            return true;
        }
        changed = true;
        let also_emoticon = image.usage.is_empty() || image.usage.contains(&PackUsage::Emoticon);
        if also_emoticon {
            image.usage = std::iter::once(PackUsage::Emoticon).collect();
        }
        also_emoticon
    });
    changed
}

// Copies each sticker image of `pack` into `mine` once, keeping any emoticon usage the pack
// names. Returns how many were added.
fn merge_pack(mine: &mut Images, pack: &Images) -> usize {
    let mut added = 0usize;
    for (shortcode, image) in pack {
        let sticker = |usage| super::serves(usage, &PackUsage::Sticker);
        if !sticker(&image.usage)
            || mine
                .values()
                .any(|m| m.url == image.url && sticker(&m.usage))
        {
            continue;
        }
        let code = unique_shortcode(mine, image.body.as_deref().unwrap_or(shortcode));
        let mut copy = image.clone();
        copy.usage = if image.usage.contains(&PackUsage::Emoticon) {
            [PackUsage::Sticker, PackUsage::Emoticon]
                .into_iter()
                .collect()
        } else {
            std::iter::once(PackUsage::Sticker).collect()
        };
        mine.insert(code, copy);
        added += 1;
    }
    added
}

#[cfg(test)]
mod tests {
    use super::{
        drop_sticker_use, import_pack, leaves_after, load_personal, merge_pack,
        remove_personal_sticker, Images,
    };
    use crate::domain::image_packs::{PackImage, PackUsage};
    use matrix_sdk::ruma::{mxc_uri, MxcUri};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    const PATH: &str = r"/account_data/im\.ponies\.user_emotes$";

    fn image(usage: &[PackUsage], url: &MxcUri) -> PackImage {
        let mut image = PackImage::new(url.to_owned());
        image.usage = usage.iter().cloned().collect();
        image
    }

    fn usage(images: &Images, code: &str) -> Vec<PackUsage> {
        images[code].usage.iter().cloned().collect()
    }

    #[test]
    fn sticker_removal_spares_emoticon_image() {
        let here = mxc_uri!("mxc://example.org/here");
        let there = mxc_uri!("mxc://example.org/there");
        let mut images = Images::from([
            ("e".to_owned(), image(&[PackUsage::Emoticon], here)),
            ("s".to_owned(), image(&[PackUsage::Sticker], here)),
            ("b".to_owned(), image(&[], here)),
            ("v".to_owned(), image(&[PackUsage::Sticker], there)),
        ]);
        assert!(drop_sticker_use(&mut images, &here.to_owned()));
        assert_eq!(usage(&images, "e"), [PackUsage::Emoticon]);
        assert!(!images.contains_key("s"));
        assert_eq!(usage(&images, "b"), [PackUsage::Emoticon]);
        assert_eq!(usage(&images, "v"), [PackUsage::Sticker]);
        let only_emoticons = mxc_uri!("mxc://example.org/none");
        let mut rest = Images::from([(
            "e".to_owned(),
            image(&[PackUsage::Emoticon], only_emoticons),
        )]);
        assert!(!drop_sticker_use(&mut rest, &only_emoticons.to_owned()));
    }

    #[test]
    fn repeat_import_adds_no_pictures() {
        let pack = Images::from([
            (
                "a".to_owned(),
                image(&[PackUsage::Sticker], mxc_uri!("mxc://example.org/a")),
            ),
            ("b".to_owned(), image(&[], mxc_uri!("mxc://example.org/b"))),
        ]);
        let mut mine = Images::new();
        assert_eq!(merge_pack(&mut mine, &pack), 2);
        assert_eq!(merge_pack(&mut mine, &pack), 0);
        assert_eq!(mine.len(), 2);
    }

    #[test]
    fn import_skips_emoticon_only_images() {
        let pack = Images::from([
            (
                "both".to_owned(),
                image(
                    &[PackUsage::Sticker, PackUsage::Emoticon],
                    mxc_uri!("mxc://example.org/1"),
                ),
            ),
            (
                "sticker".to_owned(),
                image(&[PackUsage::Sticker], mxc_uri!("mxc://example.org/2")),
            ),
            (
                "emoticon".to_owned(),
                image(&[PackUsage::Emoticon], mxc_uri!("mxc://example.org/3")),
            ),
        ]);
        let mut mine = Images::new();
        assert_eq!(merge_pack(&mut mine, &pack), 2);
        assert_eq!(usage(&mine, "both").len(), 2);
        assert_eq!(usage(&mine, "sticker"), [PackUsage::Sticker]);
        assert!(!mine.contains_key("emoticon"));
    }

    async fn remote(server: &MatrixMockServer, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(PATH))
            .respond_with(response)
            .mount(server.server())
            .await;
    }

    #[test]
    fn invites_and_knocks_count_as_pending() {
        use matrix_sdk::RoomState;
        assert!(super::is_joined_or_pending(Some(RoomState::Joined)));
        assert!(super::is_joined_or_pending(Some(RoomState::Invited)));
        assert!(super::is_joined_or_pending(Some(RoomState::Knocked)));
        assert!(!super::is_joined_or_pending(Some(RoomState::Left)));
        assert!(!super::is_joined_or_pending(None));
    }

    #[test]
    fn import_leaves_only_joined_room() {
        assert!(leaves_after(false, true));
        assert!(!leaves_after(true, true));
        assert!(!leaves_after(false, false));
        assert!(!leaves_after(true, false));
    }

    async fn join_answers(server: &MatrixMockServer, room: &str) {
        Mock::given(method("POST"))
            .and(path_regex(r"/join/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "room_id": room })))
            .mount(server.server())
            .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(server.server())
            .await;
        remote(
            server,
            ResponseTemplate::new(200).set_body_json(json!({ "images": {} })),
        )
        .await;
    }

    async fn leave_expected(server: &MatrixMockServer, times: u64) {
        Mock::given(method("POST"))
            .and(path_regex(r"/leave$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(times)
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_joined_room_import_stays() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::room_id!("!pack:localhost");
        server.sync_joined_room(&client, room_id).await;
        join_answers(&server, room_id.as_str()).await;
        leave_expected(&server, 0).await;
        let imported = import_pack(&client, "!pack:localhost", true)
            .await
            .expect("the import");
        assert!(!imported.left);
    }

    #[async_test]
    async fn test_import_leaves_room_it_joined() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        join_answers(&server, "!pack:localhost").await;
        leave_expected(&server, 1).await;
        let imported = import_pack(&client, "!pack:localhost", true)
            .await
            .expect("the import");
        assert!(imported.left);
    }

    #[async_test]
    async fn test_unreadable_pack_refuses_write() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(&server, ResponseTemplate::new(500)).await;
        Mock::given(method("PUT"))
            .and(path_regex(PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(0)
            .mount(server.server())
            .await;
        assert!(load_personal(&client).await.is_err());
        let url = mxc_uri!("mxc://example.org/abc").to_owned();
        assert!(remove_personal_sticker(&client, &url).await.is_err());
    }

    #[async_test]
    async fn test_unparsed_pack_refuses_write() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({ "images": "not a map" })),
        )
        .await;
        assert!(load_personal(&client).await.is_err());
    }

    #[async_test]
    async fn test_missing_pack_starts_empty() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(
            &server,
            ResponseTemplate::new(404).set_body_json(json!({
                "errcode": "M_NOT_FOUND",
                "error": "Account data not found"
            })),
        )
        .await;
        let pack = load_personal(&client)
            .await
            .expect("a missing pack is empty");
        assert!(pack.images.is_empty());
    }

    #[async_test]
    async fn test_pack_on_homeserver_is_read() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        remote(
            &server,
            ResponseTemplate::new(200).set_body_json(json!({
                "images": { "cat": { "url": "mxc://example.org/cat" } }
            })),
        )
        .await;
        let pack = load_personal(&client).await.expect("the pack is read");
        assert!(pack.images.contains_key("cat"));
    }

    #[async_test]
    async fn test_removed_sticker_leaves_picker() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let pack = json!({
            "images": {
                "cat": { "url": "mxc://example.org/cat", "usage": ["sticker"] },
                "dog": { "url": "mxc://example.org/dog", "usage": ["sticker"] }
            }
        });
        server
            .mock_sync()
            .ok_and_run(&client, |builder| {
                builder.add_custom_global_account_data(
                    json!({ "type": "im.ponies.user_emotes", "content": pack.clone() }),
                );
            })
            .await;
        let room = server
            .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!s:localhost"))
            .await;
        remote(&server, ResponseTemplate::new(200).set_body_json(pack)).await;
        Mock::given(method("PUT"))
            .and(path_regex(PATH))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(server.server())
            .await;
        remove_personal_sticker(&client, &mxc_uri!("mxc://example.org/cat").to_owned())
            .await
            .expect("the removal");
        let packs = super::super::packs(&client, &room).await;
        let mine: Vec<String> = packs
            .iter()
            .filter(|pack| pack.source == super::super::PackSource::Personal)
            .flat_map(|pack| pack.stickers.iter().map(|s| s.url.to_string()))
            .collect();
        assert_eq!(mine, ["mxc://example.org/dog"], "the removed sticker shows");
    }
}
