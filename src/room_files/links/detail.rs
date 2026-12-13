//! Details pane of a link: the URL preview and the messages that sent it.
//! The preview comes from the homeserver and only where the room allows previews.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::item::LinkObject;
use crate::matrix::{LinkShare, RoomLink};
use crate::room_files::{Action, FileTarget, RoomFilesView};

// Reserved so the pane doesn't jump.
const PREVIEW_PX: i32 = 180;
const MAX_PREVIEW_EDGE: i32 = 256;
const SHOWN_SHARES: usize = 50;

pub(super) fn show(view: &RoomFilesView, item: &LinkObject) {
    let imp = view.imp();
    let link = item.link();
    imp.detail_link.replace(Some(link.url.clone()));
    let box_ = imp.detail_box.get();
    crate::support::widgets::empty_box(&box_);

    let frame = preview_frame(item);
    let title = wrapped_label(&["title-4"]);
    let description = wrapped_label(&["dimmed"]);
    let address = wrapped_label(&["caption", "monospace"]);
    address.set_label(&link.url);
    address.set_selectable(true);
    address.set_wrap_mode(gtk::pango::WrapMode::Char);
    address.set_visible(true);
    box_.append(&frame);
    box_.append(&title);
    box_.append(&description);
    box_.append(&address);
    box_.append(&link_buttons(view, link));
    box_.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    box_.append(&shares_heading(link));
    box_.append(&shares_list(view, link));
    box_.append(&conversation_actions(view, link));
    imp.split.set_show_sidebar(true);
    fetch_preview(view, item, &frame, &title, &description);
}

fn preview_frame(item: &LinkObject) -> gtk::Box {
    let frame = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .height_request(PREVIEW_PX)
        .build();
    frame.add_css_class("file-preview");
    item.find_thumbnail();
    set_thumbnail_image(&frame, item.thumbnail());
    frame
}

fn set_thumbnail_image(frame: &gtk::Box, picture: Option<gtk::gdk::Paintable>) {
    crate::support::widgets::empty_box(frame);
    if let Some(paintable) = picture {
        let picture = gtk::Picture::for_paintable(&paintable);
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_vexpand(true);
        frame.append(&picture);
    } else {
        let icon = gtk::Image::from_icon_name("web-browser-symbolic");
        icon.set_pixel_size(crate::appearance::scaled(64));
        icon.set_vexpand(true);
        icon.add_css_class("dimmed");
        frame.append(&icon);
    }
}

fn wrapped_label(classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .visible(false)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

fn link_buttons(view: &RoomFilesView, link: &RoomLink) -> gtk::Box {
    let row = gtk::Box::builder().spacing(6).homogeneous(true).build();
    let open = gtk::Button::with_mnemonic(&gettextrs::gettext("_Open"));
    open.add_css_class("suggested-action");
    let copy = gtk::Button::with_mnemonic(&gettextrs::gettext("_Copy Link"));
    let url = link.url.clone();
    open.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[strong]
        url,
        move |_| crate::support::uri::open_link_from(&view, &url)
    ));
    let url = link.url.clone();
    copy.connect_clicked(weak!(view, move |_| super::factory::copy(&view, &url)));
    row.append(&open);
    row.append(&copy);
    row
}

fn shares_heading(link: &RoomLink) -> gtk::Label {
    let n = u32::try_from(link.shares.len()).unwrap_or(u32::MAX);
    let text = gettextrs::ngettext("Sent in {n} message", "Sent in {n} messages", n)
        .replace("{n}", &n.to_string());
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    label.add_css_class("heading");
    label
}

fn shares_list(view: &RoomFilesView, link: &RoomLink) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let mut shares: Vec<&LinkShare> = link.shares.iter().collect();
    shares.sort_by_key(|share| std::cmp::Reverse(share.timestamp_ms));
    for share in shares.into_iter().take(SHOWN_SHARES) {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&share.sender))
            .subtitle(glib::markup_escape_text(&share_line(share)))
            .subtitle_lines(2)
            .activatable(true)
            .tooltip_text(gettextrs::gettext("Show in conversation"))
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let (share, link) = (share.clone(), link.clone());
        row.connect_activated(weak!(view, move |_| invoke(
            &view,
            Action::Jump,
            &share,
            &link
        )));
        list.append(&row);
    }
    list
}

fn share_line(share: &LinkShare) -> String {
    let date = crate::support::time::format_ms(share.timestamp_ms, "%e %B %Y");
    if share.body.is_empty() {
        date.trim().to_owned()
    } else {
        format!("{} · {}", date.trim(), share.body)
    }
}

fn conversation_actions(view: &RoomFilesView, link: &RoomLink) -> gtk::Box {
    let box_ = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    let Some(newest) = link.newest().cloned() else {
        return box_;
    };
    for (button, action) in crate::room_files::detail::conversation_buttons() {
        let (share, link) = (newest.clone(), link.clone());
        button.connect_clicked(weak!(view, move |_| invoke(&view, action, &share, &link)));
        box_.append(&button);
    }
    box_
}

