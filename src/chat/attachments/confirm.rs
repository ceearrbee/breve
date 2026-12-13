//! Confirm dialog that previews a batch of attachments before they're sent.
//! GIFs animate here, while the file chooser shows only one still frame.

use super::super::media::scaled_to;
use super::staged::{dialog_heading, send_label, ConfirmTarget, Source, Staged};
use super::*;
use matrix_sdk::ruma::OwnedEventId;

const THUMB: i32 = 96;
const SINGLE_PREVIEW: i32 = 220;
// Larger files show the type icon, as reading one whole into memory is too costly for a tile.
const PREVIEW_MAX_BYTES: u64 = 32 * 1024 * 1024;

impl super::super::ChatView {
    pub(in crate::chat) fn confirm_and_send_attachments(&self, batch: Vec<Staged>) {
        self.confirm_batch(batch, &ConfirmTarget::Message);
    }

    pub(in crate::chat) fn confirm_batch(&self, batch: Vec<Staged>, target: &ConfirmTarget) {
        if batch.is_empty() || self.refuses_sends() {
            return;
        }
        let target = target.clone();
        let batch = std::rc::Rc::new(std::cell::RefCell::new(batch));
        let single = batch.borrow().len() == 1;
        let count = batch.borrow().len();
        let room = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(crate::models::RoomObject::display_name)
            .unwrap_or_default();
        let form = crate::support::dialog::Form::new(
            &dialog_heading(&target, count),
            &room,
            &send_label(&target, count),
        );
        form.action.set_sensitive(true);
        form.host_pages();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(12)
            .margin_bottom(24)
            .margin_start(12)
            .margin_end(12)
            .halign(gtk::Align::Center)
            .build();
        let captioned = single && target == ConfirmTarget::Message;
        let caption_entry = captioned.then(|| {
            let entry = gtk::Entry::new();
            entry.set_placeholder_text(Some(&gettextrs::gettext("Add a caption (optional)")));
            entry.set_input_hints(crate::support::widgets::PROSE);
            entry.set_activates_default(true);
            entry.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
                "Caption",
            ))]);
            entry
        });

        if single {
            let name = gtk::Label::builder()
                .label(batch.borrow()[0].name.as_str())
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .build();
            let preview = gtk::Box::new(gtk::Orientation::Vertical, 8);
            fill_single(self, &preview, &batch, &name);
            content.append(&preview);
            content.append(&name);
        } else {
            content.append(&batch_preview(self, &form.title, &form.action, &batch));
        }
        if let Some(entry) = &caption_entry {
            content.append(entry);
        }
        form.set_body(&content);
        super::confirm_keys::arm(&form.dialog, &form.action);

        // Document-portal copies live in the media cache. Hold them so the age sweep skips
        // them while the dialog is open.
        let holds: Vec<_> = batch
            .borrow()
            .iter()
            .filter_map(|staged| match &staged.source {
                Source::File(path) => Some(crate::support::paths::hold_media(path)),
                Source::Remote(..) => None,
            })
            .collect();
        let dialog = form.dialog.downgrade();
        let asked_for = self.timeline_key();
        form.action
            .connect_clicked(weak!(self as view, move |send| {
                // By now the view may show another room or thread, so don't send there.
                if view.timeline_key() != asked_for {
                    send.set_sensitive(false);
                    if let Some(dialog) = dialog.upgrade() {
                        dialog.close();
                    }
                    crate::support::widgets::toast_near(
                        &view,
                        &gettextrs::gettext("The conversation changed, so nothing was sent."),
                    );
                    return;
                }
                // Closing is asynchronous, so a second Enter must not send again.
                send.set_sensitive(false);
                if let Some(dialog) = dialog.upgrade() {
                    dialog.close();
                }
                let caption = caption_entry
                    .as_ref()
                    .map(|entry| entry.text().trim().to_owned())
                    .filter(|caption| !caption.is_empty());
                let files = batch.borrow().clone();
                view.accept_within_limit(files, target.clone(), caption);
            }));
        let holds = std::cell::RefCell::new(Some(holds));
        form.dialog.connect_closed(move |_| drop(holds.take()));
        form.dialog.present(Some(self));
    }
}

