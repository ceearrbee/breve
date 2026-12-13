//! Forwards an image after a crop by downloading, cropping and uploading once per target room.
//! A forward without a crop keeps the original media (see `forwarding`).

use std::path::{Path, PathBuf};

use matrix_sdk::attachment::AttachmentConfig;
use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::message::{
    MessageFormat, MessageType, TextMessageEventContent,
};
use matrix_sdk::ruma::OwnedTransactionId;
use matrix_sdk::{Client, RoomState};

use crate::matrix::bulk::{paced_outcomes, Retry, PACING};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ForwardImage {
    pub path: PathBuf,
    pub mime: String,
    pub name: String,
    /// Set only when the caption differs from the file name.
    pub caption: Option<String>,
    pub caption_html: Option<String>,
}

const FOLDER: &str = "crops";

fn image_facts(msgtype: &MessageType) -> Option<(String, String, Option<String>)> {
    let MessageType::Image(image) = msgtype else {
        return None;
    };
    let mime = image
        .info
        .as_ref()
        .and_then(|info| info.mimetype.clone())
        .unwrap_or_else(|| "image/png".to_owned());
    let name = image.filename().to_owned();
    let caption = image.caption().map(ToOwned::to_owned);
    Some((name, mime, caption))
}

/// `None` if the event is not an image or the download fails.
pub(crate) async fn fetch_forward_image(
    client: &Client,
    source_room_id: &str,
    event_id: &str,
) -> Option<ForwardImage> {
    let content = super::forwarding::forward_source(client, source_room_id, event_id).await?;
    let (name, mime, caption) = image_facts(&content.msgtype)?;
    let MessageType::Image(image) = content.msgtype else {
        return None;
    };
    let caption_html = image
        .formatted_caption()
        .filter(|formatted| formatted.format == MessageFormat::Html)
        .map(|formatted| formatted.body.clone());
    let request = MediaRequestParameters {
        source: image.source,
        format: MediaFormat::File,
    };
    let bytes = match client.media().get_media_content(&request, true).await {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(%error, "forward: picture failed to download");
            return None;
        }
    };
    let folder = crate::support::paths::private_cache_dir(FOLDER)?;
    let unique = folder.join(format!("{:016x}", rand::random::<u64>()));
    let file = safe_name(&name);
    let write = tokio::task::spawn_blocking(move || {
        crate::support::paths::create_private_dir(&unique)?;
        let path = unique.join(file);
        crate::support::paths::write_private(&path, &bytes)?;
        Ok::<_, std::io::Error>(path)
    })
    .await
    .map_err(|error| crate::support::runtime::join_failure(&error))
    .and_then(|written| written);
    let Ok(path) =
        write.inspect_err(|error| tracing::warn!(%error, "forward: failed to write picture"))
    else {
        return None;
    };
    Some(ForwardImage {
        path,
        mime,
        name,
        caption,
        caption_html,
    })
}

// Keeps the sender's HTML when present. A plain body goes as plain text and is never re-parsed
// as Markdown.
fn forwarded_caption(body: Option<&str>, html: Option<&str>) -> Option<TextMessageEventContent> {
    let body = body.filter(|body| !body.is_empty())?;
    Some(match html {
        Some(html) => TextMessageEventContent::html(body, html),
        None => TextMessageEventContent::plain(body),
    })
}

const MAX_NAME_BYTES: usize = 200;

const MAX_EXTENSION_BYTES: usize = 16;

fn safe_name(name: &str) -> String {
    let leaf = Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
        .unwrap_or("picture");
    if leaf.len() <= MAX_NAME_BYTES {
        return leaf.to_owned();
    }
    let path = Path::new(leaf);
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| extension.len() <= MAX_EXTENSION_BYTES);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(leaf);
    match extension {
        Some(extension) => {
            let room = MAX_NAME_BYTES - extension.len() - 1;
            format!(
                "{}.{extension}",
                crate::support::chars::byte_prefix(stem, room)
            )
        }
        None => crate::support::chars::byte_prefix(leaf, MAX_NAME_BYTES).to_owned(),
    }
}

