//! Full-size image viewer with zoom, pan and open in another app. The image has an explicit size
//! in a `ScrolledWindow` and zooming changes it, and the arithmetic lives in free functions.

use std::cell::Cell;
use std::rc::Rc;

use super::*;

// Zoom bounds. `1.0` is one image pixel per logical pixel.
const MIN_ZOOM: f64 = 0.1;
const MAX_ZOOM: f64 = 8.0;
const ZOOM_FACTOR: f64 = 1.25;

#[derive(Default)]
pub(crate) struct ViewerActions {
    pub(crate) save: Option<Box<dyn Fn() + 'static>>,
    pub(crate) open_external: Option<Box<dyn Fn() + 'static>>,
}

fn clamp_zoom(scale: f64) -> f64 {
    scale.clamp(MIN_ZOOM, MAX_ZOOM)
}

fn stepped(scale: f64, direction: f64) -> f64 {
    if direction >= 0.0 {
        clamp_zoom(scale * ZOOM_FACTOR)
    } else {
        clamp_zoom(scale / ZOOM_FACTOR)
    }
}

// Capped at `1.0` so a small image keeps its size, and `1.0` if a measurement is missing.
fn fit_scale(natural: (f64, f64), viewport: (f64, f64)) -> f64 {
    if natural.0 <= 0.0 || natural.1 <= 0.0 || viewport.0 <= 0.0 || viewport.1 <= 0.0 {
        return 1.0;
    }
    (viewport.0 / natural.0)
        .min(viewport.1 / natural.1)
        .min(1.0)
}

#[expect(clippy::cast_possible_truncation)]
fn scaled_size(natural: (f64, f64), scale: f64) -> (i32, i32) {
    let width = (natural.0 * scale).round().max(1.0);
    let height = (natural.1 * scale).round().max(1.0);
    (width as i32, height as i32)
}

// Keeps the image point under `pointer` (a position inside the viewport) in place
// while the scale goes from `old` to `new`.
fn anchor_value(value: f64, pointer: f64, old: f64, new: f64) -> f64 {
    if old <= 0.0 {
        return value;
    }
    ((value + pointer) * new / old - pointer).max(0.0)
}

#[expect(clippy::cast_possible_truncation)]
fn zoom_label(fit: bool, scale: f64) -> String {
    if fit {
        gettextrs::gettext("Fit")
    } else {
        format!("{}%", (scale * 100.0).round() as i64)
    }
}

pub(super) struct Zoom {
    scale: Cell<f64>,
    fit: Cell<bool>,
    pub(super) picture: gtk::Picture,
    scrolled: gtk::ScrolledWindow,
    label: gtk::Label,
    action_in: gio::SimpleAction,
    action_out: gio::SimpleAction,
}

impl Zoom {
    fn natural(&self) -> (f64, f64) {
        self.picture.paintable().map_or((0.0, 0.0), |paintable| {
            (
                f64::from(paintable.intrinsic_width()),
                f64::from(paintable.intrinsic_height()),
            )
        })
    }

    fn viewport(&self) -> (f64, f64) {
        (
            f64::from(self.scrolled.width()),
            f64::from(self.scrolled.height()),
        )
    }

    fn effective(&self) -> f64 {
        if self.fit.get() {
            fit_scale(self.natural(), self.viewport())
        } else {
            self.scale.get()
        }
    }

    fn apply(&self) {
        let natural = self.natural();
        if self.fit.get() {
            self.picture.set_size_request(-1, -1);
            self.picture.set_halign(gtk::Align::Fill);
            self.picture.set_valign(gtk::Align::Fill);
        } else {
            let (width, height) = scaled_size(natural, self.scale.get());
            self.picture.set_size_request(width, height);
            self.picture.set_halign(gtk::Align::Center);
            self.picture.set_valign(gtk::Align::Center);
        }
        self.label
            .set_label(&zoom_label(self.fit.get(), self.scale.get()));
        let scale = self.effective();
        self.action_in.set_enabled(scale < MAX_ZOOM);
        self.action_out.set_enabled(scale > MIN_ZOOM);
    }

