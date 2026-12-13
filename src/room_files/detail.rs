//! Detail panel of the gallery for the selected file.
//! Quote and Start a Thread go back to the conversation.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::item::FileObject;
use super::RoomFilesView;
use crate::dialogs::attachment_details::AttachmentDetails;
use crate::matrix::FileKind;

pub(super) fn show(view: &RoomFilesView, item: &FileObject) {
    let imp = view.imp();
    let box_ = imp.detail_box.get();
    crate::support::widgets::empty_box(&box_);

    box_.append(&preview(view, item));
    if let Some(caption) = &item.file().caption {
        box_.append(&caption_label(caption));
    }
    box_.append(&open_button(view, item));
    box_.append(details(view, item).widget());
    box_.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    box_.append(&conversation_actions(view, item));
}

// Show in Conversation takes the gallery's path, which closes the dialog.
fn details(view: &RoomFilesView, item: &FileObject) -> Rc<AttachmentDetails> {
    let pane = view
        .imp()
        .details
        .get_or_init(AttachmentDetails::new)
        .clone();
    if let Some(room) = view.imp().room.borrow().as_ref() {
        pane.set_file(room, Some(item.file()));
    }
    let (weak, item) = (view.downgrade(), item.clone());
    pane.set_on_show(move |event_id| {
        if let Some(view) = weak.upgrade() {
            view.invoke(Action::Jump, event_id, &item);
        }
    });
    pane
}

// A thumbnail for visual media, a large kind icon otherwise. For video and audio, a press on Play
// swaps it for a player.
fn preview(view: &RoomFilesView, item: &FileObject) -> gtk::Widget {
    let frame = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .height_request(PREVIEW_PX)
        .build();
    frame.add_css_class("file-preview");

    if let Some(paintable) = item.thumbnail() {
        let picture = gtk::Picture::for_paintable(&paintable);
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_vexpand(true);
        frame.append(&picture);
    } else {
        let icon = gtk::Image::from_icon_name(item.file().kind.icon_name());
        icon.set_pixel_size(crate::appearance::scaled(64));
        icon.set_vexpand(true);
        icon.add_css_class("dimmed");
        frame.append(&icon);
    }
    view.imp().detail_preview.replace(Some(frame.clone()));
    frame.upcast()
}

fn caption_label(caption: &str) -> gtk::Widget {
    let label = gtk::Label::builder()
        .label(caption)
        .wrap(true)
        .xalign(0.0)
        .selectable(true)
        .build();
    label.add_css_class("dimmed");
    label.upcast()
}

// An image opens in the viewer, video and audio play in the preview, and a document opens in
// another app.
fn open_button(view: &RoomFilesView, item: &FileObject) -> gtk::Button {
    let open_label = match item.file().kind {
        FileKind::Video | FileKind::Audio => gettextrs::gettext("Play"),
        FileKind::Image | FileKind::Gif | FileKind::Document => gettextrs::gettext("Open"),
    };
    let open = gtk::Button::with_label(&open_label);
    open.add_css_class("suggested-action");
    open.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[weak]
        item,
        move |button| {
            button.set_sensitive(false);
            super::media::open(&view, &item, button);
        }
    ));
    open
}

// The details pane has Show in Conversation. A local echo that still uploads has no event ID.
// Its actions are disabled, with a reason.
fn conversation_actions(view: &RoomFilesView, item: &FileObject) -> gtk::Widget {
    let box_ = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();

    let event_id = item.file().event_id.clone();
    for (button, action) in conversation_buttons() {
        if let Some(event_id) = &event_id {
            button.connect_clicked(glib::clone!(
                #[weak]
                view,
                #[strong]
                event_id,
                #[strong(rename_to = item)]
                item,
                move |_| view.invoke(action, &event_id, &item)
            ));
        } else {
            button.set_sensitive(false);
            button.set_tooltip_text(Some(&gettextrs::gettext("Still sending")));
        }
        box_.append(&button);
    }

    box_.upcast()
}

