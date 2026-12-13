//! A voice message the send queue refused stays in the voice cache. It returns to the kept
//! folder and, while its conversation shows an empty bar, to the bar for Send or Delete.

use adw::subclass::prelude::*;

use super::phase::Phase;
use super::recorder::Recording;
use super::{delete_file, kept};
use crate::chat::ChatView;

thread_local! {
    // Recordings handed to the send queue with their conversation, oldest first. The queue
    // deletes the file of each one it took, so a file still there failed or is in flight.
    static SENDING: std::cell::RefCell<Vec<(String, Recording)>> = std::cell::RefCell::default();
}

impl ChatView {
    pub(super) fn note_voice_sending(&self, recording: Recording) {
        let Some(key) = self.draft_key() else {
            return;
        };
        SENDING.with_borrow_mut(|sending| {
            sending.retain(|(_, recording)| recording.path.exists());
            sending.push((key, recording));
        });
    }

    /// The send queue refused a voice message. A sent one's file is gone, so the oldest
    /// recording of this conversation whose file still exists failed.
    pub(in crate::chat) fn voice_send_failed(&self) {
        let Some(here) = self.draft_key() else {
            return;
        };
        let failed = SENDING.with_borrow_mut(|sending| {
            sending.retain(|(_, recording)| recording.path.exists());
            let at = sending.iter().position(|(key, _)| *key == here)?;
            Some(sending.remove(at))
        });
        let Some((key, recording)) = failed else {
            return;
        };
        let stashed = kept::stash(&key, &recording);
        let idle = self.imp().voice.borrow().phase == Phase::Idle;
        let here = idle && self.draft_key().as_deref() == Some(key.as_str());
        match (stashed, here) {
            (true, _) => {
                delete_file(&recording);
                if here {
                    self.restore_kept_recording();
                }
            }
            // The recording wasn't kept, so the bar holds the only copy, which a quit would sweep.
            (false, true) => self.show_on_bar(recording),
            (false, false) => tracing::warn!("refused voice message not kept"),
        }
    }
}

/// Keeps each voice message whose send no view settled, before a quit or an expiry sweeps the
/// voice cache.
pub(crate) fn keep_unsettled_sends() {
    for (key, recording) in SENDING.take() {
        if recording.path.exists() && kept::stash(&key, &recording) {
            delete_file(&recording);
        }
    }
}

/// On sign-out, the voice cache sweep deletes the files.
pub(crate) fn forget_unsettled_sends() {
    SENDING.take();
}

#[cfg(test)]
pub(super) fn sending_count() -> usize {
    SENDING.with_borrow(Vec::len)
}

#[cfg(test)]
mod tests {
    use adw::subclass::prelude::*;

    use super::{kept, Phase, Recording};

    fn view_of(room_id: &str) -> crate::chat::ChatView {
        let view = crate::chat::ChatView::default();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id(room_id);
        view.imp().room.replace(Some(room));
        view
    }

    fn file(dir: &std::path::Path, name: &str, bytes: &[u8]) -> Recording {
        let path = dir.join(name);
        std::fs::write(&path, bytes).expect("a write");
        Recording {
            path,
            length: std::time::Duration::from_secs(3),
            levels: vec![0.5],
        }
    }

    #[test]
    fn refused_voice_comes_back_kept() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let view = view_of("!r:example.org");
        let sent = file(dir.path(), "a.ogg", b"opus");
        let path = sent.path.clone();
        view.note_voice_sending(sent);
        view.voice_send_failed();
        assert!(kept::has("!r:example.org"), "only copy kept");
        assert!(!path.exists(), "no second cache copy");
        let voice = view.imp().voice.borrow();
        assert_eq!(voice.phase, Phase::Ready);
        let back = voice.kept.as_ref().expect("on the bar");
        assert_eq!(std::fs::read(&back.path).expect("audio"), b"opus");
    }

    #[test]
    fn unsettled_send_kept_at_quit() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let view = view_of("!r:example.org");
        let sent = file(dir.path(), "sent.ogg", b"sent");
        let sent_path = sent.path.clone();
        view.note_voice_sending(sent);
        view.note_voice_sending(file(dir.path(), "lost.ogg", b"lost"));
        std::fs::remove_file(sent_path).expect("the queue took it");
        drop(view);
        super::keep_unsettled_sends();
        let (file, back) = kept::take("!r:example.org").expect("kept");
        assert_eq!(std::fs::read(back.path).expect("audio"), b"lost");
        kept::forget("!r:example.org", &file);
        assert!(!kept::has("!r:example.org"), "only the unsent one");
    }

    #[test]
    fn oldest_unsent_file_failed() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let view = view_of("!r:example.org");
        let sent = file(dir.path(), "sent.ogg", b"sent");
        let sent_path = sent.path.clone();
        view.note_voice_sending(sent);
        view.note_voice_sending(file(dir.path(), "failed.ogg", b"failed"));
        std::fs::remove_file(sent_path).expect("the queue took it");
        view.voice_send_failed();
        let (_, back) = kept::take("!r:example.org").expect("kept");
        assert_eq!(std::fs::read(back.path).expect("audio"), b"failed");
        assert_eq!(super::sending_count(), 0);
    }

    #[test]
    fn failure_spares_new_recording() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let view = view_of("!r:example.org");
        view.note_voice_sending(file(dir.path(), "a.ogg", b"old"));
        view.hold_test_recording_file("!r:example.org", &dir.path().join("b.ogg"));
        view.voice_send_failed();
        assert!(kept::has("!r:example.org"));
        let voice = view.imp().voice.borrow();
        let on_bar = voice.kept.as_ref().expect("the new one stays");
        assert_eq!(on_bar.path, dir.path().join("b.ogg"));
    }

    #[test]
    fn unkeepable_refused_recording_comes_back() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::clear();
        let dir = tempfile::tempdir().expect("a temporary directory");
        let view = view_of("!r:example.org");
        let sent = file(dir.path(), "a.ogg", b"opus");
        let path = sent.path.clone();
        view.note_voice_sending(sent);
        view.voice_send_failed();
        let voice = view.imp().voice.borrow();
        assert_eq!(voice.phase, Phase::Ready, "phase stays Ready");
        assert_eq!(voice.kept.as_ref().map(|kept| &kept.path), Some(&path));
        assert!(path.exists());
    }

    #[test]
    fn failure_after_switch_retains_recording() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let view = view_of("!a:example.org");
        view.note_voice_sending(file(dir.path(), "a.ogg", b"a"));
        view.reset_view(false);
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!b:example.org");
        view.imp().room.replace(Some(room));
        view.note_voice_sending(file(dir.path(), "b.ogg", b"b"));
        view.voice_send_failed();
        let (_, back) = kept::take("!b:example.org").expect("kept for this conversation");
        assert_eq!(std::fs::read(back.path).expect("audio"), b"b");
    }
}