impl super::super::ChatView {
    pub(in crate::chat) fn timeline_key(&self) -> (String, Option<String>) {
        let imp = self.imp();
        let room = imp
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::room_id)
            .unwrap_or_default();
        let thread = imp.thread_root.borrow().as_ref().map(ToString::to_string);
        (room, thread)
    }

    fn accept_within_limit(
        &self,
        files: Vec<Staged>,
        target: ConfirmTarget,
        caption: Option<String>,
    ) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let asked_for = self.timeline_key();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::media::max_upload_size(&room.client()).await },
            move |view, limit| {
                if view.timeline_key() == asked_for {
                    view.send_within_limit(&files, &target, caption.as_deref(), limit);
                } else {
                    crate::support::widgets::toast_near(
                        view,
                        &gettextrs::gettext("The conversation changed, so nothing was sent."),
                    );
                }
            },
        );
    }

    /// Puts the reply on the first file sent, as Element does. The reply stays if none goes out.
    pub(in crate::chat) fn send_within_limit(
        &self,
        files: &[Staged],
        target: &ConfirmTarget,
        caption: Option<&str>,
        limit: Option<u64>,
    ) {
        if self.refuses_sends() {
            return;
        }
        let mut reply_waits = matches!(target, ConfirmTarget::Message | ConfirmTarget::Sticker);
        for file in files {
            if too_large(file, limit) {
                let limit = crate::matrix::format_size(limit.unwrap_or_default());
                crate::support::widgets::toast_near(
                    self,
                    &gettextrs::gettext("{name} is larger than your homeserver allows ({limit})")
                        .replace("{name}", &file.name)
                        .replace("{limit}", &limit),
                );
                continue;
            }
            let reply = if std::mem::take(&mut reply_waits) {
                self.take_reply()
            } else {
                None
            };
            self.accept_staged(file, target, caption.map(str::to_owned), reply);
        }
    }

    fn accept_staged(
        &self,
        file: &Staged,
        target: &ConfirmTarget,
        caption: Option<String>,
        in_reply_to: Option<OwnedEventId>,
    ) {
        match (target, &file.source) {
            (ConfirmTarget::Message, Source::File(path)) => {
                self.send_command(TimelineCommand::SendAttachment {
                    path: path.clone(),
                    mime: file.mime.clone(),
                    caption,
                    in_reply_to,
                    clean: crate::settings::STRIP_IMAGE_METADATA.get(),
                });
            }
            (ConfirmTarget::Sticker, Source::Remote(uri, info)) => {
                self.send_sticker_reply(&file.name, uri, info, in_reply_to);
            }
            (ConfirmTarget::React(id), Source::File(path)) => {
                self.react_with_file(id.clone(), path.clone(), file.mime.clone());
            }
            // No code path creates a sticker from a file or a reaction from remote media.
            _ => tracing::warn!("staged item does not match accepted kinds"),
        }
    }
}

fn too_large(file: &Staged, limit: Option<u64>) -> bool {
    matches!(file.source, Source::File(_)) && limit.is_some_and(|limit| file.size > limit)
}

fn can_preview_image(file: &Staged) -> bool {
    file.is_image() && file.size <= PREVIEW_MAX_BYTES
}

// Decodes at 3x the tile size, for wide images and high-DPI screens.
fn preview_edge(max: Option<i32>) -> i32 {
    max.unwrap_or(THUMB) * 3
}

fn single_preview(view: &super::super::ChatView, file: &Staged) -> gtk::Box {
    let preview = gtk::Box::new(gtk::Orientation::Vertical, 4);
    preview.set_halign(gtk::Align::Center);
    if can_preview_image(file) {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::ScaleDown);
        picture.set_can_shrink(true);
        picture.set_size_request(-1, SINGLE_PREVIEW);
        picture.add_css_class("attach-preview");
        load_paintable(view, &picture, file, Some(SINGLE_PREVIEW));
        preview.append(&picture);
    } else if let Some(player) = super::playback::plays(file)
        .then(|| super::playback::preview(file, (SINGLE_PREVIEW * 16 / 9, SINGLE_PREVIEW)))
        .flatten()
    {
        preview.append(&player);
    } else {
        preview.append(&content_icon(file, 56));
    }
    if let Some(label) = file.size_label() {
        let size = gtk::Label::new(Some(&label));
        size.add_css_class("dimmed");
        size.add_css_class("caption");
        preview.append(&size);
    }
    preview
}

