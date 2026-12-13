//! `GdkPaintable` that plays an animated image on a timer. It parks when no `snapshot` runs
//! between frames, and the next `snapshot` restarts it. A pause (`playing` false) stays paused.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant, SystemTime};

use gtk::gdk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod avatar;

// Minimum frame delay, so a GIF with 0 ms frames can't spin the main loop.
const MIN_FRAME_DELAY: Duration = Duration::from_millis(20);

// Pixel bytes per second one animation may send to the renderer. Frames are full-canvas
// textures at 4 bytes per pixel. On the GTK thread 2000x2000 took 8 ms and 1000x1000 took 2 ms.
const MAX_FRAME_BYTES_PER_SECOND: u64 = 25_000_000;

// Idle time (parked or paused) before decoded frames are freed, and the encoded bytes too
// when a [`Refetch`] can read them again.
const RELEASE_AFTER: Duration = Duration::from_secs(30);

const RELOAD_RETRY: Duration = Duration::from_secs(10);

/// Reads an animation's encoded bytes again, for example from the media cache.
pub(crate) type Refetch =
    std::rc::Rc<dyn Fn() -> futures_util::future::LocalBoxFuture<'static, Option<glib::Bytes>>>;

#[derive(Default)]
pub struct RefetchCell(RefCell<Option<Refetch>>);

