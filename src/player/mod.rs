//! Video player. GTK decodes through `gtk::MediaFile`, but the bar, sizing and behavior are ours.
//! A new file never autoplays, mapping doesn't start it, and unmapping pauses it.

mod controls;
mod imp;
mod signal_handlers;
pub(crate) mod state;

use adw::subclass::prelude::*;
use gtk::gio;
use gtk::prelude::*;

use crate::settings::VIDEO_VOLUME;

const SAVE_VOLUME_AFTER_MS: u64 = 400;

thread_local! {
    static UNSAVED_VOLUME: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
    // A drag reports every motion. Write the level once, after the drag ends.
    static SAVE_VOLUME: Box<dyn Fn()> = Box::new(crate::support::debounce::settle_kept(
        SAVE_VOLUME_AFTER_MS,
        save_unsaved_volume,
    ));
}

// Writes a level that a drag set and the settings file doesn't have yet. Also called on unmap,
// since the debounce wait ends with the main loop.
fn save_unsaved_volume() {
    if let Some(volume) = UNSAVED_VOLUME.take() {
        VIDEO_VOLUME.set(volume);
    }
}

fn stored_volume() -> f64 {
    UNSAVED_VOLUME.get().unwrap_or_else(|| VIDEO_VOLUME.get())
}

glib::wrapper! {
    pub struct Player(ObjectSubclass<imp::Player>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Player {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Player {
    /// Fits the video in a `max_w` x `max_h` box at its aspect ratio, and `None` fills the parent.
    pub(crate) fn set_bounds(&self, bounds: Option<(i32, i32)>) {
        self.imp().bounds.set(bounds);
        self.queue_resize();
    }

    /// Action for the viewer button and for a double click, and `None` hides the button.
    pub(crate) fn set_enlarge_action(&self, action: Option<&str>) {
        let controls = self.imp().controls();
        controls.enlarge.set_action_name(action);
        controls.enlarge.set_visible(action.is_some());
        self.imp().enlarge_action.replace(action.map(str::to_owned));
    }

    pub(crate) fn enlarge_action(&self) -> Option<String> {
        self.imp().enlarge_action.borrow().clone()
    }

    /// Action that opens the file in another app, offered by the notice.
    pub(crate) fn set_open_action(&self, action: Option<&'static str>) {
        self.imp().open_action.set(action);
    }

    pub(crate) fn open_action(&self) -> Option<&'static str> {
        self.imp().open_action.get()
    }

    /// Loads `file` paused and muted at the stored level, and `None` drops the stream. Audio gets
    /// its sound back at prepare (`state::sound_on_at_prepare`), but video stays muted.
    /// The previous stream is retired, never cleared (`crate::support::media`).
    pub(crate) fn set_file(&self, file: Option<&gio::File>) {
        let imp = self.imp();
        imp.no_frame_reported.set(false);
        imp.sound_touched.set(false);
        let media = file.map(|file| {
            let media = crate::support::media::open(file);
            media.set_volume(state::volume(stored_volume()));
            media.set_muted(true);
            signal_handlers::stream(self, &media);
            media
        });
        imp.picture.set_paintable(media.as_ref());
        if let Some(old) = imp.media.replace(media) {
            crate::support::media::retire(old);
        }
        imp.refresh();
        self.queue_resize();
    }

    pub(crate) fn file(&self) -> Option<gio::File> {
        self.stream().and_then(|stream| stream.file())
    }

    pub(crate) fn stream(&self) -> Option<gtk::MediaFile> {
        self.imp().stream()
    }

    pub(crate) fn play(&self) {
        if let Some(stream) = self.stream() {
            if stream.is_ended() {
                stream.seek(0);
            }
            stream.play();
        }
    }

    pub(crate) fn pause(&self) {
        if let Some(stream) = self.stream() {
            stream.pause();
        }
    }

    pub(crate) fn toggle(&self) {
        match self.stream() {
            Some(stream) if stream.is_playing() => stream.pause(),
            Some(_) => self.play(),
            None => {}
        }
    }

    /// Applies to this video only, and the next one starts muted.
    pub(crate) fn set_muted(&self, muted: bool) {
        self.imp().sound_touched.set(true);
        if let Some(stream) = self.stream() {
            let level = state::level_for_sound_on(stream.volume());
            if !muted && level > stream.volume() {
                // A level of 0 plays nothing.
                self.set_volume(level);
                return;
            }
            stream.set_muted(muted);
        }
        self.imp().refresh();
    }

    /// Sets the level for this video and the next, and turns the sound on.
    /// The settings file is written after the drag.
    pub(crate) fn set_volume(&self, volume: f64) {
        let volume = state::volume(volume);
        self.imp().sound_touched.set(true);
        if let Some(stream) = self.stream() {
            stream.set_volume(volume);
            stream.set_muted(false);
        }
        UNSAVED_VOLUME.set(Some(volume));
        SAVE_VOLUME.with(|save| save());
        self.imp().refresh();
    }

    #[cfg(test)]
    pub(crate) fn controls_shown(&self) -> bool {
        self.imp().controls().revealer.reveals_child()
    }

    /// Calls `f` once per file whose video isn't shown, when the track has no frame or the
    /// stream fails.
    pub(crate) fn connect_no_frame<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("no-frame", false, move |values| {
            if let Some(player) = values.first().and_then(|value| value.get::<Self>().ok()) {
                f(&player);
            }
            None
        })
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod figures;
