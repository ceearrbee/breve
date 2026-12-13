//! Crop Picture form for a still image before it is sent. Opens as a page of the calling dialog
//! if that dialog hosts pages (confirm, Forward), else as its own dialog. Use [`run`] or [`offer`].

mod area;
mod probe;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;

use crate::domain::crop::{Aspect, Crop, CropRect};

pub(crate) struct Request {
    pub path: PathBuf,
    pub mime: String,
    pub name: String,
    pub aspect: Aspect,
    /// The shape is fixed, for an account or room avatar.
    pub locked: bool,
    /// Allows keeping the whole image. The action reads Use Picture, and a frame that covers the
    /// whole image uses the file unchanged.
    pub whole_ok: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cropped {
    pub path: PathBuf,
    pub mime: String,
    pub name: String,
    pub size: u64,
}

pub(crate) use crate::domain::crop::can_crop;

/// Runs `then` with the cropped file or the kept original. A file with no local path, an
/// animation or an undecodable image goes through unchanged. Cancel runs nothing.
pub(crate) fn offer(
    parent: &impl IsA<gtk::Widget>,
    file: &gtk::gio::File,
    aspect: Aspect,
    locked: bool,
    then: impl Fn(gtk::gio::File) + 'static,
) {
    let Some(path) = file.path() else {
        then(file.clone());
        return;
    };
    let mime = mime_of(&path);
    if !can_crop(&mime) {
        then(file.clone());
        return;
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned();
    let request = Request {
        path,
        mime,
        name,
        aspect,
        locked,
        whole_ok: true,
    };
    // An image this dialog can't crop is used unchanged.
    let then = Rc::new(then);
    let (whole, file) = (then.clone(), file.clone());
    run_or(
        parent,
        request,
        move |cropped| then(gtk::gio::File::for_path(&cropped.path)),
        Some(Box::new(move || whole(file.clone()))),
    );
}

fn mime_of(path: &std::path::Path) -> String {
    use std::io::Read as _;
    let mut head = [0u8; 256];
    let read = std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .unwrap_or(0);
    let (kind, _) = gtk::gio::content_type_guess(Some(path), &head[..read]);
    gtk::gio::content_type_get_mime_type(&kind).map_or_else(String::new, |mime| mime.to_string())
}

fn aspect_of(name: Option<&str>) -> Aspect {
    match name {
        Some("square") => Aspect::Square,
        Some("original") => Aspect::Original,
        _ => Aspect::Free,
    }
}

fn size_label(rect: CropRect) -> String {
    gettextrs::gettext("{width} × {height} pixels")
        .replace("{width}", &rect.w.to_string())
        .replace("{height}", &rect.h.to_string())
}

// Longest edge of the preview the dialog draws. The crop itself cuts the file at full size.
const PREVIEW_EDGE: i32 = 1600;

enum Loaded {
    Still {
        bytes: glib::Bytes,
        alpha: bool,
        preview: (i32, i32),
        stride: i32,
        size: (u32, u32),
    },
    Moving,
    TooLarge,
    Unreadable,
}

// Runs off the main thread. A `Pixbuf` can't cross threads, so the preview pixels are bytes.
fn load(path: &std::path::Path) -> Loaded {
    use crate::support::image_crop::CropError;
    match crate::support::image_crop::check_size(path) {
        Ok(()) => {}
        Err(CropError::TooLarge) => return Loaded::TooLarge,
        Err(_) => return Loaded::Unreadable,
    }
    // The crop decodes the whole file anyway.
    let bytes = match crate::support::image_size::read_all(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::FileTooLarge => return Loaded::TooLarge,
        Err(_) => return Loaded::Unreadable,
    };
    let probed = probe::probe(&bytes);
    drop(bytes);
    let moving = match probed {
        probe::Probe::Moving => true,
        probe::Probe::Still => false,
        probe::Probe::Decode => gtk::gdk_pixbuf::PixbufAnimation::from_file(path)
            .is_ok_and(|animation| !animation.is_static_image()),
    };
    if moving {
        return Loaded::Moving;
    }
    let Ok(pixbuf) = crate::support::image_crop::decode_oriented(path) else {
        return Loaded::Unreadable;
    };
    let (width, height) = (pixbuf.width(), pixbuf.height());
    let scale = (f64::from(PREVIEW_EDGE) / f64::from(width.max(height).max(1))).min(1.0);
    // The preview is at most a few thousand points, so the cast can't truncate.
    #[expect(clippy::cast_possible_truncation)]
    let edge = |side: i32| ((f64::from(side) * scale).round() as i32).max(1);
    let preview = if scale < 1.0 {
        pixbuf
            .scale_simple(
                edge(width),
                edge(height),
                gtk::gdk_pixbuf::InterpType::Bilinear,
            )
            .unwrap_or(pixbuf)
    } else {
        pixbuf
    };
    Loaded::Still {
        bytes: preview.read_pixel_bytes(),
        alpha: preview.has_alpha(),
        preview: (preview.width(), preview.height()),
        stride: preview.rowstride(),
        size: (
            u32::try_from(width).unwrap_or(1),
            u32::try_from(height).unwrap_or(1),
        ),
    }
}

/// Cancel runs nothing. Without `whole_ok`, a crop of the whole image isn't allowed. An animation
/// or an unreadable file is reported near `parent`.
pub(crate) fn run(
    parent: &impl IsA<gtk::Widget>,
    request: Request,
    on_done: impl Fn(Cropped) + 'static,
) {
    run_or(parent, request, on_done, None);
}

// `instead` runs for an animation or a file that can't be read.
fn run_or(
    parent: &impl IsA<gtk::Widget>,
    request: Request,
    on_done: impl Fn(Cropped) + 'static,
    instead: Option<Box<dyn Fn()>>,
) {
    let parent = parent.as_ref().clone();
    glib::spawn_future_local(async move {
        let path = request.path.clone();
        // Outside the shared decode queue, which keeps the dialog the user opened from waiting
        // behind avatars.
        let loaded = gtk::gio::spawn_blocking(move || load(&path))
            .await
            .unwrap_or(Loaded::Unreadable);
        let (bytes, alpha, preview, stride, size) = match loaded {
            Loaded::Still {
                bytes,
                alpha,
                preview,
                stride,
                size,
            } => (bytes, alpha, preview, stride, size),
            other => {
                if let Some(instead) = instead {
                    instead();
                } else {
                    let words = match other {
                        Loaded::Moving => gettextrs::gettext("Animated pictures can't be cropped."),
                        Loaded::TooLarge => {
                            gettextrs::gettext("This picture is too large to crop.")
                        }
                        _ => gettextrs::gettext("Couldn't read this picture."),
                    };
                    crate::support::widgets::toast_near(&parent, &words);
                }
                return;
            }
        };
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_bytes(
            &bytes,
            gtk::gdk_pixbuf::Colorspace::Rgb,
            alpha,
            8,
            preview.0,
            preview.1,
            stride,
        );
        present(&parent, request, pixbuf, size, Rc::new(on_done));
    });
}

fn controls(request: &Request) -> (gtk::Box, gtk::Label, adw::ToggleGroup, gtk::Button) {
    let size = gtk::Label::builder()
        .css_classes(["caption", "dimmed", "numeric"])
        .hexpand(true)
        .xalign(0.0)
        .build();
    let reset = gtk::Button::with_mnemonic(&gettextrs::gettext("_Reset"));
    let shapes = adw::ToggleGroup::builder().homogeneous(true).build();
    for (name, label) in [
        ("free", gettextrs::gettext("Free")),
        ("square", gettextrs::gettext("Square")),
        ("original", gettextrs::gettext("Original")),
    ] {
        shapes.add(adw::Toggle::builder().name(name).label(label).build());
    }
    shapes.set_active_name(Some(match request.aspect {
        Aspect::Free => "free",
        Aspect::Square => "square",
        Aspect::Original => "original",
    }));
    shapes.set_visible(!request.locked);
    shapes
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Shape",
        ))]);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    bar.set_margin_top(6);
    bar.append(&size);
    bar.append(&shapes);
    bar.append(&reset);
    (bar, size, shapes, reset)
}

