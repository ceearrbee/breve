//! Cuts a part out of a sound with `GStreamer` and writes Ogg Opus (the voice message format).
//! A cut at an exact time needs a new encode: the part is decoded and encoded again.

use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TrimError {
    /// This system has no decoder or no Opus encoder.
    Unavailable,
    Unreadable,
    NotWritten,
}

const MAX_STEM_BYTES: usize = 200;

/// `talk.mp3` becomes `talk.ogg`.
pub(crate) fn trimmed_name(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("sound");
    // A stem near the 255-byte limit of a file name has no room for the extension.
    let stem = super::chars::byte_prefix(stem, MAX_STEM_BYTES);
    format!("{stem}.ogg")
}

mod desktop {
    use std::path::Path;
    use std::time::Duration;

    use gstreamer as gst;
    use gstreamer::prelude::*;

    use super::TrimError;

    // Longest wait for a decoder to start or a cut to end.
    const WAIT: Duration = Duration::from_secs(120);

    // Any sound to Opus at 48 kHz, in Ogg.
    const CHAIN: &str = "filesrc name=src ! decodebin ! audioconvert ! audioresample \
        ! audio/x-raw,rate=48000 ! opusenc bitrate=96000 ! oggmux ! filesink name=sink";

    /// Whether this system can trim: `GStreamer` starts and every element is there.
    pub(crate) fn available() -> bool {
        gst::init().is_ok()
            && [
                "filesrc",
                "decodebin",
                "audioconvert",
                "opusenc",
                "oggmux",
                "filesink",
            ]
            .iter()
            .all(|name| gst::ElementFactory::find(name).is_some())
    }

    fn pipeline(source: &Path, out: Option<&Path>) -> Result<gst::Bin, TrimError> {
        if !available() {
            return Err(TrimError::Unavailable);
        }
        let launch = if out.is_some() {
            CHAIN.to_owned()
        } else {
            "filesrc name=src ! decodebin ! audioconvert ! fakesink name=sink".to_owned()
        };
        let pipeline = gst::parse::launch(&launch)
            .ok()
            .and_then(|element| element.downcast::<gst::Bin>().ok())
            .ok_or(TrimError::Unavailable)?;
        let set = |name: &str, path: &Path| {
            if let Some(element) = pipeline.by_name(name) {
                element.set_property("location", path.to_string_lossy().as_ref());
            }
        };
        set("src", source);
        if let Some(out) = out {
            set("sink", out);
        }
        Ok(pipeline)
    }

    // Brings `pipeline` to pause, with the first data decoded.
    fn pause(pipeline: &gst::Bin) -> Result<(), TrimError> {
        pipeline
            .set_state(gst::State::Paused)
            .map_err(|_| TrimError::Unreadable)?;
        let (result, _, _) = pipeline.state(gst::ClockTime::from_seconds(WAIT.as_secs()));
        result.map(|_| ()).map_err(|_| TrimError::Unreadable)
    }

    pub(crate) fn duration(path: &Path) -> Result<Duration, TrimError> {
        let pipeline = pipeline(path, None)?;
        let length = pause(&pipeline).and_then(|()| {
            pipeline
                .query_duration::<gst::ClockTime>()
                .map(|time| Duration::from_nanos(time.nseconds()))
                .ok_or(TrimError::Unreadable)
        });
        crate::logging::warn_err("failed to stop probe", pipeline.set_state(gst::State::Null));
        length
    }

    pub(crate) fn cut(
        source: &Path,
        out: &Path,
        start: Duration,
        end: Duration,
    ) -> Result<(), TrimError> {
        let pipeline = pipeline(source, Some(out))?;
        let done = pause(&pipeline).and_then(|()| run_part(&pipeline, start, end));
        crate::logging::warn_err("failed to stop trim", pipeline.set_state(gst::State::Null));
        done
    }

    fn run_part(pipeline: &gst::Bin, start: Duration, end: Duration) -> Result<(), TrimError> {
        let time = |at: Duration| {
            gst::ClockTime::from_nseconds(u64::try_from(at.as_nanos()).unwrap_or(u64::MAX))
        };
        pipeline
            .seek(
                1.0,
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                gst::SeekType::Set,
                time(start),
                gst::SeekType::Set,
                time(end),
            )
            .map_err(|_| TrimError::Unreadable)?;
        pipeline
            .set_state(gst::State::Playing)
            .map_err(|_| TrimError::NotWritten)?;
        let bus = pipeline.bus().ok_or(TrimError::NotWritten)?;
        for message in bus.iter_timed(gst::ClockTime::from_seconds(WAIT.as_secs())) {
            match message.view() {
                gst::MessageView::Eos(_) => return Ok(()),
                gst::MessageView::Error(error) => {
                    // The text of a file element names the path, so only the domain is logged.
                    tracing::warn!(domain = %error.error().domain().as_str(), "trim failed");
                    return Err(TrimError::NotWritten);
                }
                _ => {}
            }
        }
        Err(TrimError::NotWritten)
    }
}

