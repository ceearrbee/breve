//! A session expiry closes the tabs. A voice message on a bar (stopped or recording) is
//! copied to the kept folder and restored when its conversation opens after Sign In Again.

use adw::subclass::prelude::*;
use glib::prelude::ObjectExt;

use super::phase::Phase;
use super::recorder::Recording;
use super::waveform::too_short;
use super::{delete_file, kept};
use crate::chat::ChatView;

thread_local! {
    // The view that shows each restored recording. A second tab of the room leaves it on the
    // first, so the recording can't go out twice.
    static SHOWN: std::cell::RefCell<std::collections::HashMap<String, glib::WeakRef<ChatView>>> =
        std::cell::RefCell::default();
}

pub(super) fn shown_elsewhere(key: &str, view: &ChatView) -> bool {
    SHOWN.with(|shown| {
        shown
            .borrow()
            .get(key)
            .and_then(glib::WeakRef::upgrade)
            .is_some_and(|other| {
                let voice = other.imp().voice.borrow();
                &other != view
                    && voice
                        .restored
                        .as_ref()
                        .is_some_and(|(shown, _)| shown == key)
            })
    })
}

pub(super) fn mark_shown(key: &str, view: &ChatView) {
    SHOWN.with_borrow_mut(|shown| {
        shown.retain(|_, view| view.upgrade().is_some());
        shown.insert(key.to_owned(), view.downgrade());
    });
}

impl ChatView {
    /// Keeps the bar's recording for its conversation: a live microphone stops and the finished
    /// file is kept, while a recording kept earlier and not yet restored stays. Returns the file
    /// the microphone still writes, which the expiry's sweep must spare.
    pub(crate) fn keep_recording_across_expiry(&self) -> Option<std::path::PathBuf> {
        // A voice message that waits for the live timeline is in the cache the sweep empties.
        self.keep_held_posts();
        let key = self.draft_key()?;
        let phase = self.imp().voice.borrow().phase;
        match phase {
            Phase::Ready => {
                self.keep_stopped_recording();
                None
            }
            Phase::Recording => {
                let recorder = self.imp().voice.borrow_mut().recorder.take();
                self.stop_tick();
                let recorder = recorder?;
                let file = recorder.path().to_owned();
                glib::spawn_future_local(async move {
                    keep_finished(&key, recorder.finish().await);
                });
                Some(file)
            }
            // The stop already runs and keeps the file when it ends.
            Phase::Finishing => {
                let mut voice = self.imp().voice.borrow_mut();
                voice.keep_as = Some(key);
                voice.finishing.clone()
            }
            Phase::Idle => None,
        }
    }
}

impl ChatView {
    /// Keeps a stopped bar recording for its conversation. A quit by a signal can't ask.
    /// A restored recording is already in the kept folder. A failed stash is logged there.
    pub(crate) fn keep_stopped_recording(&self) {
        let Some(key) = self.draft_key() else {
            return;
        };
        let voice = self.imp().voice.borrow();
        if voice.phase != Phase::Ready || voice.restored.is_some() {
            return;
        }
        if let Some(recording) = voice.kept.as_ref() {
            kept::stash(&key, recording);
        }
    }
}