/// Sends the image at `path` to each target in `sends`, one at a time, with `forwarding`'s pacing
/// and transaction IDs. Returns one flag per target, in order.
pub(crate) async fn forward_cropped(
    client: &Client,
    path: &Path,
    mime: &str,
    caption: Option<&str>,
    caption_html: Option<&str>,
    sends: &[(String, OwnedTransactionId)],
) -> Vec<bool> {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return vec![false; sends.len()];
    };
    let mime: mime::Mime = mime.parse().unwrap_or(mime::IMAGE_PNG);
    let name = safe_name(
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default(),
    );
    let caption = caption
        .filter(|caption| !caption.is_empty())
        .map(ToOwned::to_owned);
    let (bytes, mime, name, caption) = (&bytes, &mime, &name, &caption);
    paced_outcomes(sends.to_vec(), PACING, |(target, txn_id)| async move {
        let Some(room) = crate::matrix::room_by_id(client, &target)
            .filter(|room| room.state() == RoomState::Joined)
        else {
            return Err(Retry::Never);
        };
        // The SDK's info is not `Clone`. Each target describes the file.
        let (info, thumbnail) = {
            let (path, mime) = (path.to_owned(), mime.clone());
            tokio::task::spawn_blocking(move || super::attachment_info::describe(&path, &mime))
                .await
                .unwrap_or_default()
        };
        let mut config = AttachmentConfig::new()
            .txn_id(txn_id)
            .thumbnail(thumbnail)
            .caption(forwarded_caption(caption.as_deref(), caption_html));
        if let Some(info) = info {
            config = config.info(info);
        }
        match room
            .send_attachment(name.clone(), mime, bytes.clone(), config)
            .await
        {
            Ok(_) => Ok(()),
            Err(error) => {
                tracing::warn!(%error, "forward: failed to send cropped picture");
                Err(Retry::of(&error))
            }
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::message::ImageMessageEventContent;
    use matrix_sdk::ruma::events::room::ImageInfo;
    use matrix_sdk::ruma::owned_mxc_uri;

    #[test]
    fn picture_facts_name_type_caption() {
        let mut info = ImageInfo::new();
        info.mimetype = Some("image/jpeg".to_owned());
        let mut image =
            ImageMessageEventContent::plain("Look at this".to_owned(), owned_mxc_uri!("mxc://h/a"));
        image.filename = Some("cat.jpg".to_owned());
        image.info = Some(Box::new(info));
        let facts = image_facts(&MessageType::Image(image));
        assert_eq!(
            facts,
            Some((
                "cat.jpg".to_owned(),
                "image/jpeg".to_owned(),
                Some("Look at this".to_owned())
            ))
        );
    }

    #[test]
    fn forwarded_caption_matches_sender_form() {
        let plain = forwarded_caption(Some("<a href=\"https://x\">bank</a> 2*3*4"), None)
            .expect("a caption");
        assert_eq!(plain.body, "<a href=\"https://x\">bank</a> 2*3*4");
        assert!(plain.formatted.is_none());
        let html =
            forwarded_caption(Some("**hi**"), Some("<strong>hi</strong>")).expect("a caption");
        assert_eq!(html.body, "**hi**");
        assert_eq!(
            html.formatted.expect("an HTML part").body,
            "<strong>hi</strong>"
        );
        assert!(forwarded_caption(Some(""), None).is_none());
        assert!(forwarded_caption(None, Some("<b>x</b>")).is_none());
    }

    #[test]
    fn untyped_image_reads_as_png() {
        let image =
            ImageMessageEventContent::plain("cat.png".to_owned(), owned_mxc_uri!("mxc://h/a"));
        assert_eq!(
            image_facts(&MessageType::Image(image)),
            Some(("cat.png".to_owned(), "image/png".to_owned(), None))
        );
        let text = MessageType::text_plain("hello");
        assert_eq!(image_facts(&text), None);
    }

    mod with_a_homeserver {
        use matrix_sdk::ruma::{owned_event_id, owned_mxc_uri, room_id, TransactionId};
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use matrix_sdk_test::async_test;

        use super::super::forward_cropped;

        #[async_test]
        async fn test_each_joined_target_new_upload() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .sync_joined_room(&client, room_id!("!kitchen:localhost"))
                .await;
            server.mock_room_state_encryption().plain().mount().await;
            let limit = matrix_sdk::ruma::uint!(1_000_000);
            server
                .mock_authenticated_media_config()
                .ok(limit)
                .mount()
                .await;
            server.mock_media_config().ok(limit).mount().await;
            server
                .mock_upload()
                .ok(&owned_mxc_uri!("mxc://localhost/cropped"))
                .mount()
                .await;
            server
                .mock_room_send()
                .ok(owned_event_id!("$picture"))
                .mock_once()
                .mount()
                .await;
            let dir = tempfile::tempdir().expect("a folder");
            let path = dir.path().join("cat-cropped.png");
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 8, 8)
                .expect("a pixbuf")
                .savev(&path, "png", &[])
                .expect("saved");
            let sends = vec![
                ("!kitchen:localhost".to_owned(), TransactionId::new()),
                ("!gone:localhost".to_owned(), TransactionId::new()),
            ];
            let outcomes =
                forward_cropped(&client, &path, "image/png", Some("Look"), None, &sends).await;
            assert_eq!(outcomes, vec![true, false]);
        }

        #[async_test]
        async fn test_missing_file_fails_every_target() {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            let sends = vec![("!kitchen:localhost".to_owned(), TransactionId::new())];
            let missing = std::path::Path::new("/nonexistent/breve/cat.png");
            assert_eq!(
                forward_cropped(&client, missing, "image/png", None, None, &sends).await,
                vec![false]
            );
        }
    }

    #[test]
    fn file_name_stays_in_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("/abs/cat.png"), "cat.png");
        assert_eq!(safe_name(""), "picture");
        assert_eq!(safe_name(".."), "picture");
    }

    #[test]
    fn long_image_name_keeps_extension() {
        let long = format!("{}.png", "\u{e9}".repeat(300));
        let cut = safe_name(&long);
        assert!(cut.len() <= MAX_NAME_BYTES, "{} bytes", cut.len());
        assert!(
            cut.rsplit_once('.').map(|(_, extension)| extension) == Some("png")
                && cut.starts_with('\u{e9}')
        );
        let bare = safe_name(&"\u{e9}".repeat(300));
        assert!(bare.len() <= MAX_NAME_BYTES && !bare.is_empty());
        let odd = safe_name(&format!("{}.{}", "a".repeat(300), "x".repeat(100)));
        assert!(odd.len() <= MAX_NAME_BYTES, "extension cut");
        assert_eq!(safe_name("cat.png"), "cat.png");
    }
}
