//! Audio-only `playbin` behind a `gtk::MediaStream`, for voice messages at 1.5x or 2x.
//! `gtk::MediaFile` has no rate control. [`crate::support::media::retire`] holds a finished stream.

pub(crate) mod speed;
#[cfg(test)]
mod tests;

use std::path::Path;

use gtk::gio;
use gtk::subclass::prelude::ObjectSubclassIsExt;

glib::wrapper! {
    pub(crate) struct AudioStream(ObjectSubclass<imp::AudioStream>)
        @extends gtk::MediaStream,
        @implements gtk::gdk::Paintable;
}

impl AudioStream {
    /// Sets mute and volume before any play. The sound server's remembered mute of an
    /// earlier stream then doesn't carry over.
    pub(crate) fn for_file(file: &gio::File) -> Self {
        let stream: Self = glib::Object::new();
        stream.imp().open(file);
        stream
    }

    pub(crate) fn for_filename(path: impl AsRef<Path>) -> Self {
        Self::for_file(&gio::File::for_path(path))
    }

    /// A prepared stream seeks to its current position to apply the rate.
    pub(crate) fn set_rate(&self, rate: f64) {
        self.imp().set_rate(rate);
    }

    /// Stops the pipeline and its timer now; `dispose` only runs at the last reference.
    pub(crate) fn shutdown(&self) {
        self.imp().shutdown();
    }
}

mod imp {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use glib::subclass::prelude::*;
    use gstreamer as gst;
    use gstreamer::prelude::*;
    use gtk::gio;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    use super::speed::{micros_of, nanos_of, rate_change, rate_differs, RateChange};

    const POLL: Duration = Duration::from_millis(100);

    pub(crate) struct AudioStream {
        pipeline: RefCell<Option<gst::Element>>,
        watch: RefCell<Option<gst::bus::BusWatchGuard>>,
        poll: RefCell<Option<glib::SourceId>>,
        rate: Cell<f64>,
        // Rate of the last seek, which is the rate the pipeline has.
        sent: Cell<f64>,
        // Target of a GTK seek still waiting for its async-done.
        seeking: Cell<Option<i64>>,
    }