/// Quote in composer and Start a thread, with no handler yet.
pub(super) fn conversation_buttons() -> [(gtk::Button, Action); 2] {
    let button = |label: String, icon: &str| {
        let content = adw::ButtonContent::builder()
            .label(&label)
            .icon_name(icon)
            .halign(gtk::Align::Start)
            .build();
        let button = gtk::Button::builder().child(&content).build();
        button.add_css_class("flat");
        button
    };
    [
        (
            button(
                gettextrs::gettext("Quote in composer"),
                "mail-reply-sender-symbolic",
            ),
            Action::Quote,
        ),
        (
            button(
                gettextrs::gettext("Start a thread"),
                "mail-reply-all-symbolic",
            ),
            Action::Thread,
        ),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Jump,
    Quote,
    Thread,
}

/// Audio has no video and the player shows its bar over an empty frame. Plays only in `asked_in`,
/// the frame of the file that asked, while that frame is on screen. Another file or a closed
/// panel never plays something that has no controls in sight.
pub(super) fn play_in_preview(
    view: &RoomFilesView,
    path: &std::path::Path,
    asked_in: Option<&gtk::Box>,
) {
    let Some(frame) = view.imp().detail_preview.borrow().clone() else {
        return;
    };
    if asked_in != Some(&frame) || !frame.is_mapped() {
        return;
    }
    crate::support::widgets::empty_box(&frame);
    let player = crate::player::Player::default();
    player.set_vexpand(true);
    player.set_file(Some(&gio::File::for_path(path)));
    player.play();
    frame.append(&player);
}

// Reserved so the panel doesn't jump as different files are selected.
const PREVIEW_PX: i32 = 180;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::RoomFile;

    #[test]
    fn late_download_skips_other_frame() {
        skip_without_gtk!();
        let view = RoomFilesView::default();
        let (asked, now) = (gtk::Box::default(), gtk::Box::default());
        view.imp().detail_preview.replace(Some(now.clone()));
        play_in_preview(&view, std::path::Path::new("/tmp/clip.mp4"), Some(&asked));
        assert!(now.first_child().is_none(), "other file's frame empty");
    }

    fn file(kind: FileKind) -> RoomFile {
        RoomFile {
            event_id: Some("$1:example.org".to_owned()),
            sender: "Alice".to_owned(),
            sender_id: "@alice:example.org".to_owned(),
            timestamp_ms: 1_700_000_000_000,
            kind,
            file_name: "clip.mp4".to_owned(),
            mime: Some("video/mp4".to_owned()),
            size: Some(2048),
            caption: None,
            source: matrix_sdk::ruma::events::room::MediaSource::Plain(
                matrix_sdk::ruma::OwnedMxcUri::from("mxc://hs/a"),
            ),
            thumbnail_source: None,
            dimensions: None,
            duration: None,
            voice: false,
            sticker: false,
        }
    }

    #[test]
    fn uploading_file_disables_conversation_actions() {
        skip_without_gtk!();
        let mut pending = file(FileKind::Image);
        pending.event_id = None;
        let view = RoomFilesView::default();
        let actions = conversation_actions(&view, &FileObject::new(pending));

        let mut child = actions.first_child();
        let mut seen = 0;
        while let Some(button) = child {
            assert!(!button.is_sensitive());
            assert!(button.tooltip_text().is_some_and(|t| !t.is_empty()));
            seen += 1;
            child = button.next_sibling();
        }
        assert_eq!(seen, 2, "quote and thread");
    }

    #[test]
    fn sent_file_offers_both_actions() {
        skip_without_gtk!();
        let view = RoomFilesView::default();
        let actions = conversation_actions(&view, &FileObject::new(file(FileKind::Image)));

        let mut child = actions.first_child();
        let mut seen = 0;
        while let Some(button) = child {
            assert!(button.is_sensitive());
            seen += 1;
            child = button.next_sibling();
        }
        assert_eq!(seen, 2);
    }
}
