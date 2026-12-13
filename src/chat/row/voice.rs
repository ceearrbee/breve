//! Voice message player with a waveform that shows before the download. Only a message with a
//! waveform builds it, and other audio uses the plain `video::play_audio`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use adw::subclass::prelude::*;
use gtk::prelude::*;
use gtk::{gdk, gio};

use super::ChatRow;
use crate::chat::voice::waveform::{elapsed_label, resample};
use crate::models::VoiceShape;
use crate::support::audio_stream::speed::Speed;
use crate::support::audio_stream::AudioStream;

const WAVE_WIDTH: i32 = 180;
const WAVE_HEIGHT: i32 = 28;
const BAR_PX: f64 = 3.0;
const GAP_PX: f64 = 2.0;
// Minimum bar height, to keep silence visible.
const LOWEST_PX: f64 = 2.0;
const UNPLAYED_ALPHA: f64 = 0.35;
const UNPLAYED_ALPHA_HC: f64 = 0.65;
const STEP: Duration = Duration::from_secs(5);

pub(crate) struct Player {
    pub(crate) root: gtk::Box,
    pub(crate) button: gtk::Button,
    pub(crate) wave: gtk::DrawingArea,
    pub(crate) time: gtk::Label,
    pub(crate) speed_button: gtk::Button,
    state: Rc<RefCell<State>>,
}

#[derive(Default)]
struct State {
    shape: Option<VoiceShape>,
    // Retire a replaced stream (`crate::support::media`).
    stream: Option<AudioStream>,
    // Each new stream of the row starts at this speed.
    speed: Speed,
    // Set while the file downloads after the first press. The button keeps focus and shows a
    // spinner, and a second press does nothing.
    loading: bool,
}

impl Player {
    fn set_loading(&self, loading: bool) {
        self.state.borrow_mut().loading = loading;
        if loading {
            self.button.set_child(Some(&adw::Spinner::new()));
            let words = gettextrs::gettext("Loading voice message…");
            self.button.set_tooltip_text(Some(&words));
            self.button
                .update_property(&[gtk::accessible::Property::Label(&words)]);
        }
        self.button
            .update_state(&[gtk::accessible::State::Busy(loading)]);
        if !loading {
            self.refresh();
        }
    }

    fn is_loading(&self) -> bool {
        self.state.borrow().loading
    }

