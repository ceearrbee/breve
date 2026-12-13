use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;
use std::time::Instant;

use adw::prelude::BinExt;
use adw::subclass::prelude::*;
use glib::subclass::Signal;
use gtk::gdk;
use gtk::prelude::*;

use super::controls::Controls;
use super::state;

#[derive(Debug, Default)]
pub struct Player {
    pub(super) picture: gtk::Picture,
    pub(super) controls: OnceCell<Controls>,
    /// Stream of the current file. A replaced stream is retired, not cleared.
    pub(super) media: RefCell<Option<gtk::MediaFile>>,
    /// Bounding box of an inline player; `None` fills the parent's space.
    pub(super) bounds: Cell<Option<(i32, i32)>>,
    pub(super) enlarge_action: RefCell<Option<String>>,
    pub(super) open_action: Cell<Option<&'static str>>,
    /// Last pointer motion; `None` while the pointer is outside the player.
    pub(super) motion: Cell<Option<Instant>>,
    pub(super) idle_check: RefCell<Option<glib::SourceId>>,
    pub(super) bar_focus: Cell<bool>,
    pub(super) no_frame_reported: Cell<bool>,
    pub(super) sound_touched: Cell<bool>,
}

#[glib::object_subclass]
impl ObjectSubclass for Player {
    const NAME: &'static str = "BrevePlayer";
    type Type = super::Player;
    type ParentType = adw::Bin;

    fn class_init(klass: &mut Self::Class) {
        klass.set_accessible_role(gtk::AccessibleRole::Group);
    }
}

impl ObjectImpl for Player {
    fn signals() -> &'static [Signal] {
        static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
        SIGNALS.get_or_init(|| vec![Signal::builder("no-frame").build()])
    }

    fn constructed(&self) {
        self.parent_constructed();
        let obj = self.obj();
        obj.add_css_class("video-player");
        // A layout manager would replace `measure`, and the player has its own.
        obj.set_layout_manager(None::<gtk::LayoutManager>);
        obj.set_overflow(gtk::Overflow::Hidden);
        obj.set_focusable(true);
        obj.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Video",
        ))]);
        self.picture.set_content_fit(gtk::ContentFit::Contain);
        self.picture.set_can_shrink(true);
        let offload = gtk::GraphicsOffload::new(Some(&self.picture));
        let controls = Controls::new();
        let overlay = gtk::Overlay::builder().child(&offload).build();
        overlay.add_overlay(&controls.widget);
        obj.set_child(Some(&overlay));
        super::signal_handlers::picture(&obj, &offload);
        super::signal_handlers::bar(&obj, &controls);
        super::signal_handlers::pointer_and_keys(&obj);
        let _ = self.controls.set(controls);
    }

    fn dispose(&self) {
        if let Some(media) = self.media.take() {
            crate::support::media::retire(media);
        }
        if let Some(id) = self.idle_check.take() {
            id.remove();
        }
    }
}

impl WidgetImpl for Player {
    fn request_mode(&self) -> gtk::SizeRequestMode {
        if self.bounds.get().is_some() {
            gtk::SizeRequestMode::HeightForWidth
        } else {
            self.obj()
                .child()
                .map_or(gtk::SizeRequestMode::ConstantSize, |child| {
                    child.request_mode()
                })
        }
    }

    // Fills `bounds` at the stream's aspect ratio and shrinks in a narrow pane,
    // but never below the bar's width.
    fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
        let Some((max_w, max_h)) = self.bounds.get() else {
            return self
                .obj()
                .child()
                .map_or((0, 0, -1, -1), |child| child.measure(orientation, for_size));
        };
        let (width, height) = self.stream().map_or((0, 0), |stream| {
            (stream.intrinsic_width(), stream.intrinsic_height())
        });
        let (box_w, box_h) = state::fill_box(width, height, max_w, max_h);
        let bar = self.controls.get().map_or((0, 0), |controls| {
            let (min_w, ..) = controls.bar.measure(gtk::Orientation::Horizontal, -1);
            let (min_h, ..) = controls.bar.measure(gtk::Orientation::Vertical, -1);
            (min_w, min_h)
        });
        if orientation == gtk::Orientation::Horizontal {
            (bar.0, box_w.max(bar.0), -1, -1)
        } else {
            let tall = state::height_at(box_w, box_h, for_size).max(bar.1);
            (tall, tall, -1, -1)
        }
    }

    fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
        if let Some(child) = self.obj().child() {
            child.allocate(width, height, baseline, None);
        }
    }

    fn unmap(&self) {
        // A video that is out of sight stops playing and doesn't restart.
        self.obj().pause();
        super::save_unsaved_volume();
        self.parent_unmap();
    }
}