pub(super) fn invoke(view: &RoomFilesView, action: Action, share: &LinkShare, link: &RoomLink) {
    view.run_action(
        action,
        FileTarget {
            event_id: share.event_id.clone(),
            sender: share.sender.clone(),
            body: link.url.clone(),
        },
    );
}

// Same rule as the timeline: the main setting plus the setting for encrypted rooms.
fn preview_room(view: &RoomFilesView) -> Option<matrix_sdk::Room> {
    let room = view.imp().room.borrow().clone()?;
    crate::chat::previews_allowed(&room).then_some(room)
}

// Only where the room allows previews. The pane ignores the result once it shows another link.
fn fetch_preview(
    view: &RoomFilesView,
    item: &LinkObject,
    frame: &gtk::Box,
    title: &gtk::Label,
    description: &gtk::Label,
) {
    let Some(room) = preview_room(view) else {
        return;
    };
    let url = item.link().url.clone();
    let (view, frame, title, description) = (
        view.downgrade(),
        frame.downgrade(),
        title.downgrade(),
        description.downgrade(),
    );
    let item = item.clone();
    let generation = crate::matrix::current_session_generation();
    glib::spawn_future_local(async move {
        let asked = url.clone();
        let fetched = crate::support::runtime::spawn_tokio_try(async move {
            if crate::matrix::previews_off_loaded(&room).await {
                return Ok(None);
            }
            crate::models::fetch_preview_data(&room.client(), asked).await
        })
        .await;
        let preview = match fetched {
            Ok(Some(preview)) => preview,
            Ok(None) => return,
            Err(error) => {
                tracing::debug!(%error, "link preview of the files browser: fetch failed");
                return;
            }
        };
        let picture = match preview.image_bytes {
            Some(bytes) => crate::models::decode_paintable_capped(bytes, MAX_PREVIEW_EDGE).await,
            None => None,
        };
        // The image cache outlives the session. Drop an answer that arrives after a sign-out.
        if !crate::matrix::session_is(generation) {
            return;
        }
        if let Some(picture) = &picture {
            crate::models::remember_preview_image(&url, picture);
            item.set_thumbnail(Some(picture.clone()));
        }
        let shows_this = view
            .upgrade()
            .is_some_and(|view| view.imp().detail_link.borrow().as_deref() == Some(url.as_str()));
        let (Some(frame), Some(title), Some(description)) =
            (frame.upgrade(), title.upgrade(), description.upgrade())
        else {
            return;
        };
        if !shows_this || frame.parent().is_none() {
            return;
        }
        if picture.is_some() {
            set_thumbnail_image(&frame, picture);
        }
        for (label, text) in [(&title, preview.title), (&description, preview.description)] {
            label.set_label(text.trim());
            label.set_visible(!text.trim().is_empty());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(body: &str) -> LinkShare {
        LinkShare {
            event_id: "$1".to_owned(),
            sender: "Ana".to_owned(),
            sender_id: "@alice:example.org".to_owned(),
            timestamp_ms: 1_700_000_000_000,
            body: body.to_owned(),
        }
    }

    // An encrypted room sends no preview request while its setting is off: the URL would leak.
    #[test]
    fn encrypted_preview_off_by_default() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        skip_without_gtk!();
        let made = std::sync::Arc::new(std::sync::Mutex::new(None));
        let keep = std::sync::Arc::clone(&made);
        crate::test_support::on_app_runtime(async move {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .mock_room_state_encryption()
                .encrypted()
                .mount()
                .await;
            let room = server
                .sync_joined_room(&client, matrix_sdk::ruma::room_id!("!e:localhost"))
                .await;
            let _ = room.latest_encryption_state().await;
            *keep.lock().expect("the room") = Some(room);
        });
        let room = made.lock().expect("the room").take().expect("a room");
        assert!(!crate::settings::URL_PREVIEW_ENCRYPTED.get());
        let view = RoomFilesView::default();
        view.imp().room.replace(Some(room));
        assert!(preview_room(&view).is_none());
    }

    #[test]
    fn share_line_adds_text() {
        assert!(share_line(&share("see this")).ends_with(" · see this"));
        assert!(!share_line(&share("")).contains('·'));
    }

    #[test]
    fn link_pane_lists_each_message() {
        skip_without_gtk!();
        let view = RoomFilesView::default();
        let link = RoomLink {
            url: "https://a.example/".to_owned(),
            shares: vec![share("one"), {
                let mut older = share("two");
                older.event_id = "$0".to_owned();
                older.timestamp_ms -= 1;
                older
            }],
        };
        show(&view, &LinkObject::new(link));
        assert!(view.imp().split.shows_sidebar());
        assert_eq!(
            view.imp().detail_link.borrow().as_deref(),
            Some("https://a.example/")
        );
        let list = view
            .imp()
            .detail_box
            .observe_children()
            .into_iter()
            .filter_map(Result::ok)
            .find_map(|child| child.downcast::<gtk::ListBox>().ok())
            .expect("the list of the messages");
        assert_eq!(list.observe_children().n_items(), 2);
    }
}
