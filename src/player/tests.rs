use std::cell::Cell;
use std::rc::Rc;

use adw::subclass::prelude::*;
use gtk::prelude::*;
use gtk::{gdk, gio};

use super::{state, Player};

fn file() -> gio::File {
    gio::File::for_path("/nonexistent.webm")
}

#[test]
fn file_loads_paused_with_bar() {
    skip_without_gtk!();
    let player = Player::default();
    assert!(player.stream().is_none() && player.file().is_none());
    player.set_file(Some(&file()));
    let stream = player.stream().expect("a stream");
    assert!(!stream.is_playing());
    assert_eq!(player.file().and_then(|f| f.path()), file().path());
    assert!(player.controls_shown());
    assert!(player.cursor().is_none(), "pointer shown on pause");
    let controls = player.imp().controls();
    assert_eq!(controls.play.tooltip_text().as_deref(), Some("Play"));
    assert_eq!(controls.time.label(), "0:00");
}

// Retire, don't clear: `clear` frees a `GstPlay` that still has queued work
// (`crate::support::media`).
#[test]
fn each_file_has_own_stream() {
    skip_without_gtk!();
    let player = Player::default();
    player.set_file(Some(&file()));
    let old = player.stream().expect("a stream");
    let other = gio::File::for_path("/nonexistent.mp4");
    player.set_file(Some(&other));
    let new = player.stream().expect("a stream");
    assert_ne!(old, new);
    assert!(old.file().is_some(), "not cleared");
    assert!(!old.is_playing());
    assert_eq!(player.file().and_then(|f| f.path()), other.path());
    player.set_file(None);
    assert!(player.stream().is_none() && player.file().is_none());
    assert!(
        new.file().is_some() && !new.is_playing(),
        "retired, not cleared"
    );
    player.toggle();
    player.pause();
}

#[test]
fn bounded_player_takes_picture_box() {
    skip_without_gtk!();
    let player = Player::default();
    player.set_bounds(Some((420, 340)));
    assert_eq!(player.request_mode(), gtk::SizeRequestMode::HeightForWidth);
    let bar = &player.imp().controls().bar;
    let (bar_w, ..) = bar.measure(gtk::Orientation::Horizontal, -1);
    let (bar_h, ..) = bar.measure(gtk::Orientation::Vertical, -1);
    let (min, natural, ..) = player.measure(gtk::Orientation::Horizontal, -1);
    assert_eq!(min, bar_w, "never narrower than the bar");
    assert_eq!(natural, 420.max(bar_w), "the stream does not widen the row");
    let (box_w, box_h) = state::fill_box(0, 0, 420, 340);
    let (tall, ..) = player.measure(gtk::Orientation::Vertical, 420);
    assert_eq!(tall, box_h.max(bar_h), "16:9 before the first frame");
    let narrow = 360;
    let (short, ..) = player.measure(gtk::Orientation::Vertical, narrow);
    assert_eq!(short, state::height_at(box_w, box_h, narrow).max(bar_h));
    assert!(short <= tall);
}

#[test]
fn position_steps_as_keys_do() {
    skip_without_gtk!();
    let player = Player::default();
    let seek = player.imp().controls().seek.adjustment();
    #[expect(clippy::cast_precision_loss, reason = "the step is small")]
    let step = state::STEP as f64;
    assert!((seek.step_increment() - step).abs() < f64::EPSILON);
    assert!(seek.page_increment() > seek.step_increment());
}

#[test]
fn viewer_button_shows_with_action() {
    skip_without_gtk!();
    let player = Player::default();
    let enlarge = player.imp().controls().enlarge.clone();
    assert!(!enlarge.is_visible());
    player.set_enlarge_action(Some("row.enlarge-media"));
    assert!(enlarge.is_visible());
    assert_eq!(enlarge.action_name().as_deref(), Some("row.enlarge-media"));
    assert_eq!(enlarge.accessible_role(), gtk::AccessibleRole::Button);
    player.set_enlarge_action(None);
    assert!(!enlarge.is_visible());
}

#[test]
fn video_starts_with_no_sound() {
    skip_without_gtk!();
    let player = Player::default();
    player.set_file(Some(&file()));
    let first = player.stream().expect("a stream");
    assert!(first.is_muted());
    player.set_muted(false);
    assert!(!first.is_muted());
    player.set_file(Some(&gio::File::for_path("/nonexistent.mp4")));
    assert!(player.stream().expect("a stream").is_muted(), "muted again");
    let other = Player::default();
    other.set_file(Some(&file()));
    assert!(other.stream().expect("a stream").is_muted());
}