pub(crate) const PAGE_TAG: &str = "crop";
// Minimum content size of a dialog while it shows the Crop page.
const PAGE_SIZE: (i32, i32) = (720, 600);

// Why the action is disabled: a crop of the whole image isn't a crop. `None` when it can run.
fn crop_hint(whole_ok: bool, is_whole: bool) -> Option<String> {
    (!whole_ok && is_whole)
        .then(|| gettextrs::gettext("Move an edge of the frame to crop the picture."))
}

fn action_label(request: &Request) -> String {
    if request.whole_ok {
        gettextrs::gettext("_Use Picture")
    } else {
        gettextrs::gettext("_Crop")
    }
}

struct Parts {
    body: gtk::Box,
    area: Rc<area::Area>,
    /// Set when the action is clicked. It blocks a second run and keeps the action disabled.
    busy: Rc<Cell<bool>>,
}

fn parts(
    request: &Request,
    pixbuf: gtk::gdk_pixbuf::Pixbuf,
    (width, height): (u32, u32),
    action: &gtk::Button,
) -> Parts {
    let area = Rc::new(area::Area::new(
        pixbuf,
        Crop::new(width, height, request.aspect),
    ));
    let (bar, size, shapes, reset) = controls(request);
    let hint = gtk::Label::builder()
        .css_classes(["caption", "dimmed"])
        .xalign(0.0)
        .wrap(true)
        .build();
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(12)
        .build();
    body.append(&area.widget);
    body.append(&bar);
    body.append(&hint);
    let busy = Rc::new(Cell::new(false));
    let (action, shown, hint, whole_ok, held_busy) = (
        action.downgrade(),
        size.downgrade(),
        hint.downgrade(),
        request.whole_ok,
        busy.clone(),
    );
    let update = move |rect: CropRect| {
        if let (Some(shown), Some(action)) = (shown.upgrade(), action.upgrade()) {
            shown.set_label(&size_label(rect));
            let is_whole = rect.is_whole(width, height);
            action.set_sensitive(!held_busy.get() && (whole_ok || !is_whole));
            if let Some(hint) = hint.upgrade() {
                let why = crop_hint(whole_ok, is_whole);
                hint.set_visible(why.is_some());
                hint.set_label(why.as_deref().unwrap_or_default());
            }
        }
    };
    update(area.crop.borrow().rect);
    area.connect_changed(update);
    let held = area.clone();
    shapes.connect_active_name_notify(move |shapes| {
        held.crop
            .borrow_mut()
            .set_aspect(aspect_of(shapes.active_name().as_deref()));
        held.refresh();
    });
    let held = area.clone();
    reset.connect_clicked(move |_| {
        held.crop.borrow_mut().reset();
        held.refresh();
    });
    Parts { body, area, busy }
}

