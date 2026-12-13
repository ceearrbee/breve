//! Records the microphone to an Ogg Opus file through `GStreamer`, with a level every 100 ms.

use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug)]
pub(crate) struct Recording {
    pub path: PathBuf,
    pub length: Duration,
    /// One level per 100 ms, in 0..1.
    pub levels: Vec<f32>,
}

pub(crate) use desktop::Recorder;

/// Loads `GStreamer` and its plugin registry once, on its own thread. A registry that an
/// update made stale takes seconds to build, which would otherwise block the GTK thread.
pub(crate) fn warm() {
    {
        static WARM: std::sync::Once = std::sync::Once::new();
        WARM.call_once(|| {
            let started = std::thread::Builder::new()
                .name("gst-init".into())
                .spawn(|| {
                    crate::logging::warn_err("GStreamer failed to start", gstreamer::init());
                    // Trimming a sound needs the registry, so load it here, off the GTK thread.
                    crate::support::media_trim::available();
                });
            crate::logging::warn_err("GStreamer failed to start", started);
        });
    }
}

mod desktop {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gstreamer as gst;
    use gstreamer::glib;
    use gstreamer::prelude::*;

    use super::Recording;

    const CLOSE_WAIT: Duration = Duration::from_secs(3);

    /// Pipeline after the source: mono 48 kHz, a level every 100 ms, Opus at a speech bitrate.
    pub(super) const CHAIN: &str =
        "audioconvert ! audioresample ! audio/x-raw,channels=1,rate=48000 \
        ! level interval=100000000 post-messages=true ! opusenc bitrate=24000 \
        ! oggmux ! filesink name=sink";

    /// A drop stops the microphone, and deletes a recording that wasn't finished.
    pub(crate) struct Recorder {
        pipeline: gst::Element,
        path: PathBuf,
        levels: Rc<RefCell<Vec<f32>>>,
        closed: Option<tokio::sync::oneshot::Receiver<()>>,
        started: Instant,
        _watch: gst::bus::BusWatchGuard,
    }

    impl Recorder {
        /// `on_level` gets each level; `on_error` runs once if the microphone stops on an error.
        pub(crate) fn start(
            on_level: impl Fn(f32) + 'static,
            on_error: impl Fn() + 'static,
        ) -> Result<Self, String> {
            gst::init().map_err(|error| error.to_string())?;
            let source = if gst::ElementFactory::find("pulsesrc").is_some() {
                "pulsesrc"
            } else {
                "autoaudiosrc"
            };
            let pipeline = gst::parse::launch(&format!("{source} ! {CHAIN}"))
                .map_err(|error| error.to_string())?;
            let dir = crate::support::paths::private_cache_dir("voice")
                .ok_or("no private cache directory")?;
            let path = dir.join(format!("{}.ogg", glib::uuid_string_random()));
            let sink = pipeline
                .downcast_ref::<gst::Bin>()
                .and_then(|bin| bin.by_name("sink"))
                .ok_or("the pipeline has no sink")?;
            sink.set_property("location", path.to_string_lossy().as_ref());

            let levels = Rc::new(RefCell::new(Vec::new()));
            let (closed_tx, closed) = tokio::sync::oneshot::channel();
            let watch = watch(&pipeline, levels.clone(), closed_tx, on_level, on_error)?;
            // The recorder exists before the pipeline starts, so a failed start goes back to NULL
            // and leaves no file.
            let recorder = Self {
                pipeline,
                path,
                levels,
                closed: Some(closed),
                started: Instant::now(),
                _watch: watch,
            };
            if let Err(error) = recorder.pipeline.set_state(gst::State::Playing) {
                recorder.discard();
                return Err(error.to_string());
            }
            Ok(recorder)
        }

        pub(crate) fn path(&self) -> &std::path::Path {
            &self.path
        }

        pub(crate) fn elapsed(&self) -> Duration {
            self.started.elapsed()
        }

        pub(crate) async fn finish(mut self) -> Result<Recording, String> {
            let length = self.started.elapsed();
            let closed = self.closed.take().ok_or("the recording closed already")?;
            self.pipeline.send_event(gst::event::Eos::new());
            let done = glib::future_with_timeout(CLOSE_WAIT, closed).await;
            if let Err(error) = self.pipeline.set_state(gst::State::Null) {
                tracing::debug!(%error, "failed to stop recorder");
            }
            // Ogg pages written before a stuck close still play, so a long take isn't lost.
            if !matches!(done, Ok(Ok(()))) {
                if !std::fs::metadata(&self.path).is_ok_and(|file| file.len() > 0) {
                    self.discard_file();
                    return Err("the recording did not close".to_owned());
                }
                tracing::warn!("voice recording did not close; file kept as written");
            }
            Ok(Recording {
                path: self.path.clone(),
                length,
                levels: self.levels.borrow().clone(),
            })
        }