fn fill_single(
    view: &super::super::ChatView,
    preview: &gtk::Box,
    batch: &std::rc::Rc<std::cell::RefCell<Vec<Staged>>>,
    name: &gtk::Label,
) {
    crate::support::widgets::empty_box(preview);
    let Some(file) = batch.borrow().first().cloned() else {
        return;
    };
    preview.append(&single_preview(view, &file));
    if super::crop_staged::crops(&file) {
        let crop = super::crop_staged::button(
            &file,
            batch,
            false,
            glib::clone!(
                #[weak]
                view,
                #[weak]
                preview,
                #[weak]
                name,
                #[weak]
                batch,
                move |new| {
                    name.set_label(&new.name);
                    fill_single(&view, &preview, &batch, &name);
                }
            ),
        );
        crop.set_halign(gtk::Align::Center);
        preview.append(&crop);
    }
    if super::trim_staged::trims(&file) {
        let trim = super::trim_staged::button(
            &file,
            batch,
            glib::clone!(
                #[weak]
                view,
                #[weak]
                preview,
                #[weak]
                name,
                #[weak]
                batch,
                move |new| {
                    name.set_label(&new.name);
                    fill_single(&view, &preview, &batch, &name);
                }
            ),
        );
        trim.set_halign(gtk::Align::Center);
        preview.append(&trim);
    }
}

fn batch_preview(
    view: &super::super::ChatView,
    title: &adw::WindowTitle,
    send: &gtk::Button,
    batch: &std::rc::Rc<std::cell::RefCell<Vec<Staged>>>,
) -> gtk::ScrolledWindow {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_margin_bottom(4);
    for (index, file) in batch.borrow().iter().enumerate() {
        row.append(&thumbnail_cell(view, title, send, batch, file, index));
    }
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_child(Some(&row));
    scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    scroller.set_min_content_height(THUMB + 56);
    scroller.set_propagate_natural_width(true);
    scroller
}

fn thumbnail_cell(
    view: &super::super::ChatView,
    title: &adw::WindowTitle,
    send: &gtk::Button,
    batch: &std::rc::Rc<std::cell::RefCell<Vec<Staged>>>,
    file: &Staged,
    index: usize,
) -> gtk::Box {
    let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
    cell.set_width_request(THUMB);

    let overlay = gtk::Overlay::new();
    if can_preview_image(file) {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_size_request(THUMB, THUMB);
        picture.add_css_class("attach-preview");
        load_paintable(view, &picture, file, None);
        overlay.set_child(Some(&picture));
    } else {
        let icon = content_icon(file, 48);
        icon.set_size_request(THUMB, THUMB);
        overlay.set_child(Some(&icon));
    }

    let remove = gtk::Button::from_icon_name("window-close-symbolic");
    remove.set_halign(gtk::Align::End);
    remove.set_valign(gtk::Align::Start);
    remove.add_css_class("circular");
    remove.add_css_class("osd");
    remove.set_tooltip_text(Some(&gettextrs::gettext("Don't send this file")));
    remove.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Don't send this file",
    ))]);
    // An index shifts as the batch shrinks, so this keys on the source.
    let source = file.source.clone();
    remove.connect_clicked(glib::clone!(
        #[weak]
        cell,
        #[weak]
        title,
        #[weak]
        send,
        #[strong]
        batch,
        move |_| {
            batch.borrow_mut().retain(|file| file.source != source);
            cell.set_visible(false);
            let left = batch.borrow().len();
            title.set_title(&dialog_heading(&ConfirmTarget::Message, left));
            send.set_label(&send_label(&ConfirmTarget::Message, left));
            send.set_sensitive(left > 0);
            // Focus sat on the removed button, so it moves to Send and Enter sends the rest.
            send.grab_focus();
        }
    ));
    overlay.add_overlay(&remove);
    if super::crop_staged::crops(file) {
        let crop = super::crop_staged::button(
            file,
            batch,
            true,
            glib::clone!(
                #[weak]
                view,
                #[weak]
                cell,
                #[weak]
                title,
                #[weak]
                send,
                #[weak]
                batch,
                move |new| {
                    let Some(row) = cell.parent().and_downcast::<gtk::Box>() else {
                        return;
                    };
                    let fresh = thumbnail_cell(&view, &title, &send, &batch, &new, index);
                    row.insert_child_after(&fresh, Some(&cell));
                    row.remove(&cell);
                }
            ),
        );
        crop.set_halign(gtk::Align::Start);
        crop.set_valign(gtk::Align::End);
        overlay.add_overlay(&crop);
    }
    cell.append(&overlay);

    let name = gtk::Label::new(Some(&file.name));
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    name.set_max_width_chars(12);
    name.add_css_class("caption");
    cell.append(&name);
    if let Some(label) = file.size_label() {
        let size = gtk::Label::new(Some(&label));
        size.add_css_class("dimmed");
        size.add_css_class("caption");
        cell.append(&size);
    }
    cell.set_widget_name(&format!("attach-cell-{index}"));
    cell
}

