//! Editor for the personal pack: one change at a time, reading the pack from the homeserver first
//! so a change from another client stays. Imports images from a ZIP file and exports the pack.

use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::Client;

use super::{fetch_personal, image_info, mark_changed, unique_shortcode, PERSONAL_EDIT};
use crate::domain::image_packs::{AccountImagePackEventContent, PackImage, PackUsage};

pub(crate) async fn fetch_personal_pack(
    client: &Client,
) -> Result<AccountImagePackEventContent, String> {
    fetch_personal(client).await
}

/// `change` returns `false` if it changed nothing, or an error that leaves the pack
/// unchanged.
pub(crate) async fn edit_personal(
    client: &Client,
    change: impl FnOnce(&mut AccountImagePackEventContent) -> Result<bool, String>,
) -> Result<(), String> {
    let _edit = PERSONAL_EDIT.lock().await;
    let mut content = fetch_personal(client).await?;
    if !change(&mut content)? {
        return Ok(());
    }
    client
        .account()
        .set_account_data(content)
        .await
        .map_err(|error| error.to_string())?;
    mark_changed();
    Ok(())
}

/// Uploads each image of the ZIP in `bytes` and adds it as a sticker. Returns the count added.
pub(crate) async fn import_zip(client: &Client, bytes: Vec<u8>) -> Result<usize, String> {
    let entries =
        tokio::task::spawn_blocking(move || crate::support::pack_zip::read_images(&bytes))
            .await
            .map_err(|error| crate::support::runtime::join_failure(&error).to_string())??;
    if entries.is_empty() {
        return Ok(0);
    }
    // Read first, so a pack that isn't known costs no upload.
    fetch_personal(client).await?;
    let mut uploaded = Vec::new();
    for entry in entries {
        let mime: mime::Mime = entry.mime.parse().unwrap_or(mime::IMAGE_PNG);
        let len = entry.data.len();
        // An image that fails to upload is skipped, and the others still go.
        let mxc = match crate::matrix::media::upload_bytes(client, &mime, entry.data).await {
            Ok(mxc) => mxc,
            Err(error) => {
                tracing::warn!(%error, "failed to upload picture from ZIP file");
                continue;
            }
        };
        let body = entry
            .name
            .rsplit_once('.')
            .map_or(entry.name.as_str(), |(stem, _)| stem)
            .to_owned();
        uploaded.push((body, image_info(&mime, len, None), mxc));
    }
    let count = uploaded.len();
    if count == 0 {
        return Err("no picture of the file uploaded".to_owned());
    }
    edit_personal(client, move |content| {
        for (body, info, mxc) in uploaded {
            let code = unique_shortcode(&content.images, &body);
            let mut image = PackImage::new(mxc);
            image.body = Some(body);
            image.info = Some(info);
            image.usage = std::iter::once(PackUsage::Sticker).collect();
            content.images.insert(code, image);
        }
        Ok(true)
    })
    .await?;
    Ok(count)
}

pub(crate) fn file_name(code: &str, mimetype: Option<&str>) -> String {
    let extension = match mimetype {
        Some("image/gif") => "gif",
        Some("image/webp") => "webp",
        Some("image/jpeg") => "jpg",
        _ => "png",
    };
    format!("{code}.{extension}")
}

pub(crate) async fn export_zip(client: &Client) -> Result<Vec<u8>, String> {
    let content = fetch_personal(client).await?;
    let mut files = Vec::new();
    for (code, image) in &content.images {
        let request = MediaRequestParameters {
            source: MediaSource::Plain(image.url.clone()),
            format: MediaFormat::File,
        };
        let data = client
            .media()
            .get_media_content(&request, true)
            .await
            .map_err(|error| error.to_string())?;
        let mimetype = image
            .info
            .as_ref()
            .and_then(|info| info.mimetype.as_deref());
        files.push((file_name(code, mimetype), data));
    }
    tokio::task::spawn_blocking(move || crate::support::pack_zip::write_images(&files))
        .await
        .map_err(|error| crate::support::runtime::join_failure(&error).to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    fn export_name_uses_shortcode_type() {
        assert_eq!(super::file_name("cat", Some("image/gif")), "cat.gif");
        assert_eq!(super::file_name("cat", None), "cat.png");
    }
}
