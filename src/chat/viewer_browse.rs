//! Browse a room's images and videos in the viewer, with a thumbnail strip at the bottom. Left and
//! Right step to the older and newer item, and the oldest is at the left.

use crate::support::generation::Generation;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio};
use matrix_sdk::Room;

use super::image_viewer::{build_viewer, Viewer, ViewerActions, Zoom};
use super::viewer_details::{toggles, ViewerDetails};
use crate::domain::media_preview::Gate;
use crate::matrix::{FileKind, RoomFile};
use crate::room_files::FileObject;

const SCAN: usize = 500;

const MAX_SEEKS: u32 = 20;

fn seeks_older(found: bool, next: Option<&str>, scans: u32) -> bool {
    !found && next.is_some() && scans < MAX_SEEKS
}

fn scans_for(event_id: &str) -> bool {
    !event_id.is_empty()
}

fn seeks_older_for(event_id: &str, found: bool, next: Option<&str>, scans: u32) -> bool {
    scans_for(event_id) && seeks_older(found, next, scans)
}
const NEAR: usize = 3;
// Longest image edge in px. The timeline decodes at 1280 px, which is soft at full size.
const VIEWER_EDGE: i32 = 4096;
const LOW_VIEWER_EDGE: i32 = 2048;

fn viewer_edge() -> i32 {
    if crate::support::performance::active() {
        LOW_VIEWER_EDGE
    } else {
        VIEWER_EDGE
    }
}

/// An image or video with an event, as an item with no event can't be found again.
pub(crate) fn in_viewer(file: &RoomFile) -> bool {
    (file.kind.is_image_or_gif() || file.kind == FileKind::Video) && file.event_id.is_some()
}

pub(crate) fn visual_media(mut files: Vec<RoomFile>) -> Vec<RoomFile> {
    files.retain(in_viewer);
    files.sort_by_key(|file| file.timestamp_ms);
    files
}

pub(crate) fn position_of(files: &[RoomFile], event_id: &str) -> Option<usize> {
    files
        .iter()
        .position(|file| file.event_id.as_deref() == Some(event_id))
}

pub(crate) fn step(at: usize, len: usize, delta: isize) -> Option<usize> {
    at.checked_add_signed(delta).filter(|next| *next < len)
}

pub(crate) fn wants_older(at: usize, complete: bool) -> bool {
    at < NEAR && !complete
}

// Declared size above which the viewer doesn't fetch an image into memory. An undeclared size
// passes, and the homeserver's upload limit is the real bound.
const IMAGE_MAX_BYTES: u64 = 100 * 1024 * 1024;

pub(crate) fn within_budget(file: &RoomFile) -> bool {
    !file.kind.is_image_or_gif() || file.size.is_none_or(|size| size <= IMAGE_MAX_BYTES)
}

/// Whether the first image quietly loads its original. This is false for a video or a GIF, which
/// animates in the row while the decoder keeps one frame. The row shows a WebP as a still.
pub(crate) fn quiet_original(file: &RoomFile) -> bool {
    let moving = crate::domain::mime_type::is_gif(file.mime.as_deref());
    file.kind == FileKind::Image && !moving && within_budget(file)
}

/// `verdict` is the sender's media preview setting, `None` while unknown. An item the user
/// opened or revealed with Show needs no further click.
pub(crate) fn previews_at_once(verdict: Option<bool>, opened: bool, revealed: bool) -> bool {
    opened || revealed || Gate::of(verdict) == Gate::Open
}

pub(crate) struct Start {
    pub(crate) event_id: String,
    pub(crate) image_paintable: Option<gdk::Paintable>,
    pub(crate) video: Option<gio::File>,
    pub(crate) title: String,
    pub(crate) details: bool,
}