/// Whether this system can trim. `GStreamer` is asked once and the answer is kept.
pub(crate) fn available() -> bool {
    {
        static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *AVAILABLE.get_or_init(desktop::available)
    }
}

/// The length of the sound at `path`, from decoding the start of the file.
pub(crate) fn duration(path: &Path) -> Result<Duration, TrimError> {
    {
        desktop::duration(path)
    }
}

/// Cuts `path` from `start` to `end`, writes a private file, and returns its path.
pub(crate) fn trim_file(
    path: &Path,
    name: &str,
    start: Duration,
    end: Duration,
) -> Result<PathBuf, TrimError> {
    let folder = super::paths::private_cache_dir("trims").ok_or(TrimError::NotWritten)?;
    let unique = folder.join(format!("{:016x}", rand::random::<u64>()));
    super::paths::create_private_dir(&unique).map_err(|_| TrimError::NotWritten)?;
    let out = unique.join(trimmed_name(name));
    let done = desktop::cut(path, &out, start, end);
    match done {
        Ok(()) => {
            set_private(&out);
            Ok(out)
        }
        Err(error) => {
            crate::logging::warn_err(
                "failed to clean up after failed trim",
                std::fs::remove_dir_all(&unique),
            );
            Err(error)
        }
    }
}

// Restricts the new file to its owner; `GStreamer` creates it with the umask.
fn set_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        crate::logging::warn_err(
            "failed to make trimmed file private",
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)),
        );
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;
    use gstreamer as gst;
    use gstreamer::prelude::*;

    fn tone(path: &Path, seconds: u32) {
        let buffers = seconds * 48_000 / 1024;
        let pipeline = gst::parse::launch(&format!(
            "audiotestsrc num-buffers={buffers} samplesperbuffer=1024 \
             ! audio/x-raw,rate=48000 ! audioconvert ! opusenc ! oggmux ! filesink location={}",
            path.display()
        ))
        .expect("the tone parses");
        pipeline.set_state(gst::State::Playing).expect("plays");
        let bus = pipeline.bus().expect("a bus");
        for message in bus.iter_timed(gst::ClockTime::from_seconds(20)) {
            if matches!(
                message.view(),
                gst::MessageView::Eos(_) | gst::MessageView::Error(_)
            ) {
                break;
            }
        }
        pipeline.set_state(gst::State::Null).expect("stops");
    }

    #[test]
    fn trim_cuts_range_into_private_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let _dirs = crate::test_support::isolate_user_dirs();
        if crate::test_support::skip_unless(available(), "Opus encoder for a trim") {
            return;
        }
        let dir = tempfile::tempdir().expect("a folder");
        let source = dir.path().join("talk.ogg");
        tone(&source, 3);
        let whole = duration(&source).expect("a length");
        assert!(whole > Duration::from_millis(2500), "{whole:?}");
        let out = trim_file(
            &source,
            "talk.mp3",
            Duration::from_millis(500),
            Duration::from_millis(1500),
        )
        .expect("a trim");
        assert!(out.ends_with("talk.ogg"), "{out:?}");
        let part = duration(&out).expect("a length");
        let gap = part.abs_diff(Duration::from_secs(1));
        assert!(gap < Duration::from_millis(150), "{part:?}");
        let mode = std::fs::metadata(&out)
            .expect("written")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn non_audio_file_refused() {
        if crate::test_support::skip_unless(available(), "Opus encoder for a trim") {
            return;
        }
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join("note.ogg");
        std::fs::write(&path, b"not a sound").expect("written");
        assert_eq!(duration(&path), Err(TrimError::Unreadable));
        assert!(trim_file(&path, "note.ogg", Duration::ZERO, Duration::from_secs(1)).is_err());
    }

    #[test]
    fn name_of_trim() {
        assert_eq!(trimmed_name("talk.mp3"), "talk.ogg");
        assert_eq!(trimmed_name(""), "sound.ogg");
    }

    #[test]
    fn long_name_cut_to_limit() {
        for stem in [
            "a".repeat(300),
            "\u{e9}".repeat(150),
            "\u{1f600}".repeat(80),
        ] {
            let name = trimmed_name(&format!("{stem}.mp3"));
            assert!(name.len() <= 255, "{} bytes", name.len());
            assert_eq!(
                name.rsplit_once('.').map(|(_, extension)| extension),
                Some("ogg")
            );
            assert!(stem.starts_with(name.trim_end_matches(".ogg")));
        }
    }
}