    // Keeps the point under `anchor` in place. Adjustments get their new range only after layout,
    // so the offsets wait for idle.
    fn zoom_to(&self, scale: f64, anchor: Option<(f64, f64)>) {
        let old = self.effective();
        let new = clamp_zoom(scale);
        self.fit.set(false);
        self.scale.set(new);
        self.apply();
        let Some((x, y)) = anchor else {
            return;
        };
        let (hadj, vadj) = (self.scrolled.hadjustment(), self.scrolled.vadjustment());
        let (h, v) = (
            anchor_value(hadj.value(), x, old, new),
            anchor_value(vadj.value(), y, old, new),
        );
        glib::idle_add_local_once(move || {
            hadj.set_value(h);
            vadj.set_value(v);
        });
    }

    fn step(&self, direction: f64, anchor: Option<(f64, f64)>) {
        self.zoom_to(stepped(self.effective(), direction), anchor);
    }

    pub(super) fn is_fit(&self) -> bool {
        self.fit.get()
    }

    pub(super) fn set_fit(&self) {
        self.fit.set(true);
        self.scale.set(1.0);
        self.apply();
    }

    fn toggle(&self, anchor: Option<(f64, f64)>) {
        if self.fit.get() {
            self.zoom_to(1.0, anchor);
        } else {
            self.set_fit();
        }
    }
}

/// Starts fitted and zooms with the wheel, a pinch, buttons, keys or a double-click. `actions`
/// adds what needs the original media. Returns the window for the caller to follow the paintable.
pub(crate) fn present_image_viewer(
    parent: &impl IsA<gtk::Widget>,
    paintable: &gdk::Paintable,
    title: &str,
    actions: ViewerActions,
) -> gtk::Window {
    let viewer = build_viewer(parent, paintable, title, actions);
    viewer.window.present();
    viewer.window
}

pub(super) struct Viewer {
    pub(super) window: gtk::Window,
    pub(super) zoom: Rc<Zoom>,
    pub(super) header: gtk::HeaderBar,
    pub(super) scrolled: gtk::ScrolledWindow,
    /// Viewer actions toast here, as the viewer has focus and the window under it is out of sight.
    pub(super) toasts: adw::ToastOverlay,
}

pub(super) fn build_viewer(
    parent: &impl IsA<gtk::Widget>,
    paintable: &gdk::Paintable,
    title: &str,
    actions: ViewerActions,
) -> Viewer {
    let window = gtk::Window::builder()
        .title(if title.is_empty() {
            gettextrs::gettext("Image")
        } else {
            crate::support::chars::visible(title)
        })
        .default_width(900)
        .default_height(700)
        .build();
    crate::support::widgets::close_on_ctrl_w(&window);
    let root = parent.root().and_downcast::<gtk::Window>();
    if let Some(root) = &root {
        window.set_transient_for(Some(root));
        // GTK skips destroy-with-parent while the parent is referenced, so a leftover window keeps
        // the app running. Close on the parent's unrealize, as a hidden window stays realized.
        window.set_destroy_with_parent(true);
        let viewer = window.downgrade();
        let handler = root.connect_unrealize(move |_| {
            if let Some(viewer) = viewer.upgrade() {
                viewer.destroy();
            }
        });
        let (parent, handler) = (root.downgrade(), std::cell::Cell::new(Some(handler)));
        window.connect_unrealize(move |_| {
            if let (Some(parent), Some(handler)) = (parent.upgrade(), handler.take()) {
                parent.disconnect(handler);
            }
        });
    }
    // A window with only a transient parent doesn't trigger the `window_added` hook, so join
    // the application explicitly. The hook then fits the window to a small screen.
    crate::support::platform::join_application(&window, root.as_ref());
    // The row shares the paintable, so closing the viewer restores the previous playing state.
    let animation = paintable.downcast_ref::<crate::models::AnimatedPaintable>();
    if let Some(animation) = animation {
        let restore_to = animation.is_playing();
        animation.set_playing(true);
        // `unrealize` fires once for `close()` and for a destroy. `destroy` waits for the
        // last reference to the window.
        window.connect_unrealize(weak!(animation, move |_| animation.set_playing(restore_to)));
    }
    let picture = gtk::Picture::for_paintable(paintable);
    picture.set_can_shrink(true);
    let scrolled = gtk::ScrolledWindow::builder()
        .child(&picture)
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&scrolled));
    window.set_child(Some(&toasts));

    let zoom = Rc::new(Zoom {
        scale: Cell::new(1.0),
        fit: Cell::new(true),
        picture,
        scrolled: scrolled.clone(),
        label: gtk::Label::new(None),
        action_in: gio::SimpleAction::new("zoom-in", None),
        action_out: gio::SimpleAction::new("zoom-out", None),
    });
    // Closures hold the zoom weakly and the window owns it. A strong reference from the zoom's own
    // action or widget would form a cycle that keeps the image alive after the window closes.
    let owned = zoom.clone();
    window.connect_destroy(move |_| {
        let _ = Rc::strong_count(&owned);
    });
    let available = install_actions(&window, &zoom, paintable, actions);
    let header = build_header(&zoom, available, animation);
    window.set_titlebar(Some(&header));
    install_controls(&window, &zoom);
    zoom.apply();
    Viewer {
        window,
        zoom,
        header,
        scrolled,
        toasts,
    }
}