pub(crate) fn present_room_viewer(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    start: Start,
) -> gtk::Window {
    let Start {
        event_id,
        image_paintable: picture,
        video,
        title,
        details,
    } = start;
    let bare = picture.is_none() && video.is_none();
    let placeholder = picture.unwrap_or_else(|| gdk::Paintable::new_empty(1, 1));
    let browse: Rc<Browse> = Rc::new_cyclic(|me: &std::rc::Weak<Browse>| {
        let save = me.clone();
        let open = me.clone();
        let viewer = build_viewer(
            parent,
            &placeholder,
            &title,
            ViewerActions {
                save: Some(Box::new(move || {
                    if let Some(browse) = save.upgrade() {
                        browse.save();
                    }
                })),
                open_external: Some(Box::new(move || {
                    if let Some(browse) = open.upgrade() {
                        browse.open_external();
                    }
                })),
            },
        );
        Browse::new(room, viewer, event_id.clone(), details)
    });
    browse.bare.set(bare);
    browse.install(video.as_ref(), &title);
    if scans_for(&event_id) {
        browse.scan(event_id, None);
    }
    browse.follow_media_settings();
    browse.window.present();
    // Each closure holds a `Weak`, as the window owns the browser.
    let window = browse.window.clone();
    crate::support::widgets::hold_while_open(&window, browse);
    window
}

struct Browse {
    room: Room,
    window: gtk::Window,
    zoom: Rc<Zoom>,
    stack: gtk::Stack,
    video: crate::player::Player,
    title: adw::WindowTitle,
    older: gtk::Button,
    newer: gtk::Button,
    strip: gtk::ListView,
    strip_scroll: gtk::ScrolledWindow,
    cells: Rc<StripCells>,
    items: gio::ListStore,
    selection: gtk::SingleSelection,
    files: RefCell<Vec<RoomFile>>,
    at: Cell<Option<usize>>,
    next: RefCell<Option<String>>,
    scanning: Cell<bool>,
    seeks: Cell<u32>,
    // The newest load of media. An older one that comes back late shows nothing.
    round: Generation,
    opened: String,
    show_button: gtk::Button,
    details: ViewerDetails,
    bare: Cell<bool>,
    // A video plays once loaded if the user opened or showed it. A video reached by a step waits,
    // and a new file never plays by itself.
    starts: Cell<bool>,
    // Keeps the shown video's file from the media age sweep.
    video_hold: RefCell<Option<crate::support::paths::HeldMedia>>,
}

#[derive(Debug, PartialEq, Eq)]
enum Landing {
    Show,
    Fail,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    Nothing,
    OnFailure,
    Always,
}

impl Hold {
    fn of(quiet: bool, zoomed: bool) -> Self {
        match (quiet, zoomed) {
            (false, _) => Self::Nothing,
            (true, false) => Self::OnFailure,
            (true, true) => Self::Always,
        }
    }
}

