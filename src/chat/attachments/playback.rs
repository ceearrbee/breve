//! Paused player preview of a video or sound in the confirm dialog, or why it can't play.

use super::staged::{Source, Staged};
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CannotPlay {
    NoDecoder,
    /// Damaged, or not media that `GStreamer` reads.
    Unreadable,
}

impl CannotPlay {
    /// `GStreamer` raises no error for a video track without a decoder; `None` means that.
    pub(super) fn of(error: Option<&str>) -> Self {
        let Some(error) = error else {
            return Self::NoDecoder;
        };
        let error = error.to_ascii_lowercase();
        if ["plug-in", "plugin", "codec", "decoder", "missing"]
            .iter()
            .any(|word| error.contains(word))
        {
            Self::NoDecoder
        } else {
            Self::Unreadable
        }
    }

    pub(super) fn sentence(self, mime: &str) -> String {
        match self {
            Self::NoDecoder => gettextrs::gettext(
                "This computer can't play this file ({mime}) because it has no decoder for it. You can still send it. People in the room can play it if they have a decoder.",
            ),
            Self::Unreadable => gettextrs::gettext(
                "Breve can't read this file ({mime}). It may be damaged. You can still send it.",
            ),
        }
        .replace("{mime}", mime)
    }
}

pub(super) fn plays(file: &Staged) -> bool {
    matches!(file.source, Source::File(_))
        && (file.mime.starts_with("video/") || file.mime.starts_with("audio/"))
}

pub(super) fn preview(file: &Staged, bounds: (i32, i32)) -> Option<gtk::Box> {
    let Source::File(path) = &file.source else {
        return None;
    };
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let player = crate::player::Player::default();
    player.set_bounds(Some(bounds));
    player.set_halign(gtk::Align::Center);
    let reason = gtk::Label::new(None);
    reason.set_wrap(true);
    reason.set_max_width_chars(48);
    reason.set_justify(gtk::Justification::Center);
    reason.add_css_class("dimmed");
    reason.set_visible(false);
    let mime = file.mime.clone();
    player.connect_no_frame(weak!(reason, move |player| {
        let error = player
            .stream()
            .and_then(|stream| stream.error())
            .map(|error| error.message().to_owned());
        if let Some(error) = &error {
            tracing::debug!(%error, "file in confirm dialog can't be played");
        }
        reason.set_label(&CannotPlay::of(error.as_deref()).sentence(&mime));
        reason.set_visible(true);
        crate::support::announce::announce(
            &reason,
            &reason.label(),
            gtk::AccessibleAnnouncementPriority::Medium,
        );
    }));
    player.set_file(Some(&gio::File::for_path(path)));
    column.append(&player);
    column.append(&reason);
    Some(column)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged(mime: &str, source: Source) -> Staged {
        Staged {
            source,
            mime: mime.to_owned(),
            name: "clip".to_owned(),
            size: 10,
        }
    }

    fn local(mime: &str) -> Staged {
        staged(mime, Source::File("/tmp/clip".into()))
    }

    #[test]
    fn reason_follows_error_of_stream() {
        let missing = "Your GStreamer installation is missing a plug-in.";
        assert_eq!(CannotPlay::of(Some(missing)), CannotPlay::NoDecoder);
        assert_eq!(
            CannotPlay::of(Some("No decoder available for type 'video/x-h265'")),
            CannotPlay::NoDecoder
        );
        assert_eq!(
            CannotPlay::of(Some("Could not demultiplex stream.")),
            CannotPlay::Unreadable
        );
        assert_eq!(CannotPlay::of(None), CannotPlay::NoDecoder);
    }

    #[test]
    fn sentence_names_type() {
        let words = CannotPlay::NoDecoder.sentence("video/mp4");
        assert!(words.contains("video/mp4") && !words.contains("{mime}"));
        assert!(CannotPlay::Unreadable
            .sentence("audio/ogg")
            .contains("audio/ogg"));
    }

    #[test]
    fn only_local_media_plays() {
        assert!(plays(&local("video/mp4")));
        assert!(plays(&local("audio/ogg")));
        assert!(!plays(&local("image/png")));
        assert!(!plays(&local("application/pdf")));
    }

    #[test]
    fn video_preview_paused_when_hidden() {
        skip_without_gtk!();
        let column = preview(&local("video/mp4"), (320, 220)).expect("a preview");
        let player = column
            .first_child()
            .and_downcast::<crate::player::Player>()
            .expect("the player");
        assert!(player.stream().is_some_and(|stream| !stream.is_playing()));
        let reason = column
            .last_child()
            .and_downcast::<gtk::Label>()
            .expect("the line");
        assert!(!reason.is_visible());
    }
}