#[derive(Default, Clone, Copy)]
struct Available {
    copy: bool,
    save: bool,
    open: bool,
}

fn install_actions(
    window: &gtk::Window,
    zoom: &Rc<Zoom>,
    paintable: &gdk::Paintable,
    actions: ViewerActions,
) -> Available {
    let mut available = Available::default();
    let group = gio::SimpleActionGroup::new();
    group.add_action(&zoom.action_in);
    group.add_action(&zoom.action_out);
    zoom.action_in
        .connect_activate(weak!(zoom, move |_, _| zoom.step(1.0, None)));
    zoom.action_out
        .connect_activate(weak!(zoom, move |_, _| zoom.step(-1.0, None)));
    let fit = gio::SimpleAction::new("fit", None);
    fit.connect_activate(weak!(zoom, move |_, _| zoom.set_fit()));
    group.add_action(&fit);
    let actual = gio::SimpleAction::new("actual", None);
    actual.connect_activate(weak!(zoom, move |_, _| zoom.zoom_to(1.0, None)));
    group.add_action(&actual);
    // Same start/stop as the row badge. A user can freeze a frame without closing the window.
    if let Some(animation) = paintable.downcast_ref::<crate::models::AnimatedPaintable>() {
        let toggle = gio::SimpleAction::new("animation", None);
        toggle.connect_activate(weak!(animation, move |_, _| animation
            .set_playing(!animation.is_playing())));
        group.add_action(&toggle);
    }
    // Only a static image offers Copy, as an animation can't be copied as a single frame.
    if paintable.is::<gdk::Texture>() {
        let copy = gio::SimpleAction::new("copy", None);
        copy.connect_activate(glib::clone!(
            #[weak]
            window,
            #[weak]
            zoom,
            move |_, _| {
                if let Some(texture) = on_screen_texture(&zoom.picture) {
                    window.clipboard().set_texture(&texture);
                }
            }
        ));
        zoom.picture
            .connect_paintable_notify(weak!(copy, move |picture| copy
                .set_enabled(on_screen_texture(picture).is_some())));
        group.add_action(&copy);
        available.copy = true;
    }
    for (name, callback) in [("save", actions.save), ("open", actions.open_external)] {
        let Some(callback) = callback else {
            continue;
        };
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(move |_, _| callback());
        group.add_action(&action);
        if name == "save" {
            available.save = true;
        } else {
            available.open = true;
        }
    }
    window.insert_action_group("viewer", Some(&group));
    available
}