fn present(
    parent: &gtk::Widget,
    request: Request,
    pixbuf: gtk::gdk_pixbuf::Pixbuf,
    size: (u32, u32),
    on_done: Rc<dyn Fn(Cropped)>,
) {
    let host = parent
        .ancestor(adw::NavigationView::static_type())
        .and_downcast::<adw::NavigationView>()
        .filter(|pages| pages.has_css_class(crate::support::dialog::PAGE_HOST));
    match host {
        Some(pages) => push_page(&pages, parent, request, pixbuf, size, on_done),
        None => present_dialog(parent, request, pixbuf, size, on_done),
    }
}

thread_local! {
    // The widgets with a Crop Picture dialog open over them.
    static CROPPING: std::cell::RefCell<Vec<glib::WeakRef<gtk::Widget>>> =
        std::cell::RefCell::default();
}

// `false` if a crop dialog is already open over `parent`, such as after a second click while the
// first image loads.
fn begin_crop(parent: &gtk::Widget) -> bool {
    CROPPING.with_borrow_mut(|open| {
        open.retain(|widget| widget.upgrade().is_some());
        if open
            .iter()
            .any(|widget| widget.upgrade().as_ref() == Some(parent))
        {
            return false;
        }
        open.push(parent.downgrade());
        true
    })
}

fn end_crop(parent: &gtk::Widget) {
    CROPPING.with_borrow_mut(|open| {
        open.retain(|widget| widget.upgrade().is_some_and(|widget| &widget != parent));
    });
}

fn present_dialog(
    parent: &gtk::Widget,
    request: Request,
    pixbuf: gtk::gdk_pixbuf::Pixbuf,
    size: (u32, u32),
    on_done: Rc<dyn Fn(Cropped)>,
) {
    if !begin_crop(parent) {
        return;
    }
    let form = crate::support::dialog::Form::new(
        &gettextrs::gettext("Crop Picture"),
        &request.name,
        &action_label(&request),
    );
    form.dialog.set_content_width(720);
    form.dialog.set_content_height(600);
    let parts = parts(&request, pixbuf, size, &form.action);
    form.set_body(&parts.body);
    let closed = Rc::new(Cell::new(false));
    let flag = closed.clone();
    let opener = parent.downgrade();
    form.dialog.connect_closed(move |_| {
        flag.set(true);
        if let Some(parent) = opener.upgrade() {
            end_crop(&parent);
        }
    });
    let dialog = form.dialog.downgrade();
    let close: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
    });
    connect_action(
        &form.action,
        close,
        parent,
        request,
        size,
        &parts,
        closed,
        on_done,
    );
    form.dialog.present(Some(parent));
    parts.area.widget.grab_focus();
}