fn content_icon(file: &Staged, pixels: i32) -> gtk::Image {
    let icon = gio::content_type_get_icon(&file.mime);
    let image = gtk::Image::from_gicon(&icon);
    image.set_pixel_size(crate::appearance::scaled(pixels));
    image.add_css_class("dimmed");
    image
}

// Decodes off the GTK thread. With `max`, sets the scaled size first to avoid a layout jump.
fn load_paintable(
    view: &super::super::ChatView,
    picture: &gtk::Picture,
    file: &Staged,
    max: Option<i32>,
) {
    let source = file.source.clone();
    let animated = file.is_animated();
    let room = view.imp().room.borrow().as_ref().and_then(RoomObject::room);
    // Plain weak ref. `#[weak]` in an async block keeps the `gtk::Picture`, and its dialog, alive
    // for the whole body, but a closed dialog must free at once.
    let weak = picture.downgrade();
    glib::spawn_future_local(async move {
        let Some(bytes) = read_source(source, room).await else {
            return;
        };
        let paintable = if animated {
            let motion = crate::appearance::motion_allowed();
            crate::models::animated_paintable_from_bytes(glib::Bytes::from(&bytes), motion).await
        } else {
            None
        };
        let paintable = match paintable {
            Some(paintable) => Some(paintable),
            None => crate::models::decode_paintable_capped(bytes, preview_edge(max)).await,
        };
        let (Some(paintable), Some(picture)) = (paintable, weak.upgrade()) else {
            return;
        };
        if let Some(max) = max {
            let (width, height) = scaled_to(
                paintable.intrinsic_width(),
                paintable.intrinsic_height(),
                max * 3,
                max,
            );
            picture.set_size_request(width, height);
        }
        picture.set_paintable(Some(&paintable));
    });
}

// Remote items go through the SDK media path to share its cache and rate limit.
async fn read_source(source: Source, room: Option<matrix_sdk::Room>) -> Option<Vec<u8>> {
    match source {
        Source::File(path) => crate::support::runtime::spawn_blocking_tokio(move || {
            read_bounded(&path, PREVIEW_MAX_BYTES)
        })
        .await
        .unwrap_or_default(),
        Source::Remote(uri, _) => {
            let client = room?.client();
            crate::support::runtime::spawn_tokio(async move {
                crate::chat::stickers::fetch_bytes(&client, &uri).await.ok()
            })
            .await
            .unwrap_or_default()
        }
    }
}