fn animation_button(animation: &crate::models::AnimatedPaintable) -> gtk::Button {
    let button = gtk::Button::new();
    let avatar = glib::clone!(
        #[weak]
        animation,
        #[weak]
        button,
        move || {
            let (icon, tooltip) = super::media::animation_badge_look(animation.is_playing());
            button.set_icon_name(icon);
            button.set_tooltip_text(Some(&tooltip));
            button.update_property(&[gtk::accessible::Property::Label(&tooltip)]);
        }
    );
    avatar();
    button.connect_clicked(move |button| {
        crate::logging::warn_err(
            "viewer.animation action not found",
            button.activate_action("viewer.animation", None),
        );
        avatar();
    });
    button
}

fn build_header(
    zoom: &Rc<Zoom>,
    available: Available,
    animation: Option<&crate::models::AnimatedPaintable>,
) -> gtk::HeaderBar {
    let header = gtk::HeaderBar::new();
    let button = |icon: &str, action: &str, tooltip: String| {
        let button = gtk::Button::from_icon_name(icon);
        button.set_action_name(Some(action));
        button.set_tooltip_text(Some(&tooltip));
        button.update_property(&[gtk::accessible::Property::Label(&tooltip)]);
        button
    };
    pack_zoom_controls(&header, zoom, &button);
    if let Some(animation) = animation {
        header.pack_start(&animation_button(animation));
    }
    for (icon, action, tooltip, present) in [
        (
            "document-open-symbolic",
            "viewer.open",
            gettextrs::gettext("Open in another app"),
            available.open,
        ),
        (
            "document-save-symbolic",
            "viewer.save",
            gettextrs::gettext("Save image"),
            available.save,
        ),
        (
            "edit-copy-symbolic",
            "viewer.copy",
            gettextrs::gettext("Copy image"),
            available.copy,
        ),
    ] {
        if present {
            header.pack_end(&button(icon, action, tooltip));
        }
    }
    header
}

fn pack_zoom_controls(
    header: &gtk::HeaderBar,
    zoom: &Zoom,
    button: &dyn Fn(&str, &str, String) -> gtk::Button,
) {
    header.pack_start(&button(
        "zoom-out-symbolic",
        "viewer.zoom-out",
        gettextrs::gettext("Zoom out"),
    ));
    zoom.label.set_width_chars(5);
    zoom.label.add_css_class("dimmed");
    header.pack_start(&zoom.label);
    header.pack_start(&button(
        "zoom-in-symbolic",
        "viewer.zoom-in",
        gettextrs::gettext("Zoom in"),
    ));
    header.pack_start(&button(
        "zoom-fit-best-symbolic",
        "viewer.fit",
        gettextrs::gettext("Fit to window"),
    ));
}

fn install_controls(window: &gtk::Window, zoom: &Rc<Zoom>) {
    install_keys(window, zoom);
    install_scroll(zoom);
    install_pinch(zoom);
    install_click(zoom);
    install_drag(zoom);
    install_menu(window, zoom);
}

// Ctrl+W comes from `crate::support::widgets::close_on_ctrl_w`.
fn install_keys(window: &gtk::Window, zoom: &Rc<Zoom>) {
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[weak]
        zoom,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _, state| {
            let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
            if let Some(name) = clipboard_action(keyval, ctrl) {
                return match WidgetExt::activate_action(&window, name, None) {
                    Ok(()) => glib::Propagation::Stop,
                    Err(_) => glib::Propagation::Proceed,
                };
            }
            match keyval {
                gdk::Key::Escape => window.close(),
                gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => zoom.step(1.0, None),
                gdk::Key::minus | gdk::Key::KP_Subtract => zoom.step(-1.0, None),
                gdk::Key::_0 | gdk::Key::KP_0 if ctrl => zoom.zoom_to(1.0, None),
                gdk::Key::_0 | gdk::Key::KP_0 => zoom.set_fit(),
                gdk::Key::_1 | gdk::Key::KP_1 => zoom.zoom_to(1.0, None),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    ));
    window.add_controller(keys);
}