    impl std::fmt::Debug for AudioStream {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("AudioStream")
                .field("rate", &self.rate.get())
                .finish_non_exhaustive()
        }
    }

    impl Default for AudioStream {
        fn default() -> Self {
            Self {
                pipeline: RefCell::default(),
                watch: RefCell::default(),
                poll: RefCell::default(),
                rate: Cell::new(1.0),
                sent: Cell::new(1.0),
                seeking: Cell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AudioStream {
        const NAME: &'static str = "BreveAudioStream";
        type Type = super::AudioStream;
        type ParentType = gtk::MediaStream;
    }

    impl ObjectImpl for AudioStream {
        fn dispose(&self) {
            self.shutdown();
        }
    }

    impl MediaStreamImpl for AudioStream {
        fn play(&self) -> bool {
            self.apply_audio();
            let obj = self.obj();
            if obj.is_ended() && self.seeking.get().is_none() {
                let _ = self.seek_pipeline(0);
            } else if obj.is_prepared() && self.rate_unsent() {
                let at = self.position().unwrap_or(0);
                let _ = self.seek_pipeline(at);
            }
            if self.set_state(gst::State::Playing) {
                self.start_poll();
                true
            } else {
                false
            }
        }

        fn pause(&self) {
            self.stop_poll();
            self.set_state(gst::State::Paused);
            self.tick();
        }

        fn seek(&self, timestamp: i64) {
            self.seeking.set(Some(timestamp.max(0)));
            if self.seek_pipeline(timestamp).is_err() {
                self.seeking.set(None);
                self.obj().seek_failed();
            }
        }

        fn update_audio(&self, muted: bool, volume: f64) {
            self.set_audio(muted, volume);
        }
    }

    impl AudioStream {
        pub(super) fn open(&self, file: &gio::File) {
            if let Err(error) = self.build(file) {
                self.obj().set_error(error);
                return;
            }
            self.apply_audio();
            if !self.set_state(gst::State::Paused) {
                self.obj().set_error(glib::Error::new(
                    gst::CoreError::StateChange,
                    "the audio stream did not start",
                ));
            }
        }

        fn build(&self, file: &gio::File) -> Result<(), glib::Error> {
            gst::init()?;
            let fail = |error: glib::BoolError| {
                glib::Error::new(gst::CoreError::MissingPlugin, &error.to_string())
            };
            let pipeline = gst::ElementFactory::make("playbin").build().map_err(fail)?;
            pipeline.set_property("uri", file.uri().as_str());
            // Discard embedded cover art.
            if let Ok(sink) = gst::ElementFactory::make("fakesink").build() {
                pipeline.set_property("video-sink", sink.to_value());
            }
            if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
                pipeline.set_property("audio-filter", tempo.to_value());
            }
            let bus = pipeline.bus().ok_or_else(|| {
                glib::Error::new(gst::CoreError::Failed, "the audio stream has no bus")
            })?;
            let weak = self.obj().downgrade();
            let guard = bus
                .add_watch_local(move |_, message| {
                    let Some(stream) = weak.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    stream.imp().on_message(message);
                    glib::ControlFlow::Continue
                })
                .map_err(fail)?;
            *self.watch.borrow_mut() = Some(guard);
            *self.pipeline.borrow_mut() = Some(pipeline);
            Ok(())
        }

        pub(super) fn set_rate(&self, rate: f64) {
            self.rate.set(rate);
            let obj = self.obj();
            let change = rate_change(
                obj.is_prepared(),
                obj.is_ended(),
                self.seeking.get(),
                self.position(),
            );
            if let RateChange::SeekNow(at) = change {
                let _ = self.seek_pipeline(at);
            }
        }

        pub(super) fn shutdown(&self) {
            self.stop_poll();
            self.watch.borrow_mut().take();
            let pipeline = self.pipeline.borrow_mut().take();
            if let Some(pipeline) = pipeline {
                let _ = pipeline.set_state(gst::State::Null);
            }
        }

        fn rate_unsent(&self) -> bool {
            rate_differs(self.rate.get(), self.sent.get())
        }

        fn pipeline(&self) -> Option<gst::Element> {
            self.pipeline.borrow().clone()
        }

        #[cfg(test)]
        pub(super) fn pipeline_state(&self) -> Option<gst::State> {
            self.pipeline().map(|pipeline| pipeline.current_state())
        }

        fn set_state(&self, state: gst::State) -> bool {
            self.pipeline()
                .is_some_and(|pipeline| pipeline.set_state(state).is_ok())
        }

        // Flush seek to `at` microseconds at the stream's rate.
        fn seek_pipeline(&self, at: i64) -> Result<(), glib::BoolError> {
            let pipeline = self
                .pipeline()
                .ok_or_else(|| glib::bool_error!("the audio stream has no pipeline"))?;
            pipeline.seek(
                self.rate.get(),
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                gst::ClockTime::from_nseconds(nanos_of(at)),
                gst::SeekType::None,
                gst::ClockTime::NONE,
            )?;
            self.sent.set(self.rate.get());
            Ok(())
        }

        fn apply_audio(&self) {
            let obj = self.obj();
            self.set_audio(obj.is_muted(), obj.volume());
        }

        fn set_audio(&self, muted: bool, volume: f64) {
            if let Some(pipeline) = self.pipeline() {
                pipeline.set_property("mute", muted);
                pipeline.set_property("volume", volume.clamp(0.0, 1.0));
            }
        }

        // In microseconds.
        fn position(&self) -> Option<i64> {
            self.pipeline()?
                .query_position::<gst::ClockTime>()
                .map(|time| micros_of(time.nseconds()))
        }

        // Microseconds; 0 when the file doesn't say.
        fn duration(&self) -> i64 {
            self.pipeline()
                .and_then(|pipeline| pipeline.query_duration::<gst::ClockTime>())
                .map_or(0, |time| micros_of(time.nseconds()))
        }

        fn seekable(&self) -> bool {
            let mut query = gst::query::Seeking::new(gst::Format::Time);
            self.pipeline()
                .is_some_and(|pipeline| pipeline.query(&mut query))
                && query.result().0
        }

        // Pushes the position to GTK. It is only valid on a prepared stream.
        fn tick(&self) {
            let obj = self.obj();
            if !obj.is_prepared() {
                return;
            }
            if let Some(at) = self.position() {
                obj.update(at);
            }
        }

        fn start_poll(&self) {
            if self.poll.borrow().is_some() {
                return;
            }
            let weak = self.obj().downgrade();
            let source = glib::timeout_add_local(POLL, move || {
                let Some(stream) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                stream.imp().tick();
                glib::ControlFlow::Continue
            });
            *self.poll.borrow_mut() = Some(source);
        }

        fn stop_poll(&self) {
            let source = self.poll.borrow_mut().take();
            if let Some(source) = source {
                source.remove();
            }
        }

        fn on_message(&self, message: &gst::Message) {
            use gst::MessageView;
            let obj = self.obj();
            match message.view() {
                MessageView::AsyncDone(_) => self.on_async_done(message),
                MessageView::Eos(_) if obj.is_prepared() => {
                    self.stop_poll();
                    self.set_state(gst::State::Paused);
                    obj.stream_ended();
                }
                MessageView::Error(error) => {
                    tracing::warn!(error = %error.error(), "audio stream failed");
                    // `set_error` pauses a playing stream, and the pipeline stops after it.
                    obj.set_error(error.error());
                    self.stop_poll();
                    self.set_state(gst::State::Null);
                }
                _ => {}
            }
        }

        // The first async-done prepares the stream with the file length, and later ones end a GTK
        // seek.
        fn on_async_done(&self, message: &gst::Message) {
            let obj = self.obj();
            let from_pipeline = self
                .pipeline()
                .zip(message.src())
                .is_some_and(|(pipeline, src)| src == pipeline.upcast_ref::<gst::Object>());
            if !from_pipeline || obj.error().is_some() {
                return;
            }
            if !obj.is_prepared() {
                obj.stream_prepared(true, false, self.seekable(), self.duration());
                // Seeking before preroll fails, so a rate set earlier is applied now.
                if self.rate_unsent() {
                    let _ = self.seek_pipeline(self.position().unwrap_or(0));
                }
            } else if self.seeking.take().is_some() {
                obj.seek_success();
                self.tick();
            }
        }
    }
}
