//! Widget-free rules of the video player.
//! Times are microseconds, as `gtk::MediaStream` reports them.

use std::time::Duration;

use gtk::gdk;

use crate::support::time::elapsed_label;

/// Seek step of one arrow-key press. Voice messages use the same step.
pub(crate) const STEP: i64 = 5_000_000;
/// A playing video hides its controls this long after the last pointer motion.
pub(crate) const IDLE: Duration = Duration::from_secs(2);
/// A stream that played this long with a video track but no frame has no video decoder.
/// The sound keeps playing.
pub(crate) const NO_FRAME_AFTER: i64 = 2_000_000;
// Clips without sound and shorter than this loop, like a GIF.
const LOOP_SHORTER_THAN: i64 = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyAction {
    Toggle,
    Back,
    Forward,
    Sound,
    Enlarge,
}

pub(crate) fn key_action(key: gdk::Key) -> Option<KeyAction> {
    match key {
        gdk::Key::space | gdk::Key::k | gdk::Key::K => Some(KeyAction::Toggle),
        gdk::Key::Left => Some(KeyAction::Back),
        gdk::Key::Right => Some(KeyAction::Forward),
        gdk::Key::m | gdk::Key::M => Some(KeyAction::Sound),
        gdk::Key::f | gdk::Key::F => Some(KeyAction::Enlarge),
        _ => None,
    }
}

/// A paused video always shows controls. A playing one shows them while the pointer moved
/// less than [`IDLE`] ago (`idle` is `None` outside the player) or while `held` (focus in
/// the bar, an open popover or a position drag).
pub(crate) fn controls_shown(playing: bool, idle: Option<Duration>, held: bool) -> bool {
    !playing || held || idle.is_some_and(|idle| idle < IDLE)
}

/// Wait before a playing video's bar hides, when a check must start. That needs a visible bar,
/// a playing video, pointer motion and no pending check.
pub(crate) fn idle_check_wait(
    shown: bool,
    playing: bool,
    wait: Option<Duration>,
    pending: bool,
) -> Option<Duration> {
    wait.filter(|_| shown && playing && !pending)
}

/// Moves `position` by `delta`, clamped to the stream. An unknown `duration` (0) bounds
/// only the start.
pub(crate) fn seek(position: i64, duration: i64, delta: i64) -> i64 {
    let at = position.saturating_add(delta).max(0);
    if duration > 0 {
        at.min(duration)
    } else {
        at
    }
}

/// Formats as "0:12 / 1:03", or "0:12" with no known length.
pub(crate) fn time_label(position: i64, duration: i64) -> String {
    let label = |micros: i64| elapsed_label(Duration::from_micros(micros.max(0).unsigned_abs()));
    if duration > 0 {
        format!("{} / {}", label(position), label(duration))
    } else {
        label(position)
    }
}

/// Audio files get their sound back at prepare and video doesn't, but the user's own choice wins.
pub(crate) fn sound_on_at_prepare(has_video: bool, touched: bool) -> bool {
    !has_video && !touched
}

/// Sound On uses the current level, or full volume at 0, which would play nothing.
pub(crate) fn level_for_sound_on(volume: f64) -> f64 {
    if volume < 0.01 {
        1.0
    } else {
        volume
    }
}

/// Only a prepared stream knows its tracks. A loading file doesn't look silent.
pub(crate) fn is_silent(prepared: bool, has_audio: bool) -> bool {
    prepared && !has_audio
}

pub(crate) fn loops(duration: i64, has_audio: bool) -> bool {
    !has_audio && duration > 0 && duration < LOOP_SHORTER_THAN
}