fn on_screen_texture(picture: &gtk::Picture) -> Option<gdk::Texture> {
    picture.paintable().and_downcast::<gdk::Texture>()
}

// Caps Lock gives the capital letter.
fn clipboard_action(keyval: gdk::Key, ctrl: bool) -> Option<&'static str> {
    match keyval.to_lower() {
        gdk::Key::c if ctrl => Some("viewer.copy"),
        gdk::Key::s if ctrl => Some("viewer.save"),
        _ => None,
    }
}

fn install_scroll(zoom: &Rc<Zoom>) {
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let accum = Rc::new(Cell::new(0.0));
    let pointer = Rc::new(Cell::new((0.0, 0.0)));
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(glib::clone!(
        #[strong]
        pointer,
        move |_, x, y| pointer.set((x, y))
    ));
    zoom.scrolled.add_controller(motion);
    scroll.connect_scroll(glib::clone!(
        #[weak]
        zoom,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, _dx, dy| {
            // The text-zoom accumulator turns a touchpad flick into steps. Only the sign of a
            // step matters here.
            crate::appearance::accumulate_zoom_scroll(&accum, dy, controller.unit(), |delta| {
                zoom.step(delta, Some(pointer.get()));
            });
            glib::Propagation::Stop
        }
    ));
    zoom.scrolled.add_controller(scroll);
}

fn install_pinch(zoom: &Rc<Zoom>) {
    let gesture = gtk::GestureZoom::new();
    let start = Rc::new(Cell::new(1.0));
    gesture.connect_begin(glib::clone!(
        #[strong]
        start,
        #[weak]
        zoom,
        move |_, _| start.set(zoom.effective())
    ));
    gesture.connect_scale_changed(weak!(zoom, move |gesture, scale| zoom
        .zoom_to(start.get() * scale, gesture.bounding_box_center())));
    zoom.scrolled.add_controller(gesture);
}

// A single click does nothing: the same press starts a pan.
fn install_click(zoom: &Rc<Zoom>) {
    let click = gtk::GestureClick::new();
    click.connect_pressed(weak!(zoom, move |_, presses, x, y| {
        if presses == 2 {
            zoom.toggle(Some((x, y)));
        }
    }));
    zoom.picture.add_controller(click);
}

fn install_drag(zoom: &Rc<Zoom>) {
    let drag = gtk::GestureDrag::new();
    let start = Rc::new(Cell::new((0.0, 0.0)));
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        start,
        #[weak]
        zoom,
        move |_, _, _| {
            start.set((
                zoom.scrolled.hadjustment().value(),
                zoom.scrolled.vadjustment().value(),
            ));
        }
    ));
    drag.connect_drag_update(weak!(zoom, move |_, x, y| {
        let (h, v) = start.get();
        zoom.scrolled.hadjustment().set_value(h - x);
        zoom.scrolled.vadjustment().set_value(v - y);
    }));
    zoom.picture.add_controller(drag);
    zoom.picture.set_cursor_from_name(Some("grab"));
}

fn viewer_menu() -> gio::Menu {
    let item = |label: String, action: &str, accel: Option<&str>| {
        let item = gio::MenuItem::new(Some(&label), Some(action));
        item.set_attribute_value("hidden-when", Some(&"action-missing".to_variant()));
        if let Some(accel) = accel {
            item.set_attribute_value("accel", Some(&accel.to_variant()));
        }
        item
    };
    let menu = gio::Menu::new();
    let zooming = gio::Menu::new();
    for (label, action, accel) in [
        (
            gettextrs::gettext("_Zoom In"),
            "viewer.zoom-in",
            Some("<Control>plus"),
        ),
        (
            gettextrs::gettext("Z_oom Out"),
            "viewer.zoom-out",
            Some("<Control>minus"),
        ),
        (
            gettextrs::gettext("_Actual Size"),
            "viewer.actual",
            Some("<Control>0"),
        ),
        (gettextrs::gettext("_Fit to Window"), "viewer.fit", None),
    ] {
        zooming.append_item(&item(label, action, accel));
    }
    menu.append_section(None, &zooming);
    let file = gio::Menu::new();
    for (label, action, accel) in [
        (
            gettextrs::gettext("_Copy Image"),
            "viewer.copy",
            Some("<Control>c"),
        ),
        (
            gettextrs::gettext("_Save Image…"),
            "viewer.save",
            Some("<Control>s"),
        ),
        (
            gettextrs::gettext("O_pen in Another App"),
            "viewer.open",
            None,
        ),
    ] {
        file.append_item(&item(label, action, accel));
    }
    menu.append_section(None, &file);
    menu
}