struct CropPage {
    page: adw::NavigationPage,
    parts: Parts,
    action: gtk::Button,
    cancel: gtk::Button,
}

fn crop_page(request: &Request, pixbuf: gtk::gdk_pixbuf::Pixbuf, size: (u32, u32)) -> CropPage {
    let title = gettextrs::gettext("Crop Picture");
    let action = gtk::Button::builder()
        .label(action_label(request))
        .use_underline(true)
        .css_classes(["suggested-action"])
        .build();
    let cancel = gtk::Button::with_mnemonic(&gettextrs::gettext("_Cancel"));
    let parts = parts(request, pixbuf, size, &action);
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .show_back_button(false)
        .title_widget(&adw::WindowTitle::new(&title, &request.name))
        .build();
    header.pack_start(&cancel);
    header.pack_end(&action);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&parts.body));
    // A drag on the image must not swipe back. Only Cancel and Escape go back.
    let page = adw::NavigationPage::builder()
        .tag(PAGE_TAG)
        .title(&title)
        .child(&toolbar)
        .can_pop(false)
        .build();
    CropPage {
        page,
        parts,
        action,
        cancel,
    }
}

struct Hosted {
    dialog: glib::WeakRef<adw::Dialog>,
    default: Option<gtk::Widget>,
    size: (i32, i32),
    on_closed: Cell<Option<glib::SignalHandlerId>>,
}

impl Hosted {
    // `closed` is set when the whole dialog closes (Ctrl+W), which discards a running crop.
    fn take_over(dialog: &adw::Dialog, action: &gtk::Button, closed: &Rc<Cell<bool>>) -> Self {
        let default = dialog.default_widget();
        let size = (dialog.content_width(), dialog.content_height());
        dialog.set_default_widget(Some(action));
        dialog.set_content_width(size.0.max(PAGE_SIZE.0));
        dialog.set_content_height(size.1.max(PAGE_SIZE.1));
        let flag = closed.clone();
        let on_closed = dialog.connect_closed(move |_| flag.set(true));
        Self {
            dialog: dialog.downgrade(),
            default,
            size,
            on_closed: Cell::new(Some(on_closed)),
        }
    }

    fn restore(&self) {
        let Some(dialog) = self.dialog.upgrade() else {
            return;
        };
        if let Some(id) = self.on_closed.take() {
            dialog.disconnect(id);
        }
        dialog.set_default_widget(self.default.as_ref());
        dialog.set_content_width(self.size.0);
        dialog.set_content_height(self.size.1);
    }
}

fn leave_page(pages: &adw::NavigationView, page: &adw::NavigationPage) -> Rc<dyn Fn()> {
    let (pages, ours) = (pages.downgrade(), page.downgrade());
    Rc::new(move || {
        if let (Some(pages), Some(ours)) = (pages.upgrade(), ours.upgrade()) {
            if pages.visible_page().as_ref() == Some(&ours) {
                pages.pop();
            }
        }
    })
}

fn escape_goes_back(leave: Rc<dyn Fn()>) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            leave();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    keys
}

fn on_popped(
    pages: &adw::NavigationView,
    page: &adw::NavigationPage,
    closed: Rc<Cell<bool>>,
    hosted: Option<Hosted>,
) {
    let handler: Rc<Cell<Option<glib::SignalHandlerId>>> = Rc::default();
    let (ours, held_handler) = (page.downgrade(), handler.clone());
    let id = pages.connect_popped(move |pages, popped| {
        if ours.upgrade().as_ref() != Some(popped) {
            return;
        }
        closed.set(true);
        if let Some(hosted) = &hosted {
            hosted.restore();
        }
        if let Some(id) = held_handler.take() {
            pages.disconnect(id);
        }
    });
    handler.set(Some(id));
}