impl std::fmt::Debug for RefetchCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.borrow().is_some() {
            "Refetch"
        } else {
            "None"
        })
    }
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct AnimatedPaintable {
        pub iter: RefCell<Option<gdk_pixbuf::PixbufAnimationIter>>,
        pub frame: RefCell<Option<gdk::Texture>>,
        pub width: Cell<i32>,
        pub height: Cell<i32>,
        /// Drawn since the last frame. `snapshot` sets it and `advance` clears it.
        pub drawn: Cell<bool>,
        pub ticking: Cell<bool>,
        /// Playback wanted. False is a pause that `snapshot` must not undo, while parking keeps it
        /// true.
        pub playing: Cell<bool>,
        /// Encoded bytes, kept so a release can be undone.
        pub source: RefCell<Option<glib::Bytes>>,
        pub idle_since: Cell<Option<Instant>>,
        pub release_pending: Cell<bool>,
        pub reloading: Cell<bool>,
        /// Time of the last failed reload. Repaints wait `RELOAD_RETRY` before trying again.
        pub reload_failed: Cell<Option<Instant>>,
        pub refetch: super::RefetchCell,
        /// Draws a centered square crop for avatars. See `avatar.rs`.
        pub square: Cell<bool>,
        /// First frame, shown by avatars that hold still.
        pub first: RefCell<Option<gdk::Texture>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AnimatedPaintable {
        const NAME: &'static str = "BreveAnimatedPaintable";
        type Type = super::AnimatedPaintable;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for AnimatedPaintable {
        fn constructed(&self) {
            self.parent_constructed();
            crate::support::metrics::track_animation(1);
        }

        fn dispose(&self) {
            crate::support::metrics::track_animation(-1);
        }
    }

    impl PaintableImpl for AnimatedPaintable {
        fn intrinsic_width(&self) -> i32 {
            if self.square.get() {
                self.width.get().min(self.height.get())
            } else {
                self.width.get()
            }
        }

        fn intrinsic_height(&self) -> i32 {
            if self.square.get() {
                self.width.get().min(self.height.get())
            } else {
                self.height.get()
            }
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            self.drawn.set(true);
            if self.playing.get() && !self.ticking.get() {
                // Back on screen after a park. A repaint must not undo a pause.
                self.obj().schedule_next();
            }
            if let Some(frame) = self.frame.borrow().as_ref() {
                if self.square.get() {
                    super::avatar::snapshot_cover(frame, snapshot, width, height);
                } else {
                    frame.snapshot(snapshot, width, height);
                }
            }
        }
    }
}

// Shortest frame delay for a canvas: `MIN_FRAME_DELAY`, raised with the area to stay under
// `MAX_FRAME_BYTES_PER_SECOND`.
fn min_frame_delay(width: i32, height: i32) -> Duration {
    let side = |edge: i32| u64::try_from(edge).unwrap_or(0);
    let bytes = side(width).saturating_mul(side(height)).saturating_mul(4);
    let micros = bytes
        .saturating_mul(1_000_000)
        .div_ceil(MAX_FRAME_BYTES_PER_SECOND);
    Duration::from_micros(micros).max(MIN_FRAME_DELAY)
}

fn frame_delay(delay: Duration, width: i32, height: i32) -> Duration {
    delay.max(min_frame_delay(width, height))
}

glib::wrapper! {
    pub struct AnimatedPaintable(ObjectSubclass<imp::AnimatedPaintable>)
        @implements gdk::Paintable;
}

pub(crate) use crate::models::avatar::frames::may_animate;

/// Decodes `bytes` on a worker. Refuses a header past the animation limit first.
/// The GIF loader allocates the whole declared canvas and keeps every frame it plays.
pub(crate) async fn load(bytes: &glib::Bytes) -> Option<gdk_pixbuf::PixbufAnimation> {
    let header = bytes.clone();
    if !crate::support::runtime::spawn_decode(move || {
        crate::models::animatable_size(&header)
            && crate::models::avatar::frames::log_animation_fits_bytes(&header)
    })
    .await
    .unwrap_or(false)
    {
        return None;
    }
    let stream = gtk::gio::MemoryInputStream::from_bytes(bytes);
    gdk_pixbuf::PixbufAnimation::from_stream_future(&stream)
        .await
        .ok()
}

/// Decodes `bytes` into an [`AnimatedPaintable`]; `None` for a static image or a failed decode.
/// With `autoplay` false it holds the first frame.
pub(crate) async fn animated_paintable_from_bytes(
    bytes: glib::Bytes,
    autoplay: bool,
) -> Option<gdk::Paintable> {
    if !may_animate(&bytes) {
        return None;
    }
    let animation = load(&bytes).await?;
    if animation.is_static_image() {
        return None;
    }
    let paintable = if autoplay {
        AnimatedPaintable::new(&animation, &bytes)
    } else {
        AnimatedPaintable::new_paused(&animation, &bytes)
    };
    Some(paintable.upcast())
}

impl AnimatedPaintable {
    /// Playing paintable for a multi-frame animation. Callers check `is_static_image()` first.
    pub(crate) fn new(animation: &gdk_pixbuf::PixbufAnimation, source: &glib::Bytes) -> Self {
        Self::build(animation, source, true)
    }

    fn new_paused(animation: &gdk_pixbuf::PixbufAnimation, source: &glib::Bytes) -> Self {
        Self::build(animation, source, false)
    }

    fn build(animation: &gdk_pixbuf::PixbufAnimation, source: &glib::Bytes, playing: bool) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().width.set(animation.width());
        obj.imp().height.set(animation.height());
        obj.imp().playing.set(playing);
        obj.imp().source.replace(Some(source.clone()));
        let iter = animation.iter(Some(SystemTime::now()));
        obj.set_frame(&iter.pixbuf());
        obj.imp().iter.replace(Some(iter));
        if playing {
            obj.schedule_next();
        } else {
            obj.note_idle();
        }
        obj
    }

    /// Starting sets `drawn`, or the first `advance` would park the animation before a `snapshot`.
    pub(crate) fn set_playing(&self, playing: bool) {
        if self.imp().playing.replace(playing) == playing {
            return;
        }
        if playing {
            self.imp().drawn.set(true);
            // An explicit start retries a failed reload at once.
            self.imp().reload_failed.set(None);
            self.schedule_next();
        } else {
            self.note_idle();
        }
        // A stop lets the pending timeout run and return. No handle is kept.
    }

    /// Whether playback is wanted, which stays true while parked off screen.
    pub(crate) fn is_playing(&self) -> bool {
        self.imp().playing.get()
    }

    fn set_frame(&self, pixbuf: &gdk_pixbuf::Pixbuf) {
        self.imp()
            .frame
            .replace(Some(gdk::Texture::for_pixbuf(pixbuf)));
    }

    fn schedule_next(&self) {
        if !self.imp().playing.get() || self.imp().ticking.get() {
            return;
        }
        self.imp().idle_since.set(None);
        if self.imp().iter.borrow().is_none() {
            self.reload();
            return;
        }
        let Some(delay) = self
            .imp()
            .iter
            .borrow()
            .as_ref()
            .and_then(gdk_pixbuf::PixbufAnimationIter::delay_time)
        else {
            return;
        };
        self.imp().ticking.set(true);
        glib::timeout_add_local_once(
            frame_delay(delay, self.imp().width.get(), self.imp().height.get()),
            weak!(self as this, move || this.advance()),
        );
    }

    fn advance(&self) {
        self.imp().ticking.set(false);
        // A pause came after the schedule. Skip this frame.
        if !self.imp().playing.get() {
            return;
        }
        // No repaint since the last frame. Park until `snapshot` runs again.
        if !self.imp().drawn.replace(false) {
            self.note_idle();
            return;
        }
        let pixbuf = {
            let borrow = self.imp().iter.borrow();
            let Some(iter) = borrow.as_ref() else { return };
            iter.advance(SystemTime::now());
            iter.pixbuf()
        };
        self.set_frame(&pixbuf);
        self.invalidate_contents();
        self.schedule_next();
    }

    pub(crate) fn set_refetch(
        &self,
        refetch: impl Fn() -> futures_util::future::LocalBoxFuture<'static, Option<glib::Bytes>>
            + 'static,
    ) {
        self.imp()
            .refetch
            .0
            .replace(Some(std::rc::Rc::new(refetch)));
    }

    fn reload(&self) {
        let kept = self.imp().source.borrow().clone();
        let refetch = self.imp().refetch.0.borrow().clone();
        if kept.is_none() && refetch.is_none() {
            return;
        }
        let failed = self.imp().reload_failed.get();
        if failed.is_some_and(|at| at.elapsed() < RELOAD_RETRY) {
            return;
        }
        if self.imp().reloading.replace(true) {
            return;
        }
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let bytes = match (kept, refetch) {
                (Some(bytes), _) => Some(bytes),
                (None, Some(refetch)) => refetch().await,
                (None, None) => None,
            };
            let animation = match &bytes {
                Some(bytes) => load(bytes).await,
                None => None,
            };
            let Some(this) = weak.upgrade() else {
                return;
            };
            this.imp().reloading.set(false);
            let failed = animation.is_none().then(Instant::now);
            this.imp().reload_failed.set(failed);
            if this.imp().source.borrow().is_none() {
                this.imp().source.replace(bytes);
            }
            if let Some(animation) = animation {
                this.imp()
                    .iter
                    .replace(Some(animation.iter(Some(SystemTime::now()))));
                this.schedule_next();
                // Paused during the rebuild, so the frames are idle from now.
                if !this.imp().ticking.get() {
                    this.note_idle();
                }
            }
        });
    }

    fn note_idle(&self) {
        if self.imp().idle_since.get().is_none() {
            self.imp().idle_since.set(Some(Instant::now()));
        }
        self.schedule_release();
    }

    fn schedule_release(&self) {
        if self.imp().release_pending.replace(true) {
            return;
        }
        glib::timeout_add_local_once(
            RELEASE_AFTER,
            weak!(self as this, move || this.release_check()),
        );
    }

    // Frees decoded frames after `RELEASE_AFTER` idle. The current frame stays as the poster.
    fn release_check(&self) {
        self.imp().release_pending.set(false);
        if self.imp().ticking.get() {
            return;
        }
        let Some(idle_since) = self.imp().idle_since.get() else {
            return;
        };
        if self.imp().iter.borrow().is_none() {
            return;
        }
        if idle_since.elapsed() >= RELEASE_AFTER {
            self.imp().iter.replace(None);
            if self.imp().refetch.0.borrow().is_some() {
                self.imp().source.replace(None);
            }
        } else {
            // Active and idle again since the timer started. Wait the full time again.
            self.schedule_release();
        }
    }

    #[cfg(test)]
    fn is_ticking(&self) -> bool {
        self.imp().ticking.get()
    }
}

#[cfg(test)]
mod tests;