        pub(crate) fn discard(self) {
            let _ = self.pipeline.set_state(gst::State::Null);
            self.discard_file();
        }

        fn discard_file(&self) {
            crate::logging::warn_err(
                "failed to delete voice recording",
                crate::support::files::remove_if_present(&self.path),
            );
        }
    }

    impl Drop for Recorder {
        fn drop(&mut self) {
            let _ = self.pipeline.set_state(gst::State::Null);
            // `finish` takes `closed`, and any other end leaves no file.
            if self.closed.is_some() {
                self.discard_file();
            }
        }
    }

    pub(super) fn watch(
        pipeline: &gst::Element,
        levels: Rc<RefCell<Vec<f32>>>,
        closed: tokio::sync::oneshot::Sender<()>,
        on_level: impl Fn(f32) + 'static,
        on_error: impl Fn() + 'static,
    ) -> Result<gst::bus::BusWatchGuard, String> {
        let bus = pipeline.bus().ok_or("the pipeline has no bus")?;
        let mut closed = Some(closed);
        // A failing source posts an error per buffer, but the owner hears only of the first.
        let mut told = false;
        bus.add_watch_local(move |_, message| {
            match message.view() {
                gst::MessageView::Element(element) => {
                    if let Some(level) = element.structure().and_then(level_of) {
                        levels.borrow_mut().push(level);
                        on_level(level);
                    }
                }
                gst::MessageView::Eos(_) => {
                    if let Some(closed) = closed.take() {
                        let _ = closed.send(());
                    }
                }
                gst::MessageView::Error(error) if !std::mem::replace(&mut told, true) => {
                    tracing::warn!(error = %error.error(), "voice recording stopped");
                    on_error();
                }
                _ => {}
            }
            glib::ControlFlow::Continue
        })
        .map_err(|error| error.to_string())
    }

    fn level_of(structure: &gst::StructureRef) -> Option<f32> {
        if structure.name() != "level" {
            return None;
        }
        let rms = structure.get::<glib::ValueArray>("rms").ok()?;
        let db = rms.first()?.get::<f64>().ok()?;
        Some(super::super::waveform::unit_of_db(db))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_errors_reported_once() {
        use gstreamer as gst;
        use gstreamer::prelude::*;

        if crate::test_support::skip_unless(gst::init().is_ok(), "GStreamer") {
            return;
        }
        let pipeline = gst::parse::launch("fakesrc ! fakesink").expect("a pipeline");
        let told = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = told.clone();
        let (closed, _wait) = tokio::sync::oneshot::channel();
        let levels = std::rc::Rc::default();
        let _watch = super::desktop::watch(
            &pipeline,
            levels,
            closed,
            |_| {},
            move || {
                count.set(count.get() + 1);
            },
        )
        .expect("a watch");
        let bus = pipeline.bus().expect("a bus");
        for _ in 0..3 {
            let error = gst::message::Error::new(gst::CoreError::Failed, "no microphone");
            bus.post(error).expect("posted");
        }
        let context = glib::MainContext::default();
        assert!(crate::test_support::pump_until(|| told.get() > 0));
        while context.iteration(false) {}
        assert_eq!(told.get(), 1);
    }

    // Skipped where the machine has no Opus encoder.
    #[test]
    fn chain_writes_ogg_with_levels() {
        use gstreamer as gst;
        use gstreamer::prelude::*;

        let have = gst::init().is_ok() && gst::ElementFactory::find("opusenc").is_some();
        if crate::test_support::skip_unless(have, "Opus encoder") {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("test.ogg");
        let chain = super::desktop::CHAIN;
        let pipeline = gst::parse::launch(&format!("audiotestsrc num-buffers=50 ! {chain}"))
            .expect("the chain parses");
        let sink = pipeline
            .downcast_ref::<gst::Bin>()
            .and_then(|bin| bin.by_name("sink"))
            .expect("a sink");
        sink.set_property("location", path.to_string_lossy().as_ref());
        pipeline.set_state(gst::State::Playing).expect("plays");
        let bus = pipeline.bus().expect("a bus");
        let mut levels = 0;
        for message in bus.iter_timed(gst::ClockTime::from_seconds(10)) {
            match message.view() {
                gst::MessageView::Element(element)
                    if element.structure().is_some_and(|s| s.name() == "level") =>
                {
                    levels += 1;
                }
                gst::MessageView::Eos(_) | gst::MessageView::Error(_) => break,
                _ => {}
            }
        }
        pipeline.set_state(gst::State::Null).expect("stops");
        let bytes = std::fs::read(&path).expect("the file exists");
        assert!(bytes.starts_with(b"OggS"), "not an Ogg file");
        assert!(levels > 0, "no level messages");
    }
}
