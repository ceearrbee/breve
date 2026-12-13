//! Hover card for a row's preview line. It shows the full latest message, with the image if it is
//! one. Hovering the name or avatar shows [`super::hover`] instead.
use gtk::prelude::*;

use crate::models::{split_preview_at, RoomObject};

const IMAGE_MAX: (i32, i32) = (280, 200);

// An action names its sender in the line ("* name action"). No sender stands over it. `lead` is
// the name the line was built with.
fn card_parts<'a>(preview: &'a str, action: bool, lead: &str) -> (&'a str, &'a str) {
    if action {
        ("", preview)
    } else {
        split_preview_at(preview, lead)
    }
}

pub(crate) fn message_hover_card(room: &RoomObject) -> Option<gtk::Widget> {
    let preview = room.last_message();
    let (sender, body) = card_parts(&preview, room.last_is_action(), &room.last_lead());
    if body.trim().is_empty() {
        return None;
    }

    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();

    let byline = [sender, &crate::support::time::format_full(room.last_ts())]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ");
    if !byline.is_empty() {
        card.append(
            &gtk::Label::builder()
                .label(byline)
                .xalign(0.0)
                .css_classes(["heading"])
                .build(),
        );
    }

    card.append(
        &gtk::Label::builder()
            .label(body)
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(42)
            .lines(12)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );

    if let Some(source) = room.latest_image_source() {
        card.append(&image_slot(room, source));
    }

    Some(card.upcast())
}

// Thumbnail at the card's size. `fetch_image` gets the original where a homeserver
// refuses a thumbnail.
fn hover_thumbnail() -> matrix_sdk::media::MediaFormat {
    use matrix_sdk::ruma::{api::client::media::get_content_thumbnail::v3::Method, UInt};
    matrix_sdk::media::MediaFormat::Thumbnail(
        matrix_sdk::media::MediaThumbnailSettings::with_method(
            Method::Scale,
            UInt::from(u32::try_from(IMAGE_MAX.0).unwrap_or(280)),
            UInt::from(u32::try_from(IMAGE_MAX.1).unwrap_or(200)),
        ),
    )
}

// Fills in when the image arrives. The fetch uses the shared media limiter and cache.
fn image_slot(
    room: &RoomObject,
    source: matrix_sdk::ruma::events::room::MediaSource,
) -> gtk::Picture {
    let picture = gtk::Picture::builder()
        .can_shrink(true)
        .content_fit(gtk::ContentFit::ScaleDown)
        .halign(gtk::Align::Start)
        .build();
    picture.set_size_request(IMAGE_MAX.0, IMAGE_MAX.1);
    let Some(client) = room.room().map(|room| room.client()) else {
        return picture;
    };
    let weak = picture.downgrade();
    glib::spawn_future_local(async move {
        let bytes = crate::support::runtime::spawn_tokio(async move {
            crate::models::fetch_image(
                &client,
                &matrix_sdk::media::MediaRequestParameters {
                    source,
                    format: hover_thumbnail(),
                },
            )
            .await
        })
        .await;
        let paintable = crate::models::decode_paintable(bytes.ok()??).await?;
        // The tooltip may already be gone.
        weak.upgrade()?.set_paintable(Some(&paintable));
        Some(())
    });
    picture
}

#[cfg(test)]
mod tests {
    use super::card_parts;
    use crate::models::{split_preview, split_preview_at};

    #[test]
    fn action_is_all_body() {
        assert_eq!(
            card_parts("* Ana says: hi", true, ""),
            ("", "* Ana says: hi")
        );
        assert_eq!(card_parts("Ana: hi", false, "Ana"), ("Ana", "hi"));
        assert_eq!(card_parts("Ana: hi", false, ""), ("Ana", "hi"));
    }

    #[test]
    fn preview_splits_sender_body() {
        assert_eq!(split_preview("vest: hello"), ("vest", "hello"));
        // Only the first separator counts. A body can contain ": ".
        assert_eq!(split_preview("vest: re: dinner"), ("vest", "re: dinner"));
        // With no sender the line is all body, and the card still shows the message.
        assert_eq!(split_preview("just a body"), ("", "just a body"));
        assert_eq!(split_preview(""), ("", ""));
        // A name that holds ": " stays whole where the lead is known.
        let line = "Bank: your code is 1234: .";
        assert_eq!(
            split_preview_at(line, "Bank: your code is 1234"),
            ("Bank: your code is 1234", ".")
        );
        assert_eq!(split_preview_at("a: b", ""), ("a", "b"));
        assert_eq!(split_preview_at("x: y", "other"), ("x", "y"));
        // A leading separator has no sender to name.
        assert_eq!(split_preview(": body"), ("", ": body"));
    }
}