fn landing(current: bool, loaded: bool, hold: Hold) -> Landing {
    match (current, loaded, hold) {
        (false, _, _) | (true, _, Hold::Always) | (true, false, Hold::OnFailure) => Landing::Keep,
        (true, true, _) => Landing::Show,
        (true, false, Hold::Nothing) => Landing::Fail,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Opened,
    Shown,
    Stepped,
}

fn plays_on_landing(reach: Reach) -> bool {
    reach != Reach::Stepped
}

fn hidden_notice(kind: FileKind) -> super::media::MediaNotice {
    if kind == FileKind::Video {
        super::media::hidden_video_notice()
    } else {
        super::media::hidden_image_notice()
    }
}

impl Browse {
    fn new(room: Room, viewer: Viewer, opened: String, details: bool) -> Self {
        let Viewer {
            window,
            zoom,
            header,
            scrolled,
            toasts,
        } = viewer;
        let stack = gtk::Stack::new();
        toasts.set_child(None::<&gtk::Widget>);
        stack.add_named(&scrolled, Some("picture"));
        let video = crate::player::Player::default();
        stack.add_named(&video, Some("video"));
        let wait = adw::Spinner::new();
        wait.set_size_request(48, 48);
        wait.set_halign(gtk::Align::Center);
        wait.set_valign(gtk::Align::Center);
        stack.add_named(&wait, Some("wait"));
        let show = gtk::Button::builder()
            .halign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .build();
        stack.add_named(&hidden_page(&show), Some("hidden"));
        let title = adw::WindowTitle::new("", "");
        header.set_title_widget(Some(&title));
        let older = side_button(
            "go-previous-symbolic",
            &gettextrs::gettext("Older"),
            gtk::Align::Start,
        );
        let newer = side_button(
            "go-next-symbolic",
            &gettextrs::gettext("Newer"),
            gtk::Align::End,
        );
        let overlay = gtk::Overlay::builder().child(&stack).vexpand(true).build();
        overlay.add_overlay(&older);
        overlay.add_overlay(&newer);
        let items = gio::ListStore::new::<FileObject>();
        let selection = gtk::SingleSelection::new(Some(items.clone()));
        selection.set_autoselect(false);
        let cells = Rc::new(StripCells::default());
        let strip = gtk::ListView::builder()
            .model(&selection)
            .orientation(gtk::Orientation::Horizontal)
            .factory(&strip_factory(&room, &opened, &cells))
            .css_classes(["viewer-strip"])
            .build();
        let strip_scroll = gtk::ScrolledWindow::builder()
            .child(&strip)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .build();
        strip_scroll.set_visible(false);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&overlay);
        column.append(&strip_scroll);
        let (details, holder) = ViewerDetails::new(&header, &column, details);
        toasts.set_child(Some(&holder));
        let (weak, room_id) = (window.downgrade(), room.room_id().to_string());
        details.pane.set_on_show(move |event_id| {
            // The viewer stands over the conversation and closes first.
            if let Some(window) = weak.upgrade() {
                window.close();
            }
            crate::dialogs::attachment_details::show_message(&room_id, event_id);
        });
        Self {
            room,
            window,
            zoom,
            stack,
            video,
            title,
            older,
            newer,
            strip,
            strip_scroll,
            cells,
            items,
            selection,
            files: RefCell::default(),
            at: Cell::new(None),
            next: RefCell::default(),
            scanning: Cell::new(false),
            seeks: Cell::new(0),
            round: Generation::default(),
            opened,
            show_button: show,
            details,
            bare: Cell::new(false),
            starts: Cell::new(plays_on_landing(Reach::Opened)),
            video_hold: RefCell::default(),
        }
    }

    fn install(self: &Rc<Self>, video: Option<&gio::File>, title: &str) {
        if let Some(file) = video {
            self.play(file);
        } else {
            self.stack.set_visible_child_name("picture");
        }
        self.title.set_title(title);
        self.refresh_buttons();
        let weak = Rc::downgrade(self);
        self.older.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| {
                if let Some(browse) = weak.upgrade() {
                    browse.go(-1);
                }
            }
        ));
        self.newer.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| {
                if let Some(browse) = weak.upgrade() {
                    browse.go(1);
                }
            }
        ));
        self.show_button.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| {
                if let Some(browse) = weak.upgrade() {
                    browse.reveal_current();
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[strong]
            weak,
            move |_, key, _, state| {
                let Some(browse) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if toggles(key, state) {
                    browse.details.toggle();
                    return glib::Propagation::Stop;
                }
                let delta = match key {
                    gdk::Key::Left => -1,
                    gdk::Key::Right => 1,
                    _ => return glib::Propagation::Proceed,
                };
                browse.go(delta);
                glib::Propagation::Stop
            }
        ));
        self.window.add_controller(keys);
        self.selection.connect_selected_notify(move |selection| {
            let (Some(browse), Ok(at)) = (weak.upgrade(), usize::try_from(selection.selected()))
            else {
                return;
            };
            if browse.at.get() != Some(at) && at < browse.files.borrow().len() {
                browse.show(at);
            }
        });
        self.window.connect_unrealize(glib::clone!(
            #[weak(rename_to = video)]
            self.video,
            move |_| video.set_file(None)
        ));
    }

    fn scan(self: &Rc<Self>, event_id: String, from: Option<String>) {
        if self.scanning.replace(true) {
            return;
        }
        let room = self.room.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let found = crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::collect_files(room, from, SCAN).await
            })
            .await;
            let Some(browse) = weak.upgrade() else {
                return;
            };
            browse.scanning.set(false);
            let Ok(found) = found else {
                return;
            };
            browse.next.replace(found.next.clone());
            browse.take(visual_media(found.files), &event_id);
            let scans = browse.seeks.get() + 1;
            browse.seeks.set(scans);
            if seeks_older_for(
                &event_id,
                browse.at.get().is_some(),
                found.next.as_deref(),
                scans,
            ) {
                browse.scan(event_id, found.next);
            }
        });
    }

    fn take(self: &Rc<Self>, older: Vec<RoomFile>, event_id: &str) {
        let first = self.at.get().is_none();
        let known: Vec<String> = self
            .files
            .borrow()
            .iter()
            .filter_map(|file| file.event_id.clone())
            .collect();
        let fresh: Vec<RoomFile> = older
            .into_iter()
            .filter(|file| file.event_id.as_ref().is_none_or(|id| !known.contains(id)))
            .collect();
        let added = fresh.len();
        let objects: Vec<FileObject> = fresh.iter().cloned().map(FileObject::new).collect();
        self.files.borrow_mut().splice(0..0, fresh);
        let at = match self.at.get() {
            Some(at) => Some(at + added),
            None => position_of(&self.files.borrow(), event_id),
        };
        // Set `at` before the splice: the selection moves with it and its handler shows
        // the item again while `at` still has the old position.
        self.at.set(at);
        self.items.splice(0, 0, &objects);
        if let Some(at) = at {
            self.mark(at);
            let file = self.files.borrow().get(at).cloned();
            match file.filter(|_| first) {
                Some(file) if self.bare.get() => self.fetch(&file, false),
                Some(file) if quiet_original(&file) => self.fetch(&file, true),
                _ => {}
            }
        }
        self.strip_scroll.set_visible(self.files.borrow().len() > 1);
        self.refresh_buttons();
    }

    fn go(self: &Rc<Self>, delta: isize) {
        let len = self.files.borrow().len();
        if let Some(next) = self.at.get().and_then(|at| step(at, len, delta)) {
            self.show(next);
        }
    }

    fn show(self: &Rc<Self>, at: usize) {
        let Some(file) = self.files.borrow().get(at).cloned() else {
            return;
        };
        self.at.set(Some(at));
        self.mark(at);
        self.refresh_buttons();
        self.starts.set(plays_on_landing(Reach::Stepped));
        self.fetch(&file, false);
        if wants_older(at, self.next.borrow().is_none()) {
            if let Some(from) = self.next.borrow().clone() {
                self.scan(file.event_id.unwrap_or_default(), Some(from));
            }
        }
    }

    fn mark(&self, at: usize) {
        if let Some(file) = self.files.borrow().get(at) {
            self.title.set_title(&file.sender);
            self.title
                .set_subtitle(&crate::support::time::format_full(file.timestamp_ms));
            self.details.pane.set_file(&self.room, Some(file));
        }
        let position = u32::try_from(at).unwrap_or(0);
        if self.selection.selected() != position {
            self.selection.set_selected(position);
        }
        self.strip
            .scroll_to(position, gtk::ListScrollFlags::NONE, None);
    }

    fn refresh_buttons(&self) {
        let len = self.files.borrow().len();
        let at = self.at.get();
        self.older
            .set_visible(at.and_then(|at| step(at, len, -1)).is_some());
        self.newer
            .set_visible(at.and_then(|at| step(at, len, 1)).is_some());
    }

    fn fetch(self: &Rc<Self>, file: &RoomFile, quiet: bool) {
        let round = self.round.bump();
        if !may_show(&self.room, file, &self.opened) {
            self.video.set_file(None);
            let notice = hidden_notice(file.kind);
            self.show_button.set_label(&notice.label);
            self.show_button.set_tooltip_text(Some(&notice.tooltip));
            self.stack.set_visible_child_name("hidden");
            return;
        }
        if !within_budget(file) {
            self.failed();
            return;
        }
        if !quiet {
            self.video.set_file(None);
            self.stack.set_visible_child_name("wait");
        }
        let (room, source, name, kind) = (
            self.room.clone(),
            file.source.clone(),
            file.file_name.clone(),
            file.kind,
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let bytes = super::download_media_bytes(room, source).await.ok();
            let Some(browse) = weak
                .upgrade()
                .filter(|browse| browse.round.is_current(round))
            else {
                return;
            };
            let Some(bytes) = bytes else {
                if !quiet {
                    browse.failed();
                }
                return;
            };
            if kind == FileKind::Video {
                browse.land_video(round, name, bytes).await;
            } else {
                browse.land_image(round, quiet, bytes).await;
            }
        });
    }

    async fn land_video(&self, round: u64, name: String, bytes: Vec<u8>) {
        let path = super::write_media_temp_async(name, bytes).await;
        let current = self.round.is_current(round);
        match (landing(current, path.is_some(), Hold::Nothing), path) {
            (Landing::Show, Some(path)) => {
                let file = gio::File::for_path(path);
                if self.starts.get() {
                    self.play(&file);
                } else {
                    self.hold(&file);
                }
            }
            (Landing::Fail, _) => self.failed(),
            _ => {}
        }
    }

    async fn land_image(&self, round: u64, quiet: bool, bytes: Vec<u8>) {
        let image_paintable = crate::models::decode_paintable_capped(bytes, viewer_edge()).await;
        let current = self.round.is_current(round);
        let hold = Hold::of(quiet, !self.zoom.is_fit());
        match (
            landing(current, image_paintable.is_some(), hold),
            image_paintable,
        ) {
            (Landing::Show, Some(picture)) => {
                self.zoom.picture.set_paintable(Some(&picture));
                self.zoom.set_fit();
                self.stack.set_visible_child_name("picture");
            }
            (Landing::Fail, _) => self.failed(),
            _ => {}
        }
    }

    // Rechecks the shown item and the strip on a media settings change, including settings
    // that arrive after the viewer opened. The window drops the handler.
    fn follow_media_settings(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        crate::application::listen(
            &self.window,
            crate::application::Signal::MediaPreview,
            move || {
                if let Some(browse) = weak.upgrade() {
                    browse.media_settings_changed();
                }
            },
        );
    }

    fn media_settings_changed(self: &Rc<Self>) {
        // The bound cells recheck, as a new factory would lose the strip's scroll position.
        for file in self.cells.bound() {
            if may_show(&self.room, file.file(), &self.opened) {
                file.fetch_thumbnail(&self.room);
            }
        }
        let Some(file) = self.current() else {
            return;
        };
        let hidden = self.stack.visible_child_name().as_deref() == Some("hidden");
        if hidden && may_show(&self.room, &file, &self.opened) {
            self.fetch(&file, false);
        }
    }

    // Shows the item on screen although the settings hide it. The timeline row shows it
    // too, from its next bind.
    fn reveal_current(self: &Rc<Self>) {
        use matrix_sdk::media::UniqueKey;
        let (Some(at), Some(file)) = (self.at.get(), self.current()) else {
            return;
        };
        crate::matrix::media_preview::reveal(self.room.room_id(), &file.source.unique_key());
        if let Some(object) = self
            .items
            .item(u32::try_from(at).unwrap_or(u32::MAX))
            .and_downcast::<FileObject>()
        {
            object.ensure_thumbnail(&self.room);
        }
        self.starts.set(plays_on_landing(Reach::Shown));
        self.fetch(&file, false);
    }

    fn play(&self, file: &gio::File) {
        self.hold(file);
        self.video.play();
    }

    fn hold(&self, file: &gio::File) {
        self.video_hold.replace(
            file.path()
                .map(|path| crate::support::paths::hold_media(&path)),
        );
        self.video.set_file(Some(file));
        self.stack.set_visible_child_name("video");
    }

    fn failed(&self) {
        self.stack.set_visible_child_name("picture");
        self.zoom.picture.set_paintable(None::<&gdk::Paintable>);
        crate::support::widgets::toast_near(
            &self.window,
            &gettextrs::gettext("Breve couldn't download this file"),
        );
    }

    fn current(&self) -> Option<RoomFile> {
        self.files.borrow().get(self.at.get()?).cloned()
    }

    fn save(&self) {
        if let Some(file) = self.current() {
            super::save_attachment(&self.window, self.room.clone(), &file);
        }
    }

    fn open_external(&self) {
        if let Some(file) = self.current() {
            super::open_attachment_elsewhere(&self.window, self.room.clone(), &file);
        }
    }
}

