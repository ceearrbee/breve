//! Crop row of Forward Message, for a still image. After a crop, each conversation gets the cropped
//! image as a new upload. Without a crop, the forward reuses the message's own media.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Client;

#[derive(Clone, Debug)]
pub(super) struct Crop {
    pub path: std::path::PathBuf,
    pub mime: String,
    pub caption: Option<String>,
    pub caption_html: Option<String>,
}

fn subtitle(cropped: bool) -> String {
    if cropped {
        gettextrs::gettext("Each conversation gets the cropped picture as a new upload")
    } else {
        gettextrs::gettext("Send only part of the picture")
    }
}

pub(super) fn row(
    client: Client,
    source_room_id: String,
    event_id: String,
) -> (adw::ActionRow, Rc<RefCell<Option<Crop>>>) {
    let held: Rc<RefCell<Option<Crop>>> = Rc::default();
    let row = adw::ActionRow::builder()
        .title(gettextrs::gettext("Crop Picture"))
        .subtitle(subtitle(false))
        .build();
    let button = gtk::Button::builder()
        .label(gettextrs::gettext("_Crop"))
        .use_underline(true)
        .valign(gtk::Align::Center)
        .build();
    row.add_suffix(&button);
    row.set_activatable_widget(Some(&button));
    let weak_row = row.downgrade();
    let crop = held.clone();
    button.connect_clicked(move |button| {
        button.set_sensitive(false);
        let (client, room, event) = (client.clone(), source_room_id.clone(), event_id.clone());
        let (button, crop, weak_row) = (button.downgrade(), crop.clone(), weak_row.clone());
        glib::spawn_future_local(async move {
            let picture = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::fetch_forward_image(&client, &room, &event).await
            })
            .await
            .unwrap_or_default();
            let Some(button) = button.upgrade() else {
                return;
            };
            button.set_sensitive(true);
            let Some(picture) = picture else {
                crate::support::widgets::toast_near(
                    &button,
                    &gettextrs::gettext("Couldn't load this picture."),
                );
                return;
            };
            let request = crate::dialogs::crop::Request {
                path: picture.path.clone(),
                mime: picture.mime.clone(),
                name: picture.name.clone(),
                aspect: crate::domain::crop::Aspect::Free,
                locked: false,
                whole_ok: false,
            };
            let (caption, caption_html) = (picture.caption.clone(), picture.caption_html);
            crate::dialogs::crop::run(&button, request, move |cropped| {
                let old = crop.replace(Some(Crop {
                    path: cropped.path,
                    mime: cropped.mime,
                    caption: caption.clone(),
                    caption_html: caption_html.clone(),
                }));
                // The earlier crop's file is no longer sent.
                if let Some(old) = old {
                    crate::support::image_crop::discard(&old.path);
                }
                if let Some(row) = weak_row.upgrade() {
                    row.set_subtitle(&subtitle(true));
                }
            });
        });
    });
    (row, held)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_says_what_crop_does() {
        assert_eq!(subtitle(false), "Send only part of the picture");
        assert!(subtitle(true).contains("new upload"));
    }
}
