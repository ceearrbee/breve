//! Voice messages, with a microphone button and a recording bar that replaces the composer box.
//! One press starts a recording, and holding a key isn't a keyboard action.

mod expiry;
mod failed_send;
pub(super) use failed_send::{forget_unsettled_sends, keep_unsettled_sends};
pub(super) mod kept;
mod phase;
pub(super) mod recorder;
pub(crate) mod waveform;

use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;

use self::phase::{step, Phase, Press, Step};
use self::recorder::{Recorder, Recording};
use self::waveform::{elapsed_label, resample, too_short, LONGEST, POINTS};
use super::ChatView;
use crate::matrix::TimelineCommand;

const TICK: Duration = Duration::from_millis(250);
const DRAWN: usize = 400;
const BAR_PX: f64 = 3.0;
const GAP_PX: f64 = 2.0;

#[derive(Default)]
pub(crate) struct Session {
    phase: Phase,
    recorder: Option<Recorder>,
    // A stopped recording, for Play, Send or Delete.
    kept: Option<Recording>,
    // The key and file of the kept recording that `kept` came from. It stays kept until Send
    // or Delete.
    restored: Option<(String, String)>,
    // Plays `kept` and starts a new stream each time a playback ends.
    player: Option<crate::support::audio_stream::AudioStream>,
    levels: Vec<f32>,
    tick: Option<glib::SourceId>,
    // An expiry came while the microphone was stopping, so the finished file is kept for the key.
    keep_as: Option<String>,
    // The file the microphone still writes while the phase is Finishing.
    finishing: Option<std::path::PathBuf>,
}

