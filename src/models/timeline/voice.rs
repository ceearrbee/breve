use std::time::Duration;

use gtk::subclass::prelude::*;
use matrix_sdk::ruma::events::room::message::{
    AudioMessageEventContent, MessageType, UnstableAmplitude,
};

/// The waveform of an audio message (each height in 0..1) and its length.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct VoiceShape {
    pub(crate) heights: Vec<f32>,
    pub(crate) length: Option<Duration>,
}

impl super::TimelineItemObject {
    pub(crate) fn voice_shape(&self) -> Option<VoiceShape> {
        let item = self.imp().item.borrow();
        let message = item.as_ref()?.as_event()?.content().as_message()?;
        let MessageType::Audio(content) = message.msgtype() else {
            return None;
        };
        voice_shape(content)
    }
}

/// Audio with no waveform returns `None` and plays with the plain controls.
pub(crate) fn voice_shape(content: &AudioMessageEventContent) -> Option<VoiceShape> {
    let audio = content.audio.as_ref()?;
    if audio.waveform.is_empty() {
        return None;
    }
    let heights = audio
        .waveform
        .iter()
        .map(|amplitude| height(u64::from(amplitude.get())))
        .collect();
    let declared = (!audio.duration.is_zero()).then_some(audio.duration);
    let length = declared.or_else(|| content.info.as_ref()?.duration);
    Some(VoiceShape { heights, length })
}

// Amplitudes above the maximum clamp to full height.
fn height(amplitude: u64) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "at most 1024")]
    let unit =
        amplitude.min(u64::from(UnstableAmplitude::MAX)) as f32 / f32::from(UnstableAmplitude::MAX);
    unit
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use matrix_sdk::ruma::events::room::message::AudioMessageEventContent;
    use serde_json::json;

    use super::{voice_shape, VoiceShape};

    fn content(value: serde_json::Value) -> AudioMessageEventContent {
        serde_json::from_value(value).expect("an audio message")
    }

    fn element_voice(waveform: &serde_json::Value, duration: u64) -> serde_json::Value {
        json!({
            "msgtype": "m.audio",
            "body": "Voice message",
            "url": "mxc://example.org/voice",
            "info": { "mimetype": "audio/ogg", "size": 4096, "duration": 9000 },
            "org.matrix.msc1767.audio": { "duration": duration, "waveform": waveform },
            "org.matrix.msc3245.voice": {},
        })
    }

    #[test]
    fn voice_message_has_waveform_length() {
        let shape = voice_shape(&content(element_voice(&json!([0, 256, 1024]), 3000)));
        assert_eq!(
            shape,
            Some(VoiceShape {
                heights: vec![0.0, 0.25, 1.0],
                length: Some(Duration::from_secs(3)),
            })
        );
    }

    #[test]
    fn height_above_maximum_is_full() {
        let shape = voice_shape(&content(element_voice(&json!([4096, 2048]), 3000)));
        assert_eq!(shape.expect("a shape").heights, [1.0, 1.0]);
    }

    #[test]
    fn zero_duration_uses_file_length() {
        let shape = voice_shape(&content(element_voice(&json!([512]), 0)));
        assert_eq!(shape.expect("a shape").length, Some(Duration::from_secs(9)));
    }

    #[test]
    fn audio_without_waveform_no_shape() {
        assert_eq!(voice_shape(&content(element_voice(&json!([]), 3000))), None);
        let plain = json!({
            "msgtype": "m.audio",
            "body": "song.ogg",
            "url": "mxc://example.org/song",
        });
        assert_eq!(voice_shape(&content(plain)), None);
    }

    #[test]
    fn no_duration_gives_no_length() {
        let bare = json!({
            "msgtype": "m.audio",
            "body": "Voice message",
            "url": "mxc://example.org/voice",
            "org.matrix.msc1767.audio": { "duration": 0, "waveform": [1, 2] },
        });
        assert_eq!(voice_shape(&content(bare)).expect("a shape").length, None);
    }
}