pub(crate) fn volume(value: f64) -> f64 {
    if value.is_nan() {
        1.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

pub(crate) fn sound_icon(volume: f64, muted: bool) -> &'static str {
    if muted || volume <= 0.0 {
        "audio-volume-muted-symbolic"
    } else if volume < 1.0 / 3.0 {
        "audio-volume-low-symbolic"
    } else if volume < 2.0 / 3.0 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

pub(crate) fn gave_no_frame(has_video: bool, frame_width: i32, position: i64) -> bool {
    has_video && frame_width == 0 && position >= NO_FRAME_AFTER
}

/// Size of a `width` x `height` video filling a `max_w` x `max_h` box at its aspect
/// ratio. Uses 16:9 before the first frame.
pub(crate) fn fill_box(width: i32, height: i32, max_w: i32, max_h: i32) -> (i32, i32) {
    let (width, height) = if width > 0 && height > 0 {
        (i64::from(width), i64::from(height))
    } else {
        (16, 9)
    };
    let (box_w, box_h) = (i64::from(max_w), i64::from(max_h));
    if width * box_h >= height * box_w {
        let tall = (box_w * height / width).max(1);
        (max_w, i32::try_from(tall).unwrap_or(max_h))
    } else {
        let wide = (box_h * width / height).max(1);
        (i32::try_from(wide).unwrap_or(max_w), max_h)
    }
}

/// Height of a `box_w` x `box_h` video drawn `width` wide, so a narrow pane keeps the aspect ratio.
pub(crate) fn height_at(box_w: i32, box_h: i32, width: i32) -> i32 {
    if width < 0 || width >= box_w || box_w <= 0 {
        return box_h;
    }
    let tall = i64::from(box_h) * i64::from(width) / i64::from(box_w);
    i32::try_from(tall.max(1)).unwrap_or(box_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_check_runs_once() {
        let wait = Some(Duration::from_millis(500));
        assert_eq!(idle_check_wait(true, true, wait, false), wait);
        assert_eq!(
            idle_check_wait(true, true, wait, true),
            None,
            "one at a time"
        );
        assert_eq!(
            idle_check_wait(false, true, wait, false),
            None,
            "a hidden bar"
        );
        assert_eq!(
            idle_check_wait(true, false, wait, false),
            None,
            "a paused video"
        );
        assert_eq!(
            idle_check_wait(true, true, None, false),
            None,
            "no pointer yet"
        );
    }

    #[test]
    fn player_key_actions() {
        assert_eq!(key_action(gdk::Key::space), Some(KeyAction::Toggle));
        assert_eq!(key_action(gdk::Key::k), Some(KeyAction::Toggle));
        assert_eq!(key_action(gdk::Key::Left), Some(KeyAction::Back));
        assert_eq!(key_action(gdk::Key::Right), Some(KeyAction::Forward));
        assert_eq!(key_action(gdk::Key::Up), None, "log moves on Up");
        assert_eq!(key_action(gdk::Key::Down), None, "log moves on Down");
        assert_eq!(key_action(gdk::Key::m), Some(KeyAction::Sound));
        assert_eq!(key_action(gdk::Key::M), Some(KeyAction::Sound));
        assert_eq!(key_action(gdk::Key::f), Some(KeyAction::Enlarge));
        assert_eq!(key_action(gdk::Key::Return), None, "a button takes Enter");
        assert_eq!(key_action(gdk::Key::Tab), None, "Tab moves the focus");
    }

    #[test]
    fn paused_video_shows_its_controls() {
        assert!(controls_shown(false, None, false));
        assert!(controls_shown(false, Some(Duration::from_secs(60)), false));
    }

    #[test]
    fn controls_hide_when_pointer_idles() {
        assert!(controls_shown(true, Some(Duration::ZERO), false));
        assert!(controls_shown(
            true,
            IDLE.checked_sub(Duration::from_millis(1)),
            false
        ));
        assert!(
            !controls_shown(true, Some(IDLE), false),
            "the pointer rests"
        );
        assert!(!controls_shown(true, None, false), "the pointer left");
    }

    #[test]
    fn focus_or_drag_holds_controls() {
        assert!(controls_shown(true, None, true));
        assert!(controls_shown(true, Some(IDLE * 10), true));
    }

    #[test]
    fn seek_clamps_to_stream_bounds() {
        assert_eq!(seek(10_000_000, 60_000_000, STEP), 15_000_000);
        assert_eq!(seek(10_000_000, 60_000_000, -STEP), 5_000_000);
        assert_eq!(
            seek(2_000_000, 60_000_000, -STEP),
            0,
            "not before the start"
        );
        assert_eq!(
            seek(58_000_000, 60_000_000, STEP),
            60_000_000,
            "not past the end"
        );
        assert_eq!(seek(1_000_000, 0, STEP), 6_000_000, "an unknown length");
        assert_eq!(seek(1_000_000, 0, -STEP), 0);
        assert_eq!(seek(i64::MAX, 0, STEP), i64::MAX, "no overflow");
    }

    #[test]
    fn time_says_position_and_length() {
        assert_eq!(time_label(12_000_000, 63_000_000), "0:12 / 1:03");
        assert_eq!(time_label(0, 0), "0:00", "no known length");
        assert_eq!(
            time_label(-5, 63_000_000),
            "0:00 / 1:03",
            "never below zero"
        );
        assert_eq!(time_label(3_725_000_000, 3_725_000_000), "62:05 / 62:05");
    }

    #[test]
    fn silence_needs_known_tracks() {
        assert!(is_silent(true, false));
        assert!(!is_silent(true, true));
        assert!(!is_silent(false, false), "loading file not silent");
    }

    #[test]
    fn prepare_skips_video_and_choice() {
        assert!(sound_on_at_prepare(false, false), "a sound plays aloud");
        assert!(!sound_on_at_prepare(true, false), "video starts silent");
        assert!(!sound_on_at_prepare(false, true), "the user's choice stays");
    }

    #[test]
    fn sound_on_zero_goes_full() {
        assert!((level_for_sound_on(0.0) - 1.0).abs() < f64::EPSILON);
        assert!((level_for_sound_on(0.4) - 0.4).abs() < f64::EPSILON);
    }

    #[test]
    fn silent_short_clip_loops() {
        assert!(loops(3_000_000, false));
        assert!(!loops(3_000_000, true), "sound plays once");
        assert!(!loops(LOOP_SHORTER_THAN, false), "long clip plays once");
        assert!(!loops(0, false), "unknown length plays once");
    }

    #[test]
    fn volume_is_in_range() {
        assert!((volume(0.4) - 0.4).abs() < f64::EPSILON);
        assert!((volume(1.7) - 1.0).abs() < f64::EPSILON);
        assert!(volume(-0.2).abs() < f64::EPSILON);
        assert!(
            (volume(f64::NAN) - 1.0).abs() < f64::EPSILON,
            "bad value is full"
        );
    }

    #[test]
    fn sound_icon_follows_volume() {
        assert_eq!(sound_icon(0.8, true), "audio-volume-muted-symbolic");
        assert_eq!(sound_icon(0.0, false), "audio-volume-muted-symbolic");
        assert_eq!(sound_icon(0.2, false), "audio-volume-low-symbolic");
        assert_eq!(sound_icon(0.5, false), "audio-volume-medium-symbolic");
        assert_eq!(sound_icon(1.0, false), "audio-volume-high-symbolic");
    }

    #[test]
    fn video_no_frame_no_image() {
        assert!(gave_no_frame(true, 0, NO_FRAME_AFTER));
        assert!(
            !gave_no_frame(true, 0, NO_FRAME_AFTER - 1),
            "first frame can lag"
        );
        assert!(!gave_no_frame(true, 320, 9_000_000), "a frame came");
        assert!(!gave_no_frame(false, 0, 9_000_000), "audio has no picture");
    }

    #[test]
    fn fill_box_matches_image_aspect() {
        assert_eq!(fill_box(1920, 1080, 420, 340), (420, 236), "wide");
        assert_eq!(fill_box(1080, 1920, 420, 340), (191, 340), "tall");
        assert_eq!(
            fill_box(320, 180, 420, 340),
            (420, 236),
            "a small video grows"
        );
        assert_eq!(fill_box(0, 0, 420, 340), (420, 236), "16:9 before a frame");
        assert_eq!(fill_box(1, 100_000, 420, 340), (1, 340), "never zero wide");
        assert_eq!(fill_box(i32::MAX, 1, 420, 340), (420, 1), "never zero tall");
    }

    #[test]
    fn narrow_pane_shrinks_image_height() {
        assert_eq!(height_at(420, 236, 420), 236);
        assert_eq!(height_at(420, 236, 600), 236, "never past the box");
        assert_eq!(height_at(420, 236, 210), 118);
        assert_eq!(height_at(420, 236, -1), 236, "an unknown width");
        assert_eq!(height_at(420, 236, 0), 1, "never zero tall");
        assert_eq!(height_at(0, 236, 100), 236, "an empty box");
    }
}