    fn new(row: &ChatRow) -> Self {
        let state = Rc::new(RefCell::new(State::default()));
        let button = gtk::Button::from_icon_name("media-playback-start-symbolic");
        button.add_css_class("flat");
        button.add_css_class("circular");
        button.set_valign(gtk::Align::Center);
        button.connect_clicked(weak!(row, move |_| row.toggle_voice()));
        let wave: gtk::DrawingArea = glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Slider)
            .property("focusable", true)
            .property("content-width", WAVE_WIDTH)
            .property("content-height", WAVE_HEIGHT)
            .property("valign", gtk::Align::Center)
            .build();
        wave.add_css_class("voice-wave");
        wave.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Position",
        ))]);
        wave.set_draw_func(glib::clone!(
            #[strong]
            state,
            move |area, cr, width, height| draw(area, cr, width, height, &state.borrow())
        ));
        connect_seek(row, &wave);
        let time = gtk::Label::new(None);
        time.add_css_class("dim-label");
        time.add_css_class("numeric");
        time.add_css_class("caption");
        let speed_button = gtk::Button::builder()
            .child(
                &gtk::Label::builder()
                    .label(Speed::default().label())
                    .width_chars(4)
                    .build(),
            )
            .valign(gtk::Align::Center)
            .build();
        for class in ["flat", "caption", "numeric"] {
            speed_button.add_css_class(class);
        }
        crate::support::widgets::name_control(&speed_button, &gettextrs::gettext("Playback Speed"));
        speed_button.connect_clicked(weak!(row, move |_| row.cycle_voice_speed()));
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        root.add_css_class("voice-player");
        root.append(&button);
        root.append(&wave);
        root.append(&time);
        root.append(&speed_button);
        let player = Self {
            root,
            button,
            wave,
            time,
            speed_button,
            state,
        };
        player.show_speed();
        player
    }

    pub(crate) fn stream(&self) -> Option<AudioStream> {
        self.state.borrow().stream.clone()
    }

    // A screen reader gets the speed as the button description.
    fn show_speed(&self) {
        let speed = self.state.borrow().speed;
        if let Some(label) = self.speed_button.child().and_downcast::<gtk::Label>() {
            label.set_label(speed.label());
        }
        self.speed_button
            .update_property(&[gtk::accessible::Property::Description(speed.label())]);
    }

    fn refresh(&self) {
        let state = self.state.borrow();
        let length = state.shape.as_ref().and_then(|shape| shape.length);
        let stream = state.stream.as_ref();
        let playing = stream.is_some_and(MediaStreamExt::is_playing);
        let (icon, words) = if playing {
            ("media-playback-pause-symbolic", gettextrs::gettext("Pause"))
        } else {
            ("media-playback-start-symbolic", gettextrs::gettext("Play"))
        };
        self.button.set_icon_name(icon);
        self.button.set_tooltip_text(Some(&words));
        self.button
            .update_property(&[gtk::accessible::Property::Label(&words)]);
        let position = stream
            .filter(|stream| !stream.is_ended())
            .map(|stream| micros(stream.timestamp()))
            .filter(|position| playing || !position.is_zero());
        let text = time_text(position, length);
        if self.time.label() != text {
            self.time.set_label(&text);
            let total = stream
                .map(|stream| micros(stream.duration()))
                .filter(|total| !total.is_zero())
                .or(length)
                .unwrap_or_default();
            self.wave.update_property(&[
                gtk::accessible::Property::ValueMin(0.0),
                gtk::accessible::Property::ValueMax(total.as_secs_f64()),
                gtk::accessible::Property::ValueNow(position.unwrap_or_default().as_secs_f64()),
                gtk::accessible::Property::ValueText(&text),
            ]);
        }
        self.wave.queue_draw();
    }
}

impl ChatRow {
    pub(crate) fn show_voice(&self, shape: VoiceShape) {
        let imp = self.imp();
        let slot = self.extras().media_video_slot.get();
        let player = imp.media_voice.get_or_init(|| {
            let player = Player::new(self);
            slot.append(&player.root);
            player
        });
        player.state.borrow_mut().shape = Some(shape);
        super::video::show_only(&slot, player.root.upcast_ref());
        slot.set_visible(true);
        player.set_loading(false);
    }

    pub(crate) fn play_voice(&self, file: &gio::File) {
        let Some(player) = self.imp().media_voice.get() else {
            return;
        };
        let old = player.state.borrow_mut().stream.take();
        if let Some(old) = old {
            crate::support::media::retire(old);
        }
        let stream = AudioStream::for_file(file);
        stream.set_rate(player.state.borrow().speed.rate());
        let refresh = weak!(self as row, move |stream: &AudioStream| row
            .refresh_voice(stream));
        stream.connect_timestamp_notify(refresh.clone());
        stream.connect_playing_notify(refresh.clone());
        stream.connect_ended_notify(refresh);
        player.state.borrow_mut().stream = Some(stream.clone());
        stream.play();
        player.set_loading(false);
    }

    /// A row that never held a voice message builds no player.
    pub(crate) fn stop_voice(&self) {
        let Some(player) = self.imp().media_voice.get() else {
            return;
        };
        let stream = player.state.borrow_mut().stream.take();
        if let Some(stream) = stream {
            crate::support::media::retire(stream);
        }
        {
            let mut state = player.state.borrow_mut();
            state.shape = None;
            state.loading = false;
            state.speed = Speed::default();
        }
        player.show_speed();
        player.root.set_visible(false);
    }