impl Session {
    fn end_finish(&mut self, path: &std::path::Path) -> Finished {
        if self.finishing.as_deref() != Some(path) {
            return Finished::NotOurs;
        }
        self.finishing = None;
        self.keep_as.take().map_or(Finished::Bar, Finished::Kept)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Finished {
    // Another recording's finish owns the session now.
    NotOurs,
    Kept(String),
    Bar,
}

impl ChatView {
    pub(super) fn setup_voice(&self) {
        let imp = self.imp();
        // The pointer arrives before the click, and `GStreamer` loads in that time.
        let near = gtk::EventControllerMotion::new();
        near.connect_enter(|_, _, _| recorder::warm());
        imp.voice_button.add_controller(near);
        for (button, press) in [
            (&*imp.voice_button, Press::Record),
            (&*imp.voice_send_button, Press::Send),
            (&*imp.voice_play_button, Press::Play),
        ] {
            button.connect_clicked(weak!(self as view, move |_| view.voice_press(press)));
        }
        imp.voice_delete_button
            .connect_clicked(weak!(self as view, move |_| view.ask_to_delete_recording()));
        let escape = gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::CallbackAction::new(glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _| {
                    view.ask_to_delete_recording();
                    glib::Propagation::Stop
                }
            ))),
        );
        let keys = gtk::ShortcutController::new();
        keys.add_shortcut(escape);
        imp.voice_bar.add_controller(keys);
        imp.voice_wave
            .set_draw_func(weak!(self as view, move |area, cr, width, height| view
                .draw_levels(area, cr, width, height)));
    }

    // Escape and the Delete button ask first: a recording can be 15 minutes long.
    fn ask_to_delete_recording(&self) {
        if step(self.imp().voice.borrow().phase, Press::Delete) != Step::Discard {
            return;
        }
        let stamp = self.imp().compose_generation.current();
        crate::support::widgets::confirm(
            self,
            &gettextrs::gettext("Delete the Recording?"),
            "",
            &gettextrs::gettext("Delete"),
            weak!(self as view, move || {
                // The recording of another conversation isn't the one asked about.
                if view.imp().compose_generation.is_current(stamp) {
                    view.voice_press(Press::Delete);
                }
            }),
        );
    }

    fn voice_press(&self, press: Press) {
        let phase = self.imp().voice.borrow().phase;
        match step(phase, press) {
            Step::Start => self.start_recording(),
            Step::FinishAndKeep => self.finish_recording(),
            Step::TogglePlayback => self.toggle_playback(),
            Step::SendKept => {
                self.stop_playback();
                let kept = self.imp().voice.borrow_mut().kept.take();
                let copy = kept.clone();
                if kept.is_none_or(|recording| self.send_recording(recording)) {
                    if let Some(recording) = copy {
                        self.note_voice_sending(recording);
                    }
                    self.forget_restored();
                    self.close_voice_bar();
                    self.restore_kept_recording_soon();
                }
            }
            Step::Discard => {
                self.forget_restored();
                self.discard_recording();
                self.restore_kept_recording_soon();
            }
            Step::Ignore => {}
        }
    }

    fn start_recording(&self) {
        let level_view = self.downgrade();
        let error_view = self.downgrade();
        let started = Recorder::start(
            move |level| {
                if let Some(view) = level_view.upgrade() {
                    view.push_level(level);
                }
            },
            move || {
                if let Some(view) = error_view.upgrade() {
                    view.recording_failed();
                }
            },
        );
        let recorder = match started {
            Ok(recorder) => recorder,
            Err(error) => {
                tracing::warn!(%error, "failed to start voice recording");
                self.voice_toast(&gettextrs::gettext(
                    "Breve can't record. Check the microphone and its permission.",
                ));
                return;
            }
        };
        let tick = glib::timeout_add_local(
            TICK,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || view.tick()
            ),
        );
        {
            let mut voice = self.imp().voice.borrow_mut();
            voice.recorder = Some(recorder);
            voice.phase = Phase::Recording;
            voice.levels.clear();
            voice.tick = Some(tick);
        }
        self.show_voice_bar(true);
    }

    fn tick(&self) -> glib::ControlFlow {
        let elapsed = self
            .imp()
            .voice
            .borrow()
            .recorder
            .as_ref()
            .map(Recorder::elapsed);
        let Some(elapsed) = elapsed else {
            return glib::ControlFlow::Continue;
        };
        self.imp().voice_time.set_label(&elapsed_label(elapsed));
        if elapsed >= LONGEST {
            self.voice_press(Press::Limit);
        }
        glib::ControlFlow::Continue
    }

    fn stop_tick(&self) {
        if let Some(tick) = self.imp().voice.borrow_mut().tick.take() {
            tick.remove();
        }
    }

    fn finish_recording(&self) {
        let imp = self.imp();
        let recorder = {
            let mut voice = imp.voice.borrow_mut();
            voice.phase = Phase::Finishing;
            let recorder = voice.recorder.take();
            voice.finishing = recorder.as_ref().map(|recorder| recorder.path().to_owned());
            recorder
        };
        self.stop_tick();
        let Some(recorder) = recorder else {
            self.close_voice_bar();
            return;
        };
        imp.voice_send_button.set_sensitive(false);
        imp.voice_delete_button.set_sensitive(false);
        let stamp = imp.compose_generation.current();
        let path = recorder.path().to_owned();
        glib::spawn_future_local(weak!(self as view, async move {
            let finished = recorder.finish().await;
            let ours = view.imp().voice.borrow_mut().end_finish(&path);
            if let Finished::Kept(key) = &ours {
                expiry::keep_finished(key, finished);
                return;
            }
            // The view left the conversation during the wait. The file is for that
            // conversation, and its bar is already closed.
            if ours == Finished::NotOurs || !view.imp().compose_generation.is_current(stamp) {
                if let Ok(recording) = &finished {
                    delete_file(recording);
                }
                return;
            }
            match finished {
                Ok(recording) if too_short(recording.length) => {
                    delete_file(&recording);
                    view.close_voice_bar();
                    view.voice_toast(&gettextrs::gettext("The recording is too short to send"));
                }
                Ok(recording) => view.keep_recording(recording),
                Err(error) => {
                    tracing::warn!(%error, "failed to finish voice recording");
                    view.close_voice_bar();
                    view.voice_toast(&gettextrs::gettext("The recording couldn't be finished"));
                }
            }
        }));
    }

    fn keep_recording(&self, recording: Recording) {
        self.show_ready(recording);
        let imp = self.imp();
        // Focus is on Play. Enter listens first, and a second Enter on Send sends.
        imp.voice_play_button.grab_focus();
        crate::support::announce::announce(
            &imp.voice_bar.get(),
            &gettextrs::gettext("Recording ready."),
            gtk::AccessibleAnnouncementPriority::Medium,
        );
    }

    fn show_ready(&self, recording: Recording) {
        let imp = self.imp();
        imp.voice_time.set_label(&elapsed_label(recording.length));
        {
            let mut voice = imp.voice.borrow_mut();
            voice.kept = Some(recording);
            voice.phase = Phase::Ready;
        }
        imp.voice_send_button.set_sensitive(true);
        imp.voice_delete_button.set_sensitive(true);
        self.name_voice_send(false);
        imp.voice_play_button.set_visible(true);
        self.show_playing(false);
    }

    /// Shows the recording an expiry kept for this conversation, stopped as it was. Takes no
    /// focus: a restore opens many tabs at once.
    pub(super) fn restore_kept_recording(&self) {
        let Some(key) = self.draft_key().filter(|key| kept::has(key)) else {
            return;
        };
        if self.imp().voice.borrow().phase != Phase::Idle || expiry::shown_elsewhere(&key, self) {
            return;
        }
        let Some((file, recording)) = kept::take(&key) else {
            return;
        };
        self.show_on_bar(recording);
        expiry::mark_shown(&key, self);
        self.imp().voice.borrow_mut().restored = Some((key, file));
    }

    fn show_on_bar(&self, recording: Recording) {
        let imp = self.imp();
        imp.composer_box.set_visible(false);
        imp.voice_bar.set_visible(true);
        {
            let mut voice = imp.voice.borrow_mut();
            let from = recording.levels.len().saturating_sub(DRAWN);
            voice.levels = recording.levels[from..].to_vec();
        }
        self.show_ready(recording);
        imp.voice_wave.queue_draw();
    }

    fn forget_restored(&self) {
        let restored = self.imp().voice.borrow_mut().restored.take();
        if let Some((key, file)) = restored {
            kept::forget(&key, &file);
        }
    }

    /// Runs after the conversation has opened, so the open's reset doesn't delete the recording.
    pub(super) fn restore_kept_recording_soon(&self) {
        if !self.draft_key().is_some_and(|key| kept::has(&key)) {
            return;
        }
        glib::idle_add_local_once(weak!(self as view, move || {
            view.restore_kept_recording();
        }));
    }

    fn name_voice_send(&self, recording: bool) {
        let button = &*self.imp().voice_send_button;
        if recording {
            button.set_icon_name("media-playback-stop-symbolic");
            crate::support::widgets::name_control(button, &gettextrs::gettext("Stop recording"));
        } else {
            button.set_icon_name("breve-send-symbolic");
            crate::support::widgets::name_control(
                button,
                &gettextrs::gettext("Send the voice message"),
            );
        }
    }

    fn show_playing(&self, playing: bool) {
        let (icon, words) = if playing {
            (
                "media-playback-pause-symbolic",
                gettextrs::gettext("Pause the recording"),
            )
        } else {
            (
                "media-playback-start-symbolic",
                gettextrs::gettext("Play the recording"),
            )
        };
        let button = &*self.imp().voice_play_button;
        button.set_icon_name(icon);
        crate::support::widgets::name_control(button, &words);
    }

    // Toggles playback, and a recording that ended plays again from a new stream.
    fn toggle_playback(&self) {
        let (path, player) = {
            let voice = self.imp().voice.borrow();
            let Some(kept) = voice.kept.as_ref() else {
                return;
            };
            (kept.path.clone(), voice.player.clone())
        };
        if let Some(player) = player.filter(|player| !player.is_ended() && player.error().is_none())
        {
            if player.is_playing() {
                player.pause();
                self.show_playing(false);
            } else {
                player.play();
                self.show_playing(true);
            }
            return;
        }
        self.stop_playback();
        let player = crate::support::audio_stream::AudioStream::for_filename(&path);
        if let Some(error) = player.error() {
            tracing::warn!(%error, "failed to open voice recording");
            self.voice_toast(&gettextrs::gettext("The recording couldn't be played"));
            return;
        }
        player.connect_ended_notify(weak!(self as view, move |player| {
            if player.is_ended() {
                view.show_playing(false);
            }
        }));
        player.connect_error_notify(weak!(self as view, move |player| {
            if let Some(error) = player.error() {
                tracing::warn!(%error, "failed to play voice recording");
                view.show_playing(false);
                view.voice_toast(&gettextrs::gettext("The recording couldn't be played"));
            }
        }));
        player.play();
        self.imp().voice.borrow_mut().player = Some(player);
        self.show_playing(true);
    }

    fn stop_playback(&self) {
        let player = self.imp().voice.borrow_mut().player.take();
        if let Some(player) = player {
            player.shutdown();
        }
    }

    /// Called when the conversation goes out of sight. The microphone stops, a playing preview
    /// pauses, and the recording waits for Play, Send or Delete.
    pub(super) fn hold_recording(&self) {
        if self.imp().voice.borrow().phase == Phase::Recording {
            self.finish_recording();
        }
        self.pause_preview();
    }

    fn pause_preview(&self) {
        let player = self.imp().voice.borrow().player.clone();
        if let Some(player) = player {
            if player.is_playing() {
                player.pause();
            }
            self.show_playing(false);
        }
    }

    pub(super) fn drop_recording(&self) {
        self.stop_playback();
        let (recorder, kept, restored) = {
            let mut voice = self.imp().voice.borrow_mut();
            (
                voice.recorder.take(),
                voice.kept.take(),
                voice.restored.take(),
            )
        };
        if let Some((_, file)) = restored {
            kept::refresh(&file);
        }
        if let Some(recorder) = recorder {
            recorder.discard();
        }
        if let Some(recording) = kept {
            delete_file(&recording);
        }
    }

    pub(crate) fn loses_recording_on_open(
        &self,
        room: &crate::models::RoomObject,
        thread: Option<&matrix_sdk::ruma::EventId>,
    ) -> bool {
        let same = self.is_showing_conversation(room, thread);
        self.imp().voice.borrow().phase.lost_on_open(same)
    }

    pub(in crate::chat) fn is_showing_conversation(
        &self,
        room: &crate::models::RoomObject,
        thread: Option<&matrix_sdk::ruma::EventId>,
    ) -> bool {
        let imp = self.imp();
        imp.thread_root.borrow().as_deref() == thread
            && imp
                .room
                .borrow()
                .as_ref()
                .is_some_and(|current| current.room_id() == room.room_id())
    }

    /// Runs `then` after the user agrees to delete the recording, as opening another
    /// conversation would drop it. It doesn't run if the view changes while the question shows.
    pub(crate) fn after_leaving_recording(&self, then: impl Fn(&Self) + 'static) {
        self.after_deleting_recording(
            &gettextrs::gettext("Opening a conversation deletes the unsent voice message."),
            |_| true,
            then,
        );
    }

    /// Asks with `body`, then deletes the recording and runs `then`. Skips both if the view
    /// changes while the question shows or `still_wanted` is false at the answer.
    pub(crate) fn after_deleting_recording(
        &self,
        body: &str,
        still_wanted: impl Fn(&Self) -> bool + 'static,
        then: impl Fn(&Self) + 'static,
    ) {
        let stamp = self.imp().compose_generation.current();
        crate::support::widgets::confirm(
            self,
            &gettextrs::gettext("Delete the Recording?"),
            body,
            &gettextrs::gettext("Delete"),
            weak!(self as view, move || {
                if view.imp().compose_generation.is_current(stamp) && still_wanted(&view) {
                    view.delete_recording();
                    then(&view);
                }
            }),
        );
    }

    pub(crate) fn has_recording(&self) -> bool {
        self.imp().voice.borrow().phase.has_recording()
    }

    #[cfg(test)]
    pub(crate) fn hold_test_recording(&self) {
        self.imp().voice.borrow_mut().phase = Phase::Ready;
    }

    #[cfg(test)]
    pub(crate) fn hold_test_recording_file(&self, room_id: &str, path: &std::path::Path) {
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id(room_id);
        let imp = self.imp();
        imp.room.replace(Some(room));
        let mut voice = imp.voice.borrow_mut();
        voice.phase = Phase::Ready;
        voice.kept = Some(Recording {
            path: path.to_owned(),
            length: Duration::from_secs(3),
            levels: vec![0.2, 0.8, 0.4],
        });
    }

    #[cfg(test)]
    pub(crate) fn hold_test_thread_recording_file(
        &self,
        room_id: &str,
        root: &str,
        path: &std::path::Path,
    ) {
        self.hold_test_recording_file(room_id, path);
        let root = matrix_sdk::ruma::OwnedEventId::try_from(root).expect("a valid event id");
        self.imp().thread_root.replace(Some(root));
    }

    #[cfg(test)]
    pub(crate) fn hold_test_microphone(&self) {
        self.imp().voice.borrow_mut().phase = Phase::Recording;
    }

    pub(crate) fn delete_recording(&self) {
        self.forget_restored();
        self.discard_recording();
    }

    pub(crate) fn discard_recording(&self) {
        self.stop_tick();
        self.drop_recording();
        self.close_voice_bar();
    }

    // The microphone stopped on an error, so the part already recorded is discarded.
    fn recording_failed(&self) {
        if self.imp().voice.borrow().phase != Phase::Recording {
            return;
        }
        self.discard_recording();
        self.voice_toast(&gettextrs::gettext(
            "Microphone disconnected. Recording discarded.",
        ));
    }

    // Returns `false` and keeps the recording for Send if the conversation isn't open yet.
    fn send_recording(&self, recording: Recording) -> bool {
        if !self.timeline_open() {
            self.keep_recording(recording);
            self.toast_not_open();
            return false;
        }
        let waveform = resample(&recording.levels, POINTS);
        let in_reply_to = self.take_reply();
        self.send_command(TimelineCommand::SendVoice {
            path: recording.path,
            length: recording.length,
            waveform,
            in_reply_to,
        });
        true
    }

    fn push_level(&self, level: f32) {
        {
            let mut voice = self.imp().voice.borrow_mut();
            voice.levels.push(level);
            let excess = voice.levels.len().saturating_sub(DRAWN);
            voice.levels.drain(..excess);
        }
        self.imp().voice_wave.queue_draw();
    }

    fn draw_levels(
        &self,
        area: &gtk::DrawingArea,
        cr: &gtk::cairo::Context,
        width: i32,
        height: i32,
    ) {
        let color = area.color();
        cr.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()) * 0.7,
        );
        let height = f64::from(height);
        let mut x = f64::from(width) - BAR_PX;
        for level in self.imp().voice.borrow().levels.iter().rev() {
            if x < 0.0 {
                break;
            }
            let bar = (f64::from(*level) * height).max(2.0);
            cr.rectangle(x, (height - bar) / 2.0, BAR_PX, bar);
            x -= BAR_PX + GAP_PX;
        }
        let _ = cr.fill();
    }

    fn show_voice_bar(&self, recording: bool) {
        let imp = self.imp();
        imp.composer_box.set_visible(!recording);
        imp.voice_bar.set_visible(recording);
        imp.voice_play_button.set_visible(false);
        if recording {
            imp.voice_time.set_label(&elapsed_label(Duration::ZERO));
            imp.voice_send_button.set_sensitive(true);
            imp.voice_delete_button.set_sensitive(true);
            self.name_voice_send(true);
            imp.voice_send_button.grab_focus();
            crate::support::announce::announce(
                &imp.voice_bar.get(),
                &gettextrs::gettext("Recording. Press Enter to stop or Escape to cancel."),
                gtk::AccessibleAnnouncementPriority::Medium,
            );
        } else {
            imp.message_entry.grab_focus();
        }
    }

    fn close_voice_bar(&self) {
        {
            let mut voice = self.imp().voice.borrow_mut();
            voice.phase = Phase::Idle;
            voice.levels.clear();
        }
        self.show_voice_bar(false);
    }

    fn voice_toast(&self, message: &str) {
        crate::support::widgets::toast_near(self, message);
    }
}

#[cfg(test)]
impl ChatView {
    /// For the manual's figures.
    pub(crate) fn sample_voice_bar(&self, levels: &[f32], elapsed: Duration) {
        self.show_voice_bar(true);
        for level in levels {
            self.push_level(*level);
        }
        self.imp().voice_time.set_label(&elapsed_label(elapsed));
    }
}

/// Test access to the kept folder from outside `crate::chat`.
#[cfg(test)]
pub(crate) mod test_kept {
    pub(crate) fn begin_session(user: &str) {
        super::kept::begin_session(user);
    }

    pub(crate) fn has(key: &str) -> bool {
        super::kept::has(key)
    }

    pub(crate) fn key(room_id: &str, thread_root: Option<&str>) -> String {
        crate::chat::drafts::key(room_id, thread_root)
    }
}

// A file that [`kept::stash`] moved away is already gone.
fn delete_file(recording: &Recording) {
    crate::logging::warn_err(
        "failed to delete voice recording",
        crate::support::files::remove_if_present(&recording.path),
    );
}

#[cfg(test)]
mod tests;
