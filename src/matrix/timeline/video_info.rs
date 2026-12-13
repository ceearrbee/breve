//! Reads the size, duration and a poster frame of an outgoing video with `GStreamer`. Receiving
//! clients use them to show a preview before play.

use std::time::Duration;

use matrix_sdk::attachment::BaseVideoInfo;
use matrix_sdk::ruma::UInt;

#[derive(Debug)]
pub(super) struct VideoProbe {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) duration: Option<Duration>,
    /// One frame, upright.
    pub(super) poster: gdk_pixbuf::Pixbuf,
}

/// A frame one second in avoids a black first frame, and short videos use the first frame.
pub(super) fn poster_position(duration: Option<Duration>) -> Duration {
    match duration {
        Some(length) if length >= Duration::from_secs(3) => Duration::from_secs(1),
        _ => Duration::ZERO,
    }
}

pub(super) fn video_base_info(probe: &VideoProbe, size: Option<UInt>) -> BaseVideoInfo {
    BaseVideoInfo {
        duration: probe.duration,
        width: Some(UInt::from(probe.width)),
        height: Some(UInt::from(probe.height)),
        size,
        blurhash: None,
    }
}

pub(super) use desktop::probe;

mod desktop {
    use std::path::Path;
    use std::time::Duration;

    use gstreamer as gst;
    use gstreamer::prelude::*;

    use super::{poster_position, VideoProbe};

    // Timeout for each probe step.
    const STEP: Duration = Duration::from_secs(8);

    /// `None` on a missing plugin, an unplayable file or a timeout. This blocks, so run it off the
    /// main thread.
    pub(in crate::matrix::timeline) fn probe(path: &Path) -> Option<VideoProbe> {
        gst::init().ok()?;
        let uri = glib::filename_to_uri(path, None).ok()?;
        let sink = gst::ElementFactory::make("gdkpixbufsink").build().ok()?;
        // Camera footage stores rotation in tags, and the flip applies it.
        let flip = gst::ElementFactory::make("videoflip")
            .property_from_str("video-direction", "auto")
            .build()
            .ok()?;
        let silence = gst::ElementFactory::make("fakesink").build().ok()?;
        let playbin = gst::ElementFactory::make("playbin")
            .property("uri", uri.as_str())
            .property("video-sink", &sink)
            .property("video-filter", &flip)
            .property("audio-sink", &silence)
            .build()
            .ok()?;
        let found = read(&playbin, &sink);
        let _ = playbin.set_state(gst::State::Null);
        found
    }

    fn read(playbin: &gst::Element, sink: &gst::Element) -> Option<VideoProbe> {
        let bus = playbin.bus()?;
        playbin.set_state(gst::State::Paused).ok()?;
        settle(&bus)?;
        let duration = playbin
            .query_duration::<gst::ClockTime>()
            .map(|length| Duration::from_nanos(length.nseconds()));
        let at = poster_position(duration);
        if !at.is_zero() {
            let nanos = u64::try_from(at.as_nanos()).ok()?;
            playbin
                .seek_simple(
                    gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                    gst::ClockTime::from_nseconds(nanos),
                )
                .ok()?;
            settle(&bus)?;
        }
        let poster = sink.property::<Option<gdk_pixbuf::Pixbuf>>("last-pixbuf")?;
        Some(VideoProbe {
            width: u32::try_from(poster.width()).ok()?,
            height: u32::try_from(poster.height()).ok()?,
            duration,
            poster,
        })
    }

    fn settle(bus: &gst::Bus) -> Option<()> {
        let message = bus.timed_pop_filtered(
            gst::ClockTime::from_nseconds(u64::try_from(STEP.as_nanos()).ok()?),
            &[gst::MessageType::AsyncDone, gst::MessageType::Error],
        )?;
        matches!(message.view(), gst::MessageView::AsyncDone(_)).then_some(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::poster_position;

    #[test]
    fn poster_sits_into_long_video() {
        assert_eq!(
            poster_position(Some(Duration::from_secs(42))),
            Duration::from_secs(1)
        );
        assert_eq!(
            poster_position(Some(Duration::from_secs(2))),
            Duration::ZERO
        );
        assert_eq!(poster_position(None), Duration::ZERO);
    }
}
