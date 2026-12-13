use gtk::prelude::*;
use gtk::subclass::prelude::ObjectSubclassIsExt;

use super::AudioStream;

fn silence(dir: &std::path::Path, millis: u32) -> std::path::PathBuf {
    let samples = 8 * millis;
    let data = samples * 2;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for field in [16u32, 1 | (1 << 16), 8000, 16_000, 2 | (16 << 16)] {
        wav.extend_from_slice(&field.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 0);
    let path = dir.join("silence.wav");
    std::fs::write(&path, wav).expect("wav written");
    path
}

#[test]
fn stream_double_rate_ends() {
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("tempdir");
    let stream = AudioStream::for_filename(silence(dir.path(), 300));
    crate::test_support::pump_until(|| stream.is_prepared() || stream.error().is_some());
    if let Some(error) = stream.error() {
        // A host with no sound server has no audio sink to preroll.
        eprintln!("SKIPPED: no audio sink: {error}");
        return;
    }
    assert!(stream.is_prepared());
    assert!(
        (250_000..=350_000).contains(&stream.duration()),
        "{}",
        stream.duration()
    );
    stream.set_rate(2.0);
    stream.play();
    assert!(crate::test_support::pump_until(|| stream.is_ended()));
    assert!(stream.error().is_none());
    stream.shutdown();
}

#[test]
fn broken_file_stops_pipeline() {
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("broken.wav");
    std::fs::write(&path, b"RIFF not a wave file at all").expect("written");
    let stream = AudioStream::for_filename(&path);
    stream.play();
    assert!(crate::test_support::pump_until(|| stream.error().is_some()));
    crate::test_support::pump_until(|| false);
    assert_eq!(
        stream.imp().pipeline_state(),
        Some(gstreamer::State::Null),
        "pipeline stays Null"
    );
    stream.shutdown();
}