// Cancel and Escape go back to the form, and its action becomes the default widget again.
fn push_page(
    pages: &adw::NavigationView,
    parent: &gtk::Widget,
    request: Request,
    pixbuf: gtk::gdk_pixbuf::Pixbuf,
    size: (u32, u32),
    on_done: Rc<dyn Fn(Cropped)>,
) {
    // A second Crop while one is showing (a double click) does nothing.
    if pages.visible_page().and_then(|page| page.tag()).as_deref() == Some(PAGE_TAG) {
        return;
    }
    let CropPage {
        page,
        parts,
        action,
        cancel,
    } = crop_page(&request, pixbuf, size);
    let closed = Rc::new(Cell::new(false));
    let hosted = pages
        .ancestor(adw::Dialog::static_type())
        .and_downcast::<adw::Dialog>()
        .map(|dialog| Hosted::take_over(&dialog, &action, &closed));
    let leave = leave_page(pages, &page);
    let on_cancel = leave.clone();
    cancel.connect_clicked(move |_| on_cancel());
    page.add_controller(escape_goes_back(leave.clone()));
    on_popped(pages, &page, closed.clone(), hosted);
    connect_action(
        &action, leave, parent, request, size, &parts, closed, on_done,
    );
    pages.push(&page);
    parts.area.widget.grab_focus();
}