impl BinImpl for Player {}

impl Player {
    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(super) fn controls(&self) -> &Controls {
        self.controls.get().expect("built in constructed")
    }

    /// Applies [`state::controls_shown`]. A visible bar on a playing video starts an idle check.
    pub(super) fn update_controls(&self) {
        let controls = self.controls();
        let playing = self.stream().is_some_and(|stream| stream.is_playing());
        let idle = self.motion.get().map(|at| at.elapsed());
        let held = self.bar_focus.get() || controls.sound.is_active();
        let shown = state::controls_shown(playing, idle, held);
        controls.revealer.set_reveal_child(shown);
        self.obj()
            .set_cursor_from_name(if shown { None } else { Some("none") });
        let wait = idle.and_then(|idle| state::IDLE.checked_sub(idle));
        // Read the pending check first. A borrow in the `if let` lives through the body, and the
        // `replace` below would panic.
        let pending = self.idle_check.borrow().is_some();
        if let Some(wait) = state::idle_check_wait(shown, playing, wait, pending) {
            let obj = self.obj();
            let id = glib::timeout_add_local_once(
                wait,
                weak!(obj, move || {
                    obj.imp().idle_check.take();
                    obj.imp().update_controls();
                }),
            );
            self.idle_check.replace(Some(id));
        }
    }

    pub(super) fn owns(&self, stream: &gtk::MediaFile) -> bool {
        self.media.borrow().as_ref() == Some(stream)
    }

    pub(super) fn stream(&self) -> Option<gtk::MediaFile> {
        self.media.borrow().clone()
    }

    pub(super) fn refresh(&self) {
        let controls = self.controls();
        let stream = self.stream();
        let (playing, position, duration) = stream.as_ref().map_or((false, 0, 0), |stream| {
            (stream.is_playing(), stream.timestamp(), stream.duration())
        });
        controls.show_playing(playing);
        controls.show_time(position, duration);
        let (volume, muted) = stream
            .as_ref()
            .map_or((1.0, false), |stream| (stream.volume(), stream.is_muted()));
        controls.show_sound(volume, muted);
        controls.show_silent(
            stream
                .as_ref()
                .is_some_and(|stream| state::is_silent(stream.is_prepared(), stream.has_audio())),
        );
        self.update_controls();
    }

    /// Reports once per file that no video frame is shown.
    pub(super) fn check_video_frame(&self, stream: &gtk::MediaStream, position: i64) {
        if self.no_frame_reported.get()
            || !state::gave_no_frame(stream.has_video(), stream.intrinsic_width(), position)
        {
            return;
        }
        self.no_frame_reported.set(true);
        self.obj().emit_by_name::<()>("no-frame", &[]);
    }

    pub(super) fn key(&self, key: gdk::Key) -> glib::Propagation {
        let obj = self.obj();
        let Some(action) = state::key_action(key) else {
            return glib::Propagation::Proceed;
        };
        let Some(stream) = self.stream() else {
            return glib::Propagation::Proceed;
        };
        match action {
            state::KeyAction::Toggle => obj.toggle(),
            state::KeyAction::Back | state::KeyAction::Forward => {
                let delta = if action == state::KeyAction::Back {
                    -state::STEP
                } else {
                    state::STEP
                };
                stream.seek(state::seek(stream.timestamp(), stream.duration(), delta));
            }
            state::KeyAction::Sound => obj.set_muted(!stream.is_muted()),
            state::KeyAction::Enlarge => {
                let Some(action) = self.enlarge_action.borrow().clone() else {
                    return glib::Propagation::Proceed;
                };
                let _ = obj.activate_action(&action, None);
            }
        }
        glib::Propagation::Stop
    }
}