// Reads at most `max + 1` bytes, which stops a file that grew after staging from filling memory.
fn read_bounded(path: &std::path::Path, max: u64) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn thread_or_room_own_timeline() {
        skip_without_gtk!();
        let (view, _asked) = crate::chat::tests::view_with_command();
        let room: RoomObject = glib::Object::builder()
            .property("room-id", "!a:example.org")
            .build();
        view.imp().room.replace(Some(room));
        let room_key = view.timeline_key();
        assert_eq!(room_key, ("!a:example.org".to_owned(), None));
        let thread = OwnedEventId::try_from("$t:example.org").expect("an event id");
        view.imp().thread_root.replace(Some(thread));
        assert_ne!(view.timeline_key(), room_key);
    }

    fn file(name: &str, mime: &str) -> Staged {
        Staged {
            source: Source::File(PathBuf::from("/tmp").join(name)),
            mime: mime.to_owned(),
            name: name.to_owned(),
            size: 2048,
        }
    }

    #[test]
    fn file_over_limit_too_large() {
        let staged = file("a.bin", "application/octet-stream");
        assert!(too_large(&staged, Some(2047)));
        assert!(!too_large(&staged, Some(2048)));
        assert!(!too_large(&staged, None));
        let uri = matrix_sdk::ruma::OwnedMxcUri::from("mxc://example.org/abc");
        let info = matrix_sdk::ruma::events::room::ImageInfo::new();
        let mut sticker = Staged::from_sticker("s", &uri, &info);
        sticker.size = 1_000_000;
        assert!(!too_large(&sticker, Some(1)));
    }

    fn sized(name: &str, size: u64) -> Staged {
        Staged {
            size,
            ..file(name, "application/octet-stream")
        }
    }

    #[test]
    fn reply_kept_when_too_large() {
        skip_without_gtk!();
        let (view, mut rx) = crate::chat::tests::view_with_command();
        let target = matrix_sdk::ruma::owned_event_id!("$target:example.org");
        view.imp().composer.replying.replace(Some(target.clone()));

        let files = [sized("a.bin", 500), sized("b.bin", 600)];
        view.send_within_limit(&files, &ConfirmTarget::Message, None, Some(100));

        assert_eq!(*view.imp().composer.replying.borrow(), Some(target));
        assert!(rx.try_recv().is_err(), "oversize file");
    }

    #[test]
    fn reply_goes_with_first_file() {
        skip_without_gtk!();
        let (view, mut rx) = crate::chat::tests::view_with_command();
        let target = matrix_sdk::ruma::owned_event_id!("$target:example.org");
        view.imp().composer.replying.replace(Some(target.clone()));

        let files = [
            sized("big.bin", 500),
            sized("one.bin", 10),
            sized("two.bin", 20),
        ];
        view.send_within_limit(&files, &ConfirmTarget::Message, None, Some(100));

        let mut replies = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let TimelineCommand::SendAttachment { in_reply_to, .. } = command {
                replies.push(in_reply_to);
            }
        }
        assert_eq!(replies, vec![Some(target), None], "one, then two");
        assert!(view.imp().composer.replying.borrow().is_none());
    }

    #[test]
    fn preview_reads_up_to_limit() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("photo.bin");
        std::fs::write(&path, vec![7u8; 100]).expect("a file");
        assert_eq!(read_bounded(&path, 100).map(|bytes| bytes.len()), Some(100));
        assert_eq!(read_bounded(&path, 200).map(|bytes| bytes.len()), Some(100));
        assert!(read_bounded(&path, 99).is_none(), "one byte over");
        assert!(read_bounded(&dir.path().join("none"), 100).is_none());
    }

    #[test]
    fn file_over_preview_limit_icon() {
        let mut photo = file("big.png", "image/png");
        photo.size = PREVIEW_MAX_BYTES;
        assert!(can_preview_image(&photo));
        photo.size = PREVIEW_MAX_BYTES + 1;
        assert!(!can_preview_image(&photo));
        assert!(!can_preview_image(&file("notes.pdf", "application/pdf")));
    }

    #[test]
    fn preview_decodes_at_tile_size() {
        assert_eq!(preview_edge(None), THUMB * 3);
        assert_eq!(preview_edge(Some(SINGLE_PREVIEW)), SINGLE_PREVIEW * 3);
        assert!(preview_edge(None) < 1280, "inline cap");
    }

    fn cells(scroller: &gtk::ScrolledWindow) -> Vec<gtk::Widget> {
        let row = scroller
            .child()
            .and_downcast::<gtk::Viewport>()
            .and_then(|viewport| viewport.child())
            .expect("row");
        let mut cells = Vec::new();
        let mut next = row.first_child();
        while let Some(cell) = next {
            next = cell.next_sibling();
            cells.push(cell);
        }
        cells
    }

    #[test]
    fn single_preview_image_or_icon() {
        skip_without_gtk!();
        let view = super::super::ChatView::default();
        let preview = single_preview(&view, &file("cat.png", "image/png"));
        let picture = preview.first_child().expect("picture");
        assert!(picture.is::<gtk::Picture>());
        assert!(picture.has_css_class("attach-preview"));

        let other = single_preview(&view, &file("notes.pdf", "application/pdf"));
        assert!(other.first_child().expect("icon").is::<gtk::Image>());
    }

    #[test]
    fn only_still_pictures_offer_crop() {
        skip_without_gtk!();
        let view = super::super::ChatView::default();
        let crop_count = |name: &str, mime: &str| {
            let batch = std::rc::Rc::new(std::cell::RefCell::new(vec![file(name, mime)]));
            let (preview, label) = (
                gtk::Box::new(gtk::Orientation::Vertical, 0),
                gtk::Label::new(None),
            );
            fill_single(&view, &preview, &batch, &label);
            let mut buttons = 0;
            let mut child = preview.first_child();
            while let Some(widget) = child {
                buttons += usize::from(widget.is::<gtk::Button>());
                child = widget.next_sibling();
            }
            buttons
        };
        assert_eq!(crop_count("cat.png", "image/png"), 1);
        assert_eq!(crop_count("cat.gif", "image/gif"), 0);
        assert_eq!(crop_count("notes.pdf", "application/pdf"), 0);
    }

    #[test]
    fn crop_plain_button() {
        skip_without_gtk!();
        let view = super::super::ChatView::default();
        let batch = std::rc::Rc::new(std::cell::RefCell::new(vec![file("cat.png", "image/png")]));
        let (preview, label) = (
            gtk::Box::new(gtk::Orientation::Vertical, 0),
            gtk::Label::new(None),
        );
        fill_single(&view, &preview, &batch, &label);
        let mut found = 0;
        let mut stack = vec![preview.upcast::<gtk::Widget>()];
        while let Some(widget) = stack.pop() {
            if widget.is::<gtk::Button>() {
                found += 1;
                assert!(!widget.has_css_class("pill"), "no pill");
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        assert_eq!(found, 1);
    }

    #[test]
    fn sticker_preview_states_no_size() {
        skip_without_gtk!();
        let uri = matrix_sdk::ruma::mxc_uri!("mxc://example.org/sticker").to_owned();
        let mut info = matrix_sdk::ruma::events::room::ImageInfo::new();
        info.mimetype = Some("image/png".to_owned());
        let sticker = Staged::from_sticker("Wave", &uri, &info);
        let view = super::super::ChatView::default();
        let preview = single_preview(&view, &sticker);
        let picture = preview.first_child().expect("picture");
        assert!(picture.is::<gtk::Picture>());
        assert!(picture.next_sibling().is_none());
    }

    #[test]
    fn batch_preview_cell_per_file() {
        skip_without_gtk!();
        let batch = std::rc::Rc::new(std::cell::RefCell::new(vec![
            file("one.png", "image/png"),
            file("two.jpg", "image/jpeg"),
            file("three.pdf", "application/pdf"),
        ]));
        let form = crate::support::dialog::Form::new(
            &dialog_heading(&ConfirmTarget::Message, 3),
            "",
            &send_label(&ConfirmTarget::Message, 3),
        );
        let view = super::super::ChatView::default();
        let scroller = batch_preview(&view, &form.title, &form.action, &batch);
        assert_eq!(cells(&scroller).len(), 3);
    }

    #[test]
    fn removing_thumbnail_shrinks_batch() {
        skip_without_gtk!();
        let batch = std::rc::Rc::new(std::cell::RefCell::new(vec![
            file("one.png", "image/png"),
            file("two.jpg", "image/jpeg"),
        ]));
        let form = crate::support::dialog::Form::new(
            &dialog_heading(&ConfirmTarget::Message, 2),
            "",
            &send_label(&ConfirmTarget::Message, 2),
        );
        form.action.set_sensitive(true);
        let view = super::super::ChatView::default();
        let scroller = batch_preview(&view, &form.title, &form.action, &batch);

        let cell = cells(&scroller).remove(0);
        remove_button(&cell).emit_clicked();

        assert_eq!(batch.borrow().len(), 1);
        assert_eq!(batch.borrow()[0].name, "two.jpg");
        assert!(!cell.is_visible());
        assert_eq!(form.title.title(), "Send File");
        assert_eq!(form.action.label().as_deref(), Some("Send"));

        let cell = cells(&scroller).remove(1);
        remove_button(&cell).emit_clicked();
        assert!(batch.borrow().is_empty());
        assert!(!form.action.is_sensitive());
    }

    fn remove_button(cell: &gtk::Widget) -> gtk::Button {
        let overlay = cell.first_child().expect("overlay");
        let mut child = overlay.first_child();
        while let Some(widget) = child {
            if widget.tooltip_text().as_deref() == Some("Don't send this file") {
                return widget.downcast().expect("a button");
            }
            child = widget.next_sibling();
        }
        panic!("no remove button");
    }

    #[test]
    fn each_still_thumbnail_offers_crop() {
        skip_without_gtk!();
        let batch = std::rc::Rc::new(std::cell::RefCell::new(vec![
            file("one.png", "image/png"),
            file("two.gif", "image/gif"),
        ]));
        let form = crate::support::dialog::Form::new("Send Files", "", "Send");
        let view = super::super::ChatView::default();
        let scroller = batch_preview(&view, &form.title, &form.action, &batch);
        let crops = |cell: &gtk::Widget| {
            let overlay = cell.first_child().expect("overlay");
            let mut child = overlay.first_child();
            let mut found = false;
            while let Some(widget) = child {
                found |= widget.tooltip_text().as_deref() == Some("Crop");
                child = widget.next_sibling();
            }
            found
        };
        let cells = cells(&scroller);
        assert!(crops(&cells[0]));
        assert!(!crops(&cells[1]), "animation");
    }
}