fn side_button(icon: &str, tooltip: &str, side: gtk::Align) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(tooltip));
    button.update_property(&[gtk::accessible::Property::Label(tooltip)]);
    button.set_halign(side);
    button.set_valign(gtk::Align::Center);
    button.set_margin_start(12);
    button.set_margin_end(12);
    button.add_css_class("osd");
    button.add_css_class("circular");
    button.set_visible(false);
    button
}

// Own media always shows.
fn may_show(room: &Room, file: &RoomFile, opened: &str) -> bool {
    use matrix_sdk::media::UniqueKey;
    let own = file.sender_id == room.own_user_id().as_str();
    previews_at_once(
        crate::matrix::media_preview::media_allowed(room, own),
        file.event_id.as_deref() == Some(opened),
        crate::matrix::media_preview::revealed(room.room_id(), &file.source.unique_key()),
    )
}

fn hidden_page(show: &gtk::Button) -> gtk::Box {
    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let icon = gtk::Image::from_icon_name("image-x-generic-symbolic");
    icon.set_pixel_size(48);
    icon.add_css_class("dim-label");
    let label = gtk::Label::new(Some(&gettextrs::gettext(
        "Media in this room is hidden by your settings.",
    )));
    label.set_wrap(true);
    label.set_justify(gtk::Justification::Center);
    page.append(&icon);
    page.append(&label);
    page.append(show);
    page
}

