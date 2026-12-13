//! Opening and retiring a `gtk::MediaFile`.
//! A finished stream is held, never cleared or reused: its `GstPlay` has a queued pause.

use std::time::Duration;

use gtk::prelude::*;

// How long a stream stays after its end. Its queued work runs in that time.
const HOLD: Duration = Duration::from_secs(10);

pub(crate) fn open(file: &gtk::gio::File) -> gtk::MediaFile {
    let stream = gtk::MediaFile::for_file(file);
    notify_audio_state(&stream);
    stream
}

pub(crate) fn open_path(path: impl AsRef<std::path::Path>) -> gtk::MediaFile {
    let stream = gtk::MediaFile::for_filename(path);
    notify_audio_state(&stream);
    stream
}

// `WirePlumber` hands a live stream's mute to the app's next stream that sets none, and GTK
// sends no mute or level that didn't change. One kept mute made every later video silent. So
// `open` sends both before play: set each to another value and back, before the controls bind
// (a control that follows the mute sets the level to 0). A mute or level set for Breve in the
// system mixer doesn't reach a new stream.
fn notify_audio_state(stream: &gtk::MediaFile) {
    let muted = stream.is_muted();
    stream.set_muted(!muted);
    stream.set_muted(muted);
    let volume = stream.volume();
    stream.set_volume(nudged(volume));
    stream.set_volume(volume);
}

// A level 0.01 away from `volume`, kept inside 0 to 1.
fn nudged(volume: f64) -> f64 {
    if volume >= 0.5 {
        volume - 0.01
    } else {
        volume + 0.01
    }
}

/// Stops `stream` and drops it after its queued work has run. A voice message's
/// `AudioStream` is held the same way.
///
/// A pause queued on a `GstPlay` thread holds no reference, so if the last reference goes
/// there the pause runs on a freed object (`GStreamer` 1.28 bug). `set_file` and `clear`
/// drop the old `GstPlay`, so a finished stream is paused and held instead.
pub(crate) fn retire(stream: impl IsA<gtk::MediaStream>) {
    retire_for(stream, HOLD);
}

fn retire_for(stream: impl IsA<gtk::MediaStream>, hold: Duration) {
    stream.pause();
    glib::timeout_add_local_once(hold, move || drop(stream));
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gtk::prelude::*;

    // A retired stream stays unmuted. The sound server keeps the mute of a live stream.
    #[test]
    fn retired_stream_stops_after_hold() {
        skip_without_gtk!();
        let stream = gtk::MediaFile::for_file(&gtk::gio::File::for_path("/nonexistent.webm"));
        stream.play();
        let weak = stream.downgrade();
        super::retire_for(stream, Duration::from_millis(50));
        let held = weak.upgrade().expect("the stream is held");
        assert!(!held.is_muted() && !held.is_playing());
        assert!(held.file().is_some(), "retired stream kept");
        drop(held);
        assert!(crate::test_support::pump_until(|| weak.upgrade().is_none()));
    }

    #[test]
    fn new_stream_resends_audio_state() {
        skip_without_gtk!();
        let stream = gtk::MediaFile::for_file(&gtk::gio::File::for_path("/nonexistent.webm"));
        let changes = std::rc::Rc::new(std::cell::Cell::new(0));
        for property in ["muted", "volume"] {
            let count = changes.clone();
            stream.connect_notify_local(Some(property), move |_, _| count.set(count.get() + 1));
        }
        super::notify_audio_state(&stream);
        assert_eq!(changes.get(), 4, "two mute, two level");
        assert!(!stream.is_muted());
        assert!((stream.volume() - 1.0).abs() < 1e-9);
        let opened = super::open(&gtk::gio::File::for_path("/nonexistent.webm"));
        assert!(!opened.is_muted() && (opened.volume() - 1.0).abs() < 1e-9);
        // Retired, not dropped: each holds a queued pause (see `retire`).
        super::retire_for(stream, std::time::Duration::from_millis(50));
        super::retire_for(opened, std::time::Duration::from_millis(50));
        crate::test_support::pump_for(std::time::Duration::from_millis(100));
    }

    #[test]
    fn nudge_changes_volume_within_range() {
        for volume in [0.0, 0.3, 0.5, 1.0] {
            let nudged = super::nudged(volume);
            assert!((0.0..=1.0).contains(&nudged) && (nudged - volume).abs() > 0.0);
        }
    }
}