    pub(super) fn voice_load_failed(&self) {
        if let Some(player) = self.imp().media_voice.get() {
            player.set_loading(false);
        }
    }

    fn toggle_voice(&self) {
        let Some(player) = self.imp().media_voice.get() else {
            return;
        };
        let Some(stream) = player.stream() else {
            if !player.is_loading() {
                self.play_media();
                // The flag is on only where a download started.
                if self.imp().loading_playback.get() {
                    player.set_loading(true);
                }
            }
            return;
        };
        if stream.is_playing() {
            stream.pause();
        } else {
            if stream.is_ended() {
                stream.seek(0);
            }
            stream.play();
        }
    }

    // Applies to the playing stream and every later one.
    fn cycle_voice_speed(&self) {
        let Some(player) = self.imp().media_voice.get() else {
            return;
        };
        let speed = player.state.borrow().speed.next();
        player.state.borrow_mut().speed = speed;
        player.show_speed();
        crate::support::announce::announce(
            &player.speed_button,
            speed.label(),
            gtk::AccessibleAnnouncementPriority::Low,
        );
        if let Some(stream) = player.stream() {
            stream.set_rate(speed.rate());
        }
    }

    fn seek_voice(&self, target: impl FnOnce(i64, i64) -> i64) {
        let Some(stream) = self.imp().media_voice.get().and_then(Player::stream) else {
            self.toggle_voice();
            return;
        };
        if stream.is_seekable() {
            stream.seek(target(stream.timestamp(), stream.duration()));
        }
    }

    // Ignores a stream that this row no longer plays.
    fn refresh_voice(&self, stream: &AudioStream) {
        let Some(player) = self.imp().media_voice.get() else {
            return;
        };
        if player.stream().as_ref() == Some(stream) {
            player.refresh();
        }
    }
}

// The idle player alone, for a figure in the manual.
#[cfg(test)]
pub(crate) fn sample(shape: VoiceShape) -> gtk::Widget {
    let row = ChatRow::default();
    row.show_voice(shape);
    let root = row
        .imp()
        .media_voice
        .get()
        .expect("a voice message builds its player")
        .root
        .clone();
    row.extras().media_video_slot.remove(&root);
    // The row holds the player. A disposed row hides its player (`stop_voice` in its dispose),
    // so the row lives as long as the root.
    root.connect_destroy(move |_| {
        let _ = &row;
    });
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.upcast()
}

fn connect_seek(row: &ChatRow, wave: &gtk::DrawingArea) {
    let click = gtk::GestureClick::new();
    click.connect_pressed(weak!(row, move |gesture, _, x, _| {
        let width = gesture.widget().map_or(0, |widget| widget.width());
        let fraction = fraction_at(x, f64::from(width));
        row.seek_voice(|_, duration| seek_to(fraction, duration));
    }));
    wave.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        row,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            let step = i64::try_from(STEP.as_micros()).unwrap_or(i64::MAX);
            match key {
                gdk::Key::Left => row.seek_voice(|at, duration| nudge(at, duration, -step)),
                gdk::Key::Right => row.seek_voice(|at, duration| nudge(at, duration, step)),
                gdk::Key::Home => row.seek_voice(|_, _| 0),
                gdk::Key::End => row.seek_voice(|_, duration| duration),
                gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter => row.toggle_voice(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    ));
    wave.add_controller(keys);
}