fn open_menu(picture: &gtk::Picture, menu: &gio::Menu, x: i32, y: i32) {
    let popover = gtk::PopoverMenu::from_model(Some(menu));
    popover.set_parent(picture);
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(x, y, 1, 1)));
    crate::support::widgets::unparent_when_closed(&popover);
    popover.popup();
}

fn install_menu(window: &gtk::Window, zoom: &Rc<Zoom>) {
    let menu = viewer_menu();
    let gesture = gtk::GestureClick::new();
    gesture.set_button(gdk::BUTTON_SECONDARY);
    gesture.connect_pressed(glib::clone!(
        #[weak]
        zoom,
        #[strong]
        menu,
        move |gesture, _, x, y| {
            #[expect(clippy::cast_possible_truncation)]
            open_menu(&zoom.picture, &menu, x as i32, y as i32);
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }
    ));
    zoom.picture.add_controller(gesture);
    let picture = zoom.picture.downgrade();
    crate::support::keys::on_menu_key(window, move |_| {
        let Some(picture) = picture.upgrade() else {
            return false;
        };
        open_menu(&picture, &menu, picture.width() / 2, picture.height() / 2);
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(value: u8) -> gdk::Texture {
        gdk::MemoryTexture::new(
            1,
            1,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(vec![value, 0, 0, 255]),
            4,
        )
        .upcast()
    }

    fn copied(window: &gtk::Window) -> Option<gdk::Texture> {
        let content = window.clipboard().content()?;
        content
            .value(gdk::Texture::static_type())
            .ok()?
            .get::<gdk::Texture>()
            .ok()
    }

    #[test]
    fn copy_takes_visible_image() {
        skip_without_gtk!();
        let parent = gtk::Window::new();
        let (first, second) = (pixel(1), pixel(2));
        let viewer = build_viewer(
            &parent,
            first.upcast_ref(),
            "a.png",
            ViewerActions {
                save: None,
                open_external: None,
            },
        );
        viewer.zoom.picture.set_paintable(Some(&second));
        WidgetExt::activate_action(&viewer.window, "viewer.copy", None).expect("the action");
        let copied = copied(&viewer.window);
        assert_eq!(copied, Some(second));
        viewer.window.destroy();
        parent.destroy();
    }

    #[test]
    fn shortcuts_ignore_caps_lock() {
        assert_eq!(clipboard_action(gdk::Key::c, true), Some("viewer.copy"));
        assert_eq!(clipboard_action(gdk::Key::C, true), Some("viewer.copy"));
        assert_eq!(clipboard_action(gdk::Key::S, true), Some("viewer.save"));
        assert_eq!(clipboard_action(gdk::Key::c, false), None);
        assert_eq!(clipboard_action(gdk::Key::x, true), None);
    }

    #[test]
    fn closed_viewer_frees_zoom() {
        skip_without_gtk!();
        let parent = gtk::Window::new();
        let texture = gdk::MemoryTexture::new(
            1,
            1,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_static(&[0, 0, 0, 255]),
            4,
        );
        let viewer = build_viewer(
            &parent,
            texture.upcast_ref(),
            "a.png",
            ViewerActions {
                save: None,
                open_external: None,
            },
        );
        let zoom = Rc::downgrade(&viewer.zoom);
        let window = viewer.window.clone();
        drop(viewer);
        window.destroy();
        drop(window);
        crate::test_support::pump();
        assert!(zoom.upgrade().is_none(), "zoom outlived window");
        parent.destroy();
    }

    #[test]
    fn zoom_clamps_to_range() {
        assert!((clamp_zoom(1.0) - 1.0).abs() < f64::EPSILON);
        assert!((clamp_zoom(0.001) - MIN_ZOOM).abs() < f64::EPSILON);
        assert!((clamp_zoom(99.0) - MAX_ZOOM).abs() < f64::EPSILON);
    }

    #[test]
    fn zoom_step_saturates_at_limits() {
        let scale = stepped(1.0, 1.0);
        assert!((scale - ZOOM_FACTOR).abs() < f64::EPSILON);
        assert!((stepped(scale, -1.0) - 1.0).abs() < 1e-9);
        assert!((stepped(4.0, 1.0) - 5.0).abs() < 1e-9);
        assert!((stepped(MAX_ZOOM, 1.0) - MAX_ZOOM).abs() < f64::EPSILON);
        assert!((stepped(MIN_ZOOM, -1.0) - MIN_ZOOM).abs() < f64::EPSILON);
    }

    #[test]
    fn fit_scale_never_enlarges() {
        assert!((fit_scale((2000.0, 1000.0), (500.0, 500.0)) - 0.25).abs() < 1e-9);
        assert!((fit_scale((1000.0, 2000.0), (500.0, 500.0)) - 0.25).abs() < 1e-9);
        assert!((fit_scale((100.0, 100.0), (900.0, 700.0)) - 1.0).abs() < f64::EPSILON);
        assert!((fit_scale((0.0, 0.0), (900.0, 700.0)) - 1.0).abs() < f64::EPSILON);
        assert!((fit_scale((800.0, 600.0), (0.0, 0.0)) - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn scaled_size_min_one_pixel() {
        assert_eq!(scaled_size((800.0, 600.0), 2.0), (1600, 1200));
        assert_eq!(scaled_size((801.0, 601.0), 0.5), (401, 301));
        assert_eq!(scaled_size((2.0, 2.0), MIN_ZOOM), (1, 1));
    }

    #[test]
    fn anchored_zoom_keeps_point() {
        // The pointer is 100px into the viewport and 200px along the image.
        // At twice the scale the point is 400px along, so the offset is 300.
        assert!((anchor_value(100.0, 100.0, 1.0, 2.0) - 300.0).abs() < 1e-9);
        assert!((anchor_value(300.0, 100.0, 2.0, 1.0) - 100.0).abs() < 1e-9);
        assert!((anchor_value(0.0, 10.0, 1.0, 0.5) - 0.0).abs() < f64::EPSILON);
        assert!((anchor_value(42.0, 10.0, 0.0, 2.0) - 42.0).abs() < f64::EPSILON);
    }

    #[test]
    fn viewer_menu_follows_menu_rules() {
        use crate::support::menu_case::rules;
        let menu = super::viewer_menu();
        assert!(crate::support::menu_case::broken(&menu).is_empty());
        let read = rules::sections(&menu);
        assert!(rules::faults(&read).is_empty());
        assert_eq!(
            rules::plain_labels(&read),
            [
                vec!["Zoom In", "Zoom Out", "Actual Size", "Fit to Window"],
                vec!["Copy Image", "Save Image…", "Open in Another App"],
            ]
        );
        let keys: Vec<Option<&str>> = read
            .iter()
            .flatten()
            .map(|item| item.accel.as_deref())
            .collect();
        assert_eq!(
            keys,
            [
                Some("<Control>plus"),
                Some("<Control>minus"),
                Some("<Control>0"),
                None,
                Some("<Control>c"),
                Some("<Control>s"),
                None
            ]
        );
    }

    #[test]
    fn label_says_fit_or_percentage() {
        assert_eq!(zoom_label(true, 2.5), "Fit");
        assert_eq!(zoom_label(false, 1.0), "100%");
        assert_eq!(zoom_label(false, 2.5), "250%");
        assert_eq!(zoom_label(false, 0.125), "13%");
    }
}