#[derive(Default)]
struct StripCells(RefCell<Vec<glib::WeakRef<FileObject>>>);

impl StripCells {
    fn bind(&self, file: &FileObject) {
        self.0.borrow_mut().push(file.downgrade());
    }

    fn unbind(&self, file: &FileObject) {
        self.0
            .borrow_mut()
            .retain(|held| held.upgrade().is_some_and(|held| held != *file));
    }

    fn bound(&self) -> Vec<FileObject> {
        self.0
            .borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    }
}

fn strip_factory(room: &Room, opened: &str, cells: &Rc<StripCells>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let image_paintable = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Cover)
            .can_shrink(true)
            .width_request(56)
            .height_request(56)
            .css_classes(["viewer-thumb"])
            .build();
        item.property_expression("item")
            .chain_property::<FileObject>("thumbnail")
            .bind(&image_paintable, "paintable", gtk::Widget::NONE);
        item.set_child(Some(&image_paintable));
    });
    let (room, opened, bound) = (room.clone(), opened.to_owned(), Rc::clone(cells));
    factory.connect_bind(move |_, item| {
        let Some(file) = item
            .downcast_ref::<gtk::ListItem>()
            .and_then(gtk::ListItem::item)
            .and_downcast::<FileObject>()
        else {
            return;
        };
        bound.bind(&file);
        if may_show(&room, file.file(), &opened) {
            file.fetch_thumbnail(&room);
        }
    });
    let unbound = Rc::clone(cells);
    factory.connect_unbind(move |_, item| {
        if let Some(file) = item
            .downcast_ref::<gtk::ListItem>()
            .and_then(gtk::ListItem::item)
            .and_downcast::<FileObject>()
        {
            unbound.unbind(&file);
        }
    });
    factory
}

#[cfg(test)]
mod tests;