fn draw(area: &gtk::DrawingArea, cr: &gtk::cairo::Context, width: i32, height: i32, state: &State) {
    let Some(shape) = &state.shape else {
        return;
    };
    let (width, height) = (f64::from(width), f64::from(height));
    let bars = resample(&shape.heights, fitting_bars(width));
    let progress = state.stream.as_ref().map_or(0.0, |stream| {
        if stream.is_ended() {
            0.0
        } else {
            progress(stream.timestamp(), stream.duration(), shape.length)
        }
    });
    let color = area.color();
    let unplayed = if high_contrast() {
        UNPLAYED_ALPHA_HC
    } else {
        UNPLAYED_ALPHA
    };
    let pitch = pitch(bars.len(), width);
    for (index, bar) in bars.iter().enumerate() {
        let alpha = if played(index, bars.len(), progress) {
            1.0
        } else {
            unplayed
        };
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()) * alpha,
        );
        let tall = (f64::from(*bar) * height).max(LOWEST_PX);
        #[expect(clippy::cast_precision_loss, reason = "a few hundred bars")]
        let x = index as f64 * pitch;
        cr.rectangle(x, (height - tall) / 2.0, BAR_PX.min(pitch), tall);
        let _ = cr.fill();
    }
}

fn high_contrast() -> bool {
    adw::is_initialized() && adw::StyleManager::default().is_high_contrast()
}

fn fitting_bars(width: f64) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a width of a few hundred pixels"
    )]
    let fit = ((width + GAP_PX) / (BAR_PX + GAP_PX)).floor().max(1.0) as usize;
    fit
}

// Spreads the bars when the waveform is short.
fn pitch(count: usize, width: f64) -> f64 {
    if count == 0 {
        return 0.0;
    }
    #[expect(clippy::cast_precision_loss, reason = "a few hundred bars")]
    let pitch = width / count as f64;
    pitch
}

// Played fraction in 0..1. A stream that doesn't know its length yet uses the message length.
fn progress(position: i64, duration: i64, length: Option<Duration>) -> f64 {
    let total = if duration > 0 {
        micros(duration)
    } else {
        length.unwrap_or_default()
    };
    if total.is_zero() {
        return 0.0;
    }
    (micros(position).as_secs_f64() / total.as_secs_f64()).clamp(0.0, 1.0)
}

// A bar counts as played once its middle is behind the progress.
fn played(index: usize, count: usize, progress: f64) -> bool {
    #[expect(clippy::cast_precision_loss, reason = "a few hundred bars")]
    let middle = (index as f64 + 0.5) / count as f64;
    count > 0 && progress >= middle
}

fn fraction_at(x: f64, width: f64) -> f64 {
    if width <= 0.0 {
        return 0.0;
    }
    (x / width).clamp(0.0, 1.0)
}

fn seek_to(fraction: f64, duration: i64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a time in microseconds"
    )]
    let target = (fraction.clamp(0.0, 1.0) * duration.max(0) as f64) as i64;
    target
}

fn nudge(position: i64, duration: i64, step: i64) -> i64 {
    position.saturating_add(step).clamp(0, duration.max(0))
}

fn time_text(position: Option<Duration>, length: Option<Duration>) -> String {
    position.or(length).map(elapsed_label).unwrap_or_default()
}