// Use Picture with the whole image returns the file unchanged. Otherwise the crop runs off the
// main thread, and closing the dialog before it finishes discards the result.
#[expect(clippy::too_many_arguments)]
fn connect_action(
    action: &gtk::Button,
    close: Rc<dyn Fn()>,
    parent: &gtk::Widget,
    request: Request,
    (width, height): (u32, u32),
    parts: &Parts,
    closed: Rc<Cell<bool>>,
    on_done: Rc<dyn Fn(Cropped)>,
) {
    let (held, busy, toast_at) = (parts.area.clone(), parts.busy.clone(), parent.downgrade());
    action.connect_clicked(move |action| {
        if busy.replace(true) {
            return;
        }
        action.set_sensitive(false);
        let rect = held.crop.borrow().rect;
        let (path, mime, name) = (
            request.path.clone(),
            request.mime.clone(),
            request.name.clone(),
        );
        if request.whole_ok && rect.is_whole(width, height) {
            close();
            let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
            on_done(Cropped {
                path,
                mime,
                name,
                size,
            });
            return;
        }
        let (close, toast_at, on_done, closed) = (
            close.clone(),
            toast_at.clone(),
            on_done.clone(),
            closed.clone(),
        );
        glib::spawn_future_local(async move {
            let done = gtk::gio::spawn_blocking(move || {
                crate::support::image_crop::crop_file(&path, &mime, &name, rect).map(
                    |(path, mime)| {
                        let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
                        (path, mime, size)
                    },
                )
            })
            .await;
            if closed.get() {
                if let Ok(Ok((path, _, _))) = done {
                    crate::support::image_crop::discard(&path);
                }
                return;
            }
            close();
            match done {
                Ok(Ok((path, mime, size))) => {
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or_default()
                        .to_owned();
                    on_done(Cropped {
                        path,
                        mime: mime.to_owned(),
                        name,
                        size,
                    });
                }
                _ => {
                    if let Some(parent) = toast_at.upgrade() {
                        crate::support::widgets::toast_near(
                            &parent,
                            &gettextrs::gettext("Couldn't crop the picture."),
                        );
                    }
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_crop_dialog_per_widget() {
        skip_without_gtk!();
        let (button, other) = (gtk::Button::new(), gtk::Button::new());
        let (button, other) = (
            button.upcast::<gtk::Widget>(),
            other.upcast::<gtk::Widget>(),
        );
        assert!(begin_crop(&button));
        assert!(!begin_crop(&button));
        assert!(begin_crop(&other));
        end_crop(&button);
        assert!(begin_crop(&button));
        end_crop(&button);
        end_crop(&other);
    }

    use super::*;

    #[test]
    fn file_type_comes_from_bytes() {
        let dir = tempfile::tempdir().expect("a folder");
        let png = dir.path().join("shot");
        let pixbuf = gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4)
            .expect("a pixbuf");
        pixbuf.savev(&png, "png", &[]).expect("saved");
        assert_eq!(mime_of(&png), "image/png");
        let text = dir.path().join("note.txt");
        std::fs::write(&text, b"hello").expect("written");
        assert!(!can_crop(&mime_of(&text)));
        assert!(!can_crop(&mime_of(&dir.path().join("absent"))));
    }

    #[test]
    fn each_toggle_names_its_shape() {
        assert_eq!(aspect_of(Some("square")), Aspect::Square);
        assert_eq!(aspect_of(Some("original")), Aspect::Original);
        assert_eq!(aspect_of(Some("free")), Aspect::Free);
        assert_eq!(aspect_of(None), Aspect::Free);
    }

    #[test]
    fn size_label_states_pixels() {
        let rect = CropRect {
            x: 0,
            y: 0,
            w: 640,
            h: 480,
        };
        assert_eq!(size_label(rect), "640 × 480 pixels");
    }

    #[test]
    fn crop_hint_explains_disabled_action() {
        assert!(crop_hint(false, true).is_some());
        assert_eq!(crop_hint(false, false), None);
        assert_eq!(crop_hint(true, true), None, "whole picture accepted");
    }

    fn button_labelled(root: &gtk::Widget, label: &str) -> Option<gtk::Button> {
        let mut stack = vec![root.clone()];
        while let Some(widget) = stack.pop() {
            if let Some(button) = widget.downcast_ref::<gtk::Button>() {
                if button.label().as_deref() == Some(label) {
                    return Some(button.clone());
                }
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        None
    }

    #[test]
    fn crop_cancel_returns_to_page() {
        skip_without_gtk!();
        let form = crate::support::dialog::Form::new("Send Picture", "", "_Send");
        let nav = form.host_pages();
        let opener = gtk::Button::with_label("Crop");
        form.set_body(&opener);
        // The dialog must be on screen before the Crop click.
        let window = gtk::Window::new();
        window.present();
        form.dialog.present(Some(&window));
        let pixbuf =
            gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 40, 30)
                .expect("a pixbuf");
        let request = Request {
            path: "/nonexistent/a.png".into(),
            mime: "image/png".to_owned(),
            name: "a.png".to_owned(),
            aspect: Aspect::Free,
            locked: false,
            whole_ok: false,
        };
        let done = Rc::new(Cell::new(false));
        let flag = done.clone();
        present(
            opener.upcast_ref(),
            request,
            pixbuf,
            (40, 30),
            Rc::new(move |_| flag.set(true)),
        );
        let page = nav.visible_page().expect("a page");
        assert_eq!(page.tag().as_deref(), Some(PAGE_TAG));
        let apply = button_labelled(page.upcast_ref(), "_Crop").expect("the action");
        assert!(!apply.is_sensitive(), "whole picture");
        let cancel = button_labelled(page.upcast_ref(), "_Cancel").expect("Cancel");
        cancel.emit_clicked();
        assert_eq!(
            nav.visible_page().and_then(|page| page.tag()).as_deref(),
            Some(crate::support::dialog::FORM_PAGE)
        );
        assert!(!done.get(), "no file on cancel");
        assert_eq!(
            form.dialog.default_widget().as_ref(),
            Some(form.action.upcast_ref::<gtk::Widget>()),
            "action stays default"
        );
    }

    fn still_request() -> Request {
        Request {
            path: "/nonexistent/a.png".into(),
            mime: "image/png".to_owned(),
            name: "a.png".to_owned(),
            aspect: Aspect::Free,
            locked: false,
            whole_ok: false,
        }
    }

    fn pixbuf() -> gtk::gdk_pixbuf::Pixbuf {
        gtk::gdk_pixbuf::Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 40, 30)
            .expect("a pixbuf")
    }

    // A double click pushes no second page, the page can't be swiped away, and the form gets its
    // own size back afterwards.
    #[test]
    fn single_crop_page_opens_enlarged() {
        skip_without_gtk!();
        let form = crate::support::dialog::Form::new("Send Picture", "", "_Send");
        let nav = form.host_pages();
        let opener = gtk::Button::with_label("Crop");
        form.set_body(&opener);
        let window = gtk::Window::new();
        window.present();
        form.dialog.present(Some(&window));
        let (width, height) = (form.dialog.content_width(), form.dialog.content_height());
        for _ in 0..2 {
            present(
                opener.upcast_ref(),
                still_request(),
                pixbuf(),
                (40, 30),
                Rc::new(|_| {}),
            );
        }
        assert_eq!(nav.navigation_stack().n_items(), 2, "form and crop page");
        let page = nav.visible_page().expect("a page");
        assert!(!page.can_pop(), "drag can't pop page");
        assert!(form.dialog.content_width() >= PAGE_SIZE.0);
        assert!(form.dialog.content_height() >= PAGE_SIZE.1);
        let cancel = button_labelled(page.upcast_ref(), "_Cancel").expect("Cancel");
        cancel.emit_clicked();
        assert_eq!(
            nav.visible_page().and_then(|page| page.tag()).as_deref(),
            Some(crate::support::dialog::FORM_PAGE)
        );
        // A visible dialog reports its actual height, not the height that was set.
        assert_eq!(form.dialog.content_width(), width);
        assert!(form.dialog.content_height() < PAGE_SIZE.1, "{height}");
    }
}