#[test]
fn sound_follows_bar() {
    skip_without_gtk!();
    let player = Player::default();
    player.set_file(Some(&file()));
    let stream = player.stream().expect("a stream");
    let controls = player.imp().controls();
    player.set_muted(true);
    assert!(stream.is_muted());
    assert_eq!(
        controls.sound.icon_name().as_deref(),
        Some("audio-volume-muted-symbolic")
    );
    assert!(controls.sound_off.is_active());
    assert_eq!(
        controls.sound_off.tooltip_text().as_deref(),
        Some("Sound On")
    );
    player.set_volume(0.4);
    assert!(!stream.is_muted(), "level unmutes");
    assert!((stream.volume() - 0.4).abs() < 1e-9);
    assert_eq!(
        controls.sound.icon_name().as_deref(),
        Some("audio-volume-medium-symbolic")
    );
    assert!((controls.level.value() - 0.4).abs() < 1e-9);
}

#[test]
fn volume_save_debounced() {
    skip_without_gtk!();
    let player = Player::default();
    player.set_file(Some(&file()));
    for level in [0.2, 0.3, 0.35] {
        player.set_volume(level);
    }
    assert_eq!(super::UNSAVED_VOLUME.get(), Some(0.35), "write deferred");
    let next = Player::default();
    next.set_file(Some(&file()));
    assert!((next.stream().expect("a stream").volume() - 0.35).abs() < 1e-9);
    assert!(crate::test_support::pump_until(|| super::UNSAVED_VOLUME
        .get()
        .is_none()));
}

#[test]
fn keys_act_on_stream() {
    skip_without_gtk!();
    let player = Player::default();
    let imp = player.imp();
    assert_eq!(
        imp.key(gdk::Key::space),
        glib::Propagation::Proceed,
        "no stream"
    );
    player.set_file(Some(&file()));
    assert_eq!(imp.key(gdk::Key::space), glib::Propagation::Stop);
    assert_eq!(imp.key(gdk::Key::Right), glib::Propagation::Stop);
    assert_eq!(imp.key(gdk::Key::Return), glib::Propagation::Proceed);
    assert_eq!(
        imp.key(gdk::Key::Up),
        glib::Propagation::Proceed,
        "the log moves"
    );
    assert_eq!(
        imp.key(gdk::Key::f),
        glib::Propagation::Proceed,
        "no viewer"
    );
    let muted = player.stream().is_some_and(|s| s.is_muted());
    assert_eq!(imp.key(gdk::Key::m), glib::Propagation::Stop);
    assert_eq!(player.stream().is_some_and(|s| s.is_muted()), !muted);
}

#[test]
fn missing_image_reports_once() {
    skip_without_gtk!();
    let player = Player::default();
    let said = Rc::new(Cell::new(0));
    player.connect_no_frame(glib::clone!(
        #[strong]
        said,
        move |_| said.set(said.get() + 1)
    ));
    let stream = gtk::MediaFile::new();
    stream.stream_prepared(false, true, true, 10_000_000);
    let imp = player.imp();
    imp.check_video_frame(stream.upcast_ref(), state::NO_FRAME_AFTER - 1);
    assert_eq!(said.get(), 0, "the first frame can be late");
    imp.check_video_frame(stream.upcast_ref(), state::NO_FRAME_AFTER);
    imp.check_video_frame(stream.upcast_ref(), state::NO_FRAME_AFTER + 1);
    assert_eq!(said.get(), 1);
    player.set_file(Some(&file()));
    imp.check_video_frame(stream.upcast_ref(), state::NO_FRAME_AFTER);
    assert_eq!(said.get(), 2, "reports again");
}

#[test]
fn player_has_name() {
    skip_without_gtk!();
    let player = Player::default();
    assert_eq!(player.accessible_role(), gtk::AccessibleRole::Group);
    assert!(player.is_focusable());
    assert!(player.has_css_class("video-player"));
}

#[test]
fn silent_file_disables_sound_button() {
    skip_without_gtk!();
    let player = Player::default();
    let controls = player.imp().controls();
    controls.show_silent(true);
    assert!(!controls.sound.is_sensitive());
    assert_eq!(
        controls.sound.tooltip_text().as_deref(),
        Some("This video has no sound")
    );
    controls.show_silent(true);
    assert!(!controls.sound.is_sensitive());
    controls.show_silent(false);
    assert!(controls.sound.is_sensitive());
    assert_eq!(controls.sound.tooltip_text().as_deref(), Some("Sound"));
}