fn micros(value: i64) -> Duration {
    Duration::from_micros(u64::try_from(value).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gtk::prelude::*;

    use super::{fitting_bars, fraction_at, nudge, pitch, played, progress, seek_to, time_text};
    use adw::subclass::prelude::ObjectSubclassIsExt;

    const SECOND: i64 = 1_000_000;

    #[test]
    fn bar_count_and_pitch_follow_width() {
        assert_eq!(fitting_bars(180.0), 36);
        assert_eq!(fitting_bars(3.0), 1);
        assert_eq!(fitting_bars(0.0), 1, "a bar at least");
        assert!((pitch(36, 180.0) - 5.0).abs() < f64::EPSILON);
        assert!(
            (pitch(3, 180.0) - 60.0).abs() < f64::EPSILON,
            "short waveform spreads"
        );
        assert!(pitch(0, 180.0).abs() < f64::EPSILON);
    }

    #[test]
    fn progress_reads_stream_then_message() {
        assert!((progress(SECOND, 4 * SECOND, None) - 0.25).abs() < f64::EPSILON);
        let declared = Some(Duration::from_secs(2));
        assert!((progress(SECOND, 0, declared) - 0.5).abs() < f64::EPSILON);
        assert!(
            progress(SECOND, 0, None).abs() < f64::EPSILON,
            "no length, no progress"
        );
        assert!((progress(9 * SECOND, 4 * SECOND, None) - 1.0).abs() < f64::EPSILON);
        assert!(progress(-SECOND, 4 * SECOND, None).abs() < f64::EPSILON);
    }

    #[test]
    fn bar_plays_when_middle_does() {
        assert!(!played(0, 4, 0.0));
        assert!(!played(0, 4, 0.1));
        assert!(played(0, 4, 0.125));
        assert!(played(3, 4, 1.0));
        assert!(!played(3, 4, 0.8));
        assert!(!played(0, 0, 1.0), "no bars, nothing plays");
    }

    #[test]
    fn voice_click_seeks_to_fraction() {
        assert!((fraction_at(45.0, 180.0) - 0.25).abs() < f64::EPSILON);
        assert!((fraction_at(-4.0, 180.0)).abs() < f64::EPSILON);
        assert!((fraction_at(200.0, 180.0) - 1.0).abs() < f64::EPSILON);
        assert!(fraction_at(10.0, 0.0).abs() < f64::EPSILON);
        assert_eq!(seek_to(0.25, 8 * SECOND), 2 * SECOND);
        assert_eq!(seek_to(2.0, 8 * SECOND), 8 * SECOND);
        assert_eq!(seek_to(0.5, -SECOND), 0);
    }

    #[test]
    fn arrow_key_steps_inside_message() {
        let step = 5 * SECOND;
        assert_eq!(nudge(SECOND, 8 * SECOND, step), 6 * SECOND);
        assert_eq!(nudge(6 * SECOND, 8 * SECOND, step), 8 * SECOND);
        assert_eq!(nudge(2 * SECOND, 8 * SECOND, -step), 0);
        assert_eq!(nudge(i64::MAX, 8 * SECOND, step), 8 * SECOND);
    }

    // The sample keeps its row, as a disposed row hides its player and a render would wait for
    // width.
    #[test]
    fn sample_player_is_visible() {
        skip_without_gtk!();
        let sample = super::sample(crate::models::VoiceShape {
            heights: vec![0.5; 8],
            length: Some(Duration::from_secs(3)),
        });
        assert!(sample.is_visible());
    }

    #[test]
    fn speed_button_cycles_and_resets() {
        skip_without_gtk!();
        let row = super::ChatRow::default();
        row.show_voice(crate::models::VoiceShape {
            heights: vec![0.5; 4],
            length: Some(Duration::from_secs(3)),
        });
        let player = row.imp().media_voice.get().expect("the player");
        let shown = || {
            player
                .speed_button
                .child()
                .and_downcast::<gtk::Label>()
                .expect("the label")
                .label()
        };
        assert_eq!(shown(), "1x");
        assert_eq!(
            player.speed_button.tooltip_text().as_deref(),
            Some("Playback Speed")
        );
        player.speed_button.emit_clicked();
        assert_eq!(shown(), "1.5x");
        player.speed_button.emit_clicked();
        assert_eq!(shown(), "2x");
        player.speed_button.emit_clicked();
        assert_eq!(shown(), "1x");
        player.speed_button.emit_clicked();
        row.stop_voice();
        assert_eq!(shown(), "1x", "recycled row at 1x");
    }

    #[test]
    fn voice_time_position_else_length() {
        let length = Some(Duration::from_secs(75));
        assert_eq!(time_text(None, length), "1:15");
        assert_eq!(time_text(Some(Duration::from_secs(3)), length), "0:03");
        assert_eq!(time_text(Some(Duration::ZERO), None), "0:00");
        assert_eq!(time_text(None, None), "");
    }
}
