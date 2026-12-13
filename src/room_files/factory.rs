//! Gallery cell and list row, both bound to the same [`FileObject`].
//! The thumbnail fetch starts only once the cell comes into view.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::item::{FileObject, CELL_PX};
use super::RoomFilesView;
use crate::support::widgets::{keep_bindings, keep_parts, kept_parts, list_item, unbind_all};

pub(super) fn grid(view: &RoomFilesView) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();

    factory.connect_setup(weak!(view, move |_, item| {
        let item = list_item(item);
        let cell = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .build();
        let thumb = Thumb::new(CELL_PX, 48);
        let show = show_button(&view, item);
        thumb.frame.add_overlay(&show);
        let name = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .max_width_chars(16)
            .width_request(CELL_PX)
            .css_classes(["caption"])
            .build();
        cell.append(&thumb.frame);
        cell.append(&name);
        super::row_menu::attach(&view, cell.upcast_ref(), item);
        item.set_child(Some(&cell));
        keep_parts(item, (thumb, name, show));
    }));

    factory.connect_bind(weak!(view, move |_, item| {
        let item = list_item(item);
        let (Some((thumb, name, show)), Some(file)) = (
            kept_parts::<(Thumb, gtk::Label, gtk::Button)>(item),
            item.item().and_downcast::<FileObject>(),
        ) else {
            return;
        };
        let shown = crate::support::chars::visible(&file.file().file_name);
        name.set_label(&shown);
        name.set_tooltip_text(Some(&shown));
        bind_thumbnail(&view, &file, &thumb, Some(&show), item);
    }));
    factory.connect_unbind(|_, item| unbind_all(list_item(item)));

    factory
}

pub(super) fn list(view: &RoomFilesView) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();

    factory.connect_setup(weak!(view, move |_, item| {
        let item = list_item(item);
        let row = FileRow::new();
        super::row_menu::attach(&view, row.root.upcast_ref(), item);
        item.set_child(Some(&row.root));
        keep_parts(item, row);
    }));

    factory.connect_bind(weak!(view, move |_, item| {
        let item = list_item(item);
        let (Some(row), Some(file)) = (
            kept_parts::<FileRow>(item),
            item.item().and_downcast::<FileObject>(),
        ) else {
            return;
        };
        row.name
            .set_label(&crate::support::chars::visible(&file.file().file_name));
        row.detail.set_label(&file.subtitle());
        bind_thumbnail(&view, &file, &row.thumb, None, item);
    }));
    factory.connect_unbind(|_, item| unbind_all(list_item(item)));

    factory
}

/// The kind icon with the thumbnail over it in one square. Cells keep their size as thumbnails
/// arrive. The picture hides until it has pixels.
#[derive(Clone)]
pub(super) struct Thumb {
    pub(super) frame: gtk::Overlay,
    pub(super) icon: gtk::Image,
    pub(super) picture: gtk::Picture,
}

impl Thumb {
    pub(super) fn new(edge: i32, icon_px: i32) -> Self {
        let picture = gtk::Picture::builder()
            .width_request(edge)
            .height_request(edge)
            .content_fit(gtk::ContentFit::Cover)
            .visible(false)
            .css_classes(["file-thumb"])
            .build();
        let icon = gtk::Image::builder()
            .pixel_size(icon_px)
            .css_classes(["dimmed"])
            .build();
        let frame = gtk::Overlay::builder()
            .width_request(edge)
            .height_request(edge)
            .valign(gtk::Align::Center)
            .child(&icon)
            .build();
        frame.add_overlay(&picture);
        Self {
            frame,
            icon,
            picture,
        }
    }
}

/// List row of the files and links lists: thumbnail, then name over a dim detail line.
#[derive(Clone)]
pub(super) struct FileRow {
    pub(super) root: gtk::Box,
    pub(super) thumb: Thumb,
    pub(super) name: gtk::Label,
    pub(super) detail: gtk::Label,
}

impl FileRow {
    pub(super) fn new() -> Self {
        let root = gtk::Box::builder()
            .spacing(10)
            .margin_start(8)
            .margin_end(8)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        let thumb = Thumb::new(ROW_PX, 24);
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        let name = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .build();
        let detail = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["dimmed", "caption"])
            .build();
        text.append(&name);
        text.append(&detail);
        root.append(&thumb.frame);
        root.append(&text);
        Self {
            root,
            thumb,
            name,
            detail,
        }
    }
}

// Only a gallery cell has `show`. A hidden file in the list keeps its icon.
fn bind_thumbnail(
    view: &RoomFilesView,
    file: &FileObject,
    thumb: &Thumb,
    show: Option<&gtk::Button>,
    item: &gtk::ListItem,
) {
    let Thumb { icon, picture, .. } = thumb;
    icon.set_icon_name(Some(file.file().kind.icon_name()));

    // `unbind_all` drops bindings on a recycle. Signal handlers would pile up per row on scroll.
    let mut bindings = vec![
        file.bind_property("thumbnail", picture, "paintable")
            .sync_create()
            .build(),
        file.bind_property("thumbnail", picture, "visible")
            .transform_to(|_, paintable: Option<gtk::gdk::Paintable>| {
                Some(paintable.is_some().to_value())
            })
            .sync_create()
            .build(),
    ];
    if let Some(show) = show {
        if let Some(label) = super::item::show_label(file.file().kind) {
            show.set_label(&label);
        }
        bindings.push(
            file.bind_property("hidden", show, "visible")
                .sync_create()
                .build(),
        );
    }
    keep_bindings(item, bindings);

    let room = view.imp().room.borrow().clone();
    if let Some(room) = room {
        file.ensure_thumbnail(&room);
    }
}

// Sits over a thumbnail the media preview settings hide. A click shows the file the cell holds at
// that time.
fn show_button(view: &RoomFilesView, item: &gtk::ListItem) -> gtk::Button {
    let show = gtk::Button::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .tooltip_text(gettextrs::gettext(
            "Hidden by your media settings. Click to show.",
        ))
        .visible(false)
        .build();
    show.add_css_class("osd");
    show.add_css_class("pill");
    show.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[weak]
        item,
        move |_| {
            let file = item.item().and_downcast::<FileObject>();
            let room = view.imp().room.borrow().clone();
            if let (Some(file), Some(room)) = (file, room) {
                file.show(&room);
            }
        }
    ));
    show
}

// Preview edge of the list row, in pixels.
const ROW_PX: i32 = 40;