/// Keeps a recording that finished after an expiry, after any kept earlier for `key`,
/// unless it is too short. The voice cache file goes once kept or too short.
pub(super) fn keep_finished(key: &str, finished: Result<Recording, String>) {
    let recording = match finished {
        Ok(recording) => recording,
        Err(error) => {
            tracing::warn!(%error, "voice recording stopped by expiry did not finish");
            return;
        }
    };
    if too_short(recording.length) || kept::stash(key, &recording) {
        delete_file(&recording);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use adw::subclass::prelude::*;

    use super::{keep_finished, kept, Phase, Recording};

    fn recording(dir: &std::path::Path, seconds: u64) -> Recording {
        let path = dir.join("live.ogg");
        std::fs::write(&path, b"live").expect("a write");
        Recording {
            path,
            length: Duration::from_secs(seconds),
            levels: vec![0.5],
        }
    }

    #[test]
    fn finished_recording_moves_to_kept_store() {
        let _cache = crate::test_support::isolate_user_dirs();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let live = recording(dir.path(), 4);
        let path = live.path.clone();
        keep_finished("!r:example.org", Ok(live));
        assert!(kept::has("!r:example.org"));
        assert!(!path.exists(), "no cache copy");
        let (_, back) = kept::take("!r:example.org").expect("kept");
        assert_eq!(std::fs::read(back.path).expect("audio"), b"live");
    }

    #[test]
    fn short_or_failed_recording_discarded() {
        let _cache = crate::test_support::isolate_user_dirs();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let short = recording(dir.path(), 0);
        let path = short.path.clone();
        keep_finished("!r:example.org", Ok(short));
        assert!(!kept::has("!r:example.org"));
        assert!(!path.exists());
        keep_finished(
            "!r:example.org",
            Err("the recording did not close".to_owned()),
        );
        assert!(!kept::has("!r:example.org"));
    }

    #[test]
    fn failed_stash_leaves_finished_file() {
        let _cache = crate::test_support::isolate_user_dirs();
        kept::clear();
        let dir = tempfile::tempdir().expect("a temporary directory");
        let live = recording(dir.path(), 4);
        let path = live.path.clone();
        keep_finished("!r:example.org", Ok(live));
        assert!(!kept::has("!r:example.org"));
        assert!(path.exists(), "the only copy went");
    }

    #[test]
    fn finished_recording_waits_behind_kept() {
        let _cache = crate::test_support::isolate_user_dirs();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let first = dir.path().join("first.ogg");
        std::fs::write(&first, b"first").expect("a write");
        let waiting = Recording {
            path: first,
            length: Duration::from_secs(3),
            levels: vec![],
        };
        assert!(kept::stash("!r:example.org", &waiting));
        let later = tempfile::tempdir().expect("a temporary directory");
        keep_finished("!r:example.org", Ok(recording(later.path(), 5)));
        let (file, back) = kept::take("!r:example.org").expect("kept");
        assert_eq!(std::fs::read(back.path).expect("audio"), b"first");
        kept::forget("!r:example.org", &file);
        let (_, back) = kept::take("!r:example.org").expect("the finished one waits");
        assert_eq!(std::fs::read(back.path).expect("audio"), b"live");
    }

    #[test]
    fn expiry_spares_file_while_stopping() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let view = crate::chat::ChatView::default();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!r:example.org");
        view.imp().room.replace(Some(room));
        let file = std::path::PathBuf::from("/cache/voice/live.ogg");
        {
            let mut voice = view.imp().voice.borrow_mut();
            voice.phase = Phase::Finishing;
            voice.finishing = Some(file.clone());
        }
        assert_eq!(
            view.keep_recording_across_expiry(),
            Some(file),
            "sweep spares live file"
        );
        assert_eq!(
            view.imp().voice.borrow().keep_as.as_deref(),
            Some("!r:example.org")
        );
    }

    #[test]
    fn held_voice_post_survives_expiry() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("take.ogg");
        std::fs::write(&path, b"opus").expect("a write");
        let view = crate::chat::ChatView::default();
        let post = crate::matrix::TimelineCommand::SendVoice {
            path,
            length: std::time::Duration::from_secs(3),
            waveform: vec![0.5],
            in_reply_to: None,
        };
        view.imp().focus.posts.borrow_mut().push(post);
        view.imp()
            .focus
            .posts_room
            .replace(Some("!r:example.org".to_owned()));
        assert_eq!(view.keep_recording_across_expiry(), None);
        let (_, back) = kept::take("!r:example.org").expect("the held voice message is kept");
        assert_eq!(std::fs::read(&back.path).expect("audio"), b"opus");
    }

    #[test]
    fn deleting_restored_recording_removes_copy() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let view = crate::chat::ChatView::default();
        view.hold_test_recording_file("!r:example.org", &dir.path().join("take.ogg"));
        std::fs::write(dir.path().join("take.ogg"), b"opus").expect("a write");
        view.keep_recording_across_expiry();
        let back = crate::chat::ChatView::default();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_room_id("!r:example.org");
        back.imp().room.replace(Some(room));
        back.restore_kept_recording();
        assert!(back.has_recording());
        back.delete_recording();
        assert!(!kept::has("!r:example.org"), "deleted recording stays gone");
    }
}
