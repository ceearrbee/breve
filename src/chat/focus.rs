//! Timeline view opened at an unloaded message (search result, pin, quote), fetched from the
//! homeserver. It isn't live and sends no receipts. Go to Newest or a new message goes live again.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::place::Place;
use super::ChatView;
use crate::matrix::TimelineCommand;

const NEWER_THRESHOLD: f64 = 200.0;

fn needs_newer(value: f64, upper: f64, page_size: f64) -> bool {
    upper - (value + page_size) < NEWER_THRESHOLD
}

impl ChatView {
    pub(super) fn is_focused(&self) -> bool {
        self.imp().focus.is_open()
    }

    pub(super) fn receipts_held(&self) -> bool {
        self.imp().read.hold_receipts.get() || self.is_focused()
    }

    pub(super) fn can_focus(&self) -> bool {
        let imp = self.imp();
        !imp.is_thread.get()
            && imp
                .room
                .borrow()
                .as_ref()
                .is_some_and(|room| room.room().is_some())
    }

    /// Keeps the current timeline until the view is ready. A failure leaves it and says why.
    pub(super) fn open_focused(&self, event_id: &str) {
        let Some(sdk_room) = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .and_then(crate::models::RoomObject::room)
        else {
            return;
        };
        let Ok(target) = matrix_sdk::ruma::OwnedEventId::try_from(event_id) else {
            self.end_trip_to(event_id);
            return;
        };
        // A second request for the message that's loading gets its own open, and the first
        // answer still applies.
        self.imp()
            .focus
            .stamp
            .set(crate::support::generation::latest_open());
        let Some(ticket) = self.imp().focus.start(event_id) else {
            return;
        };
        let weak = self.downgrade();
        let id = event_id.to_owned();
        glib::spawn_future_local(async move {
            let opened = crate::support::runtime::spawn_tokio_try(crate::matrix::open_at_event(
                sdk_room, target,
            ))
            .await;
            let Some(view) = weak.upgrade() else {
                return;
            };
            if !view.imp().focus.finish_request(ticket)
                || !crate::support::generation::is_latest_open(view.imp().focus.stamp.get())
            {
                return;
            }
            match opened {
                Ok((diffs, command, status)) => view.adopt_focused(&id, diffs, command, status),
                Err(error) => {
                    tracing::warn!(%error, "failed to open message view");
                    let reason = crate::domain::error_text::of_error(&error);
                    view.toast(&crate::domain::jump_route::focus_failure(reason));
                    view.end_trip_to(&id);
                }
            }
        });
    }

    // Keeps the pending jump to the message, and saves the live scroll position for Back to
    // Where You Were.
    fn adopt_focused(
        &self,
        event_id: &str,
        diffs: crate::matrix::TimelineDiffReceiver,
        command: crate::matrix::CommandSender,
        status: crate::matrix::TimelineStatusReceiver,
    ) {
        let imp = self.imp();
        self.save_place();
        let trip = imp.scroll.return_trip.take();
        self.drop_log();
        imp.scroll.return_trip.replace(trip);
        imp.focus.target.replace(Some(event_id.to_owned()));
        imp.scroll.stick_bottom.set(false);
        imp.read.pending_restore.set(false);
        imp.read.pending_place.replace(None);
        self.pump_opened(diffs, command, status, Some(event_id.to_owned()));
        self.show_return_pills();
    }

    /// `None` goes to the newest message. Returns `false` if the view is already live.
    pub(super) fn leave_focus(&self, place: Option<Place>) -> bool {
        if !self.is_focused() {
            return false;
        }
        let Some(room) = self.imp().room.borrow().clone() else {
            return false;
        };
        if let Some(place) = place {
            super::place::remember(&room.room_id(), place);
        } else {
            super::place::remember(&room.room_id(), Place::Bottom);
            self.imp().focus.force_bottom.set(true);
        }
        // Opening the room from a message view doesn't save a scroll position, and its reset
        // clears the focus.
        self.open(&room);
        true
    }

    pub(super) fn forget_focus(&self) {
        self.imp().focus.forget();
    }

    pub(super) fn take_force_bottom(&self) -> bool {
        self.imp().focus.force_bottom.replace(false)
    }

    /// Holds a post from a message view until the live timeline opens. The switch happens after
    /// this main-loop turn, so every file in a batch waits. Returns other commands unchanged.
    pub(super) fn hold_post(&self, command: TimelineCommand) -> Option<TimelineCommand> {
        if !command.posts_message() || !self.is_focused() {
            return Some(command);
        }
        let imp = self.imp();
        let room = imp
            .room
            .borrow()
            .as_ref()
            .map(crate::models::RoomObject::room_id);
        if imp.focus.hold(command, room) {
            glib::idle_add_local_once(weak!(self as view, move || {
                view.leave_focus(None);
            }));
        }
        None
    }

    /// Sends the held posts to the live timeline once it opens. If it can't take them (the view
    /// left the room, became a thread, or closed), the text goes to that room's draft.
    pub(super) fn flush_posts(&self) {
        let imp = self.imp();
        if imp.focus.posts.borrow().is_empty() {
            return;
        }
        let here = imp
            .room
            .borrow()
            .as_ref()
            .map(crate::models::RoomObject::room_id);
        let room = imp.focus.posts_room.borrow().clone();
        let elsewhere = room.is_some() && room != here;
        if elsewhere || imp.is_thread.get() || !self.timeline_open() {
            self.keep_held_posts();
            self.restore_kept_recording_soon();
            return;
        }
        for post in imp.focus.take_posts().0 {
            self.send_command(post);
        }
    }

    /// Saves held text to the room's draft and a held voice message as the kept recording.
    /// Files and polls can't be saved, so the toast asks the user to send them again.
    pub(super) fn keep_held_posts(&self) {
        let imp = self.imp();
        let (posts, room) = imp.focus.take_posts();
        let room = room.or_else(|| {
            imp.room
                .borrow()
                .as_ref()
                .map(crate::models::RoomObject::room_id)
        });
        let voice_kept = keep_held_recordings(room.as_deref(), &posts);
        let Some(room) = room.filter(|_| !posts.is_empty()) else {
            return;
        };
        tracing::warn!(posts = posts.len(), "posts from message view not sent");
        let lost = posts
            .iter()
            .filter(|post| is_lost(post))
            .count()
            .saturating_sub(voice_kept);
        let kept = keep_as_draft(&room, &posts);
        // The room's composer would overwrite the draft at the next key press, and ending
        // an edit restores the text from before it.
        if kept == Kept::Draft && self.draft_key().as_deref() == Some(room.as_str()) {
            self.show_saved_draft(&room);
        }
        let mut words = held_posts_notice(kept, lost);
        if voice_kept > 0 {
            words.push(gettextrs::ngettext(
                "The voice message wasn't sent and is saved in the conversation.",
                "The voice messages weren't sent and are saved in the conversation.",
                u32::try_from(voice_kept).unwrap_or(u32::MAX),
            ));
        }
        if !words.is_empty() {
            self.toast(&words.join(" "));
        }
    }

    pub(super) fn request_newer_if_needed(&self) {
        let imp = self.imp();
        if !self.is_focused() || imp.focus.at_end.get() {
            return;
        }
        let adj = imp.scrolled.vadjustment();
        if needs_newer(adj.value(), adj.upper(), adj.page_size()) {
            self.send_command(TimelineCommand::PaginateForward);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Draft,
    // The store refused the draft, after a sign-out.
    Refused,
    NoText,
}

fn held_posts_notice(kept: Kept, lost: usize) -> Vec<String> {
    let mut words = Vec::new();
    match kept {
        Kept::Draft => words.push(gettextrs::gettext(
            "The message wasn't sent. Its text is saved as a draft in the conversation.",
        )),
        Kept::Refused => words.push(gettextrs::gettext(
            "The message wasn't sent, and its text couldn't be saved.",
        )),
        Kept::NoText => {}
    }
    if lost > 0 {
        words.push(gettextrs::gettext(
            "A file, voice message, sticker, poll, or location wasn't sent. Send it again.",
        ));
    }
    words
}

// Keeps each held voice message as a kept recording of `room`, in order. The conversation
// opens with them stopped. Returns how many were kept. A kept file is deleted, and one that
// wasn't kept waits in the voice cache for the sweep at quit.
fn keep_held_recordings(room: Option<&str>, posts: &[TimelineCommand]) -> usize {
    let Some(room) = room else {
        return 0;
    };
    let key = super::drafts::key(room, None);
    let voice = posts.iter().filter_map(|post| match post {
        TimelineCommand::SendVoice {
            path,
            length,
            waveform,
            ..
        } => Some(super::voice::recorder::Recording {
            path: path.clone(),
            length: *length,
            levels: waveform.clone(),
        }),
        _ => None,
    });
    voice
        .filter(|recording| {
            let saved = super::voice::kept::stash(&key, recording);
            if saved {
                // The kept copy is private, and the cache file would only wait for the sweep.
                crate::logging::warn_err(
                    "failed to delete held voice recording",
                    crate::support::files::remove_if_present(&recording.path),
                );
            }
            saved
        })
        .count()
}

fn keep_as_draft(room: &str, posts: &[TimelineCommand]) -> Kept {
    let texts: Vec<String> = posts.iter().filter_map(draft_text).collect();
    if texts.is_empty() {
        return Kept::NoText;
    }
    let mut draft = super::drafts::get(room);
    for text in texts {
        if !draft.is_empty() {
            draft.push_str("\n\n");
        }
        draft.push_str(&text);
    }
    if super::drafts::set_and_share(room, &draft) {
        Kept::Draft
    } else {
        Kept::Refused
    }
}

// A post with no composer text form, such as a file or a poll, is lost if it can't be sent.
fn is_lost(command: &TimelineCommand) -> bool {
    use TimelineCommand as C;
    command.posts_message()
        && !matches!(
            command,
            C::Send(_) | C::SendPlain(_) | C::Emote(_) | C::SendHtml { .. } | C::Reply(..)
        )
}

fn draft_text(command: &TimelineCommand) -> Option<String> {
    use crate::matrix::ReplyBody;
    let text = match command {
        TimelineCommand::Send(text) | TimelineCommand::SendPlain(text) => text.clone(),
        TimelineCommand::Emote(text) => format!("/me {text}"),
        TimelineCommand::SendHtml { plain, emote, .. } => emote_text(plain, *emote),
        TimelineCommand::Reply(_, body, _) => match body {
            ReplyBody::Markdown(text) | ReplyBody::Plain(text) => text.clone(),
            ReplyBody::Emote(text) => format!("/me {text}"),
            ReplyBody::Html { plain, emote, .. } => emote_text(plain, *emote),
        },
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(text)
}

fn emote_text(plain: &str, emote: bool) -> String {
    if emote {
        format!("/me {plain}")
    } else {
        plain.to_owned()
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn view_pages_forward_near_end() {
        assert!(!needs_newer(0.0, 1000.0, 400.0));
        assert!(!needs_newer(300.0, 1000.0, 400.0));
        assert!(needs_newer(600.0, 1000.0, 400.0));
        assert!(needs_newer(550.0, 1000.0, 400.0));
        assert!(needs_newer(0.0, 300.0, 400.0));
    }

    #[test]
    fn message_view_receipts_and_newest() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        assert!(!view.is_focused());
        assert!(!view.receipts_held());
        view.imp()
            .focus
            .target
            .replace(Some("$found:example.org".to_owned()));
        assert!(view.is_focused());
        assert!(view.receipts_held(), "no receipt");
        view.show_return_pills();
        assert!(view.imp().return_newest.is_visible());
        assert!(view.imp().return_revealer.reveals_child());
    }

    #[test]
    fn thread_or_closed_cannot_focus() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        assert!(!view.can_focus(), "no room");
        view.imp().is_thread.set(true);
        assert!(!view.can_focus());
    }

    // The second file of a batch must not find the timeline closed, and no post goes to
    // a view that can be a thread.
    #[test]
    fn posts_wait_for_live_log() {
        skip_without_gtk!();
        let (view, mut rx) = crate::chat::tests::view_with_command();
        view.imp()
            .focus
            .target
            .replace(Some("$found:example.org".to_owned()));
        view.send_command(TimelineCommand::Send("one".to_owned()));
        view.send_command(TimelineCommand::Send("two".to_owned()));
        assert!(rx.try_recv().is_err(), "no post to view");
        assert_eq!(view.imp().focus.posts.borrow().len(), 2);
        view.send_command(TimelineCommand::Paginate);
        assert!(matches!(rx.try_recv(), Ok(TimelineCommand::Paginate)));
        let (live, mut live_rx) = tokio::sync::mpsc::unbounded_channel();
        view.imp().focus.target.replace(None);
        view.imp().command.replace(Some(live));
        view.flush_posts();
        assert!(matches!(live_rx.try_recv(), Ok(TimelineCommand::Send(text)) if text == "one"));
        assert!(matches!(live_rx.try_recv(), Ok(TimelineCommand::Send(text)) if text == "two"));
        assert!(view.imp().focus.posts.borrow().is_empty());
    }

    #[test]
    fn left_room_post_becomes_draft() {
        skip_without_gtk!();
        let (view, _rx) = crate::chat::tests::view_with_command();
        let room = "!left:example.org";
        crate::chat::drafts::set(room, "older words");
        view.imp().focus.posts.replace(vec![
            TimelineCommand::Send("hello".to_owned()),
            TimelineCommand::Emote("waves".to_owned()),
        ]);
        view.imp().focus.posts_room.replace(Some(room.to_owned()));
        view.flush_posts();
        assert_eq!(
            crate::chat::drafts::get(room),
            "older words\n\nhello\n\n/me waves"
        );
        assert!(view.imp().focus.posts.borrow().is_empty());
    }

    // The other views of the room mirror the draft only on `DraftChanged`.
    #[test]
    fn kept_post_notifies_other_views() {
        skip_without_gtk!();
        let (_app, _owner, heard) = crate::chat::tests::count_draft_changes();
        let room = "!told:example.org";
        assert_eq!(
            super::keep_as_draft(room, &[TimelineCommand::Send("hi".to_owned())]),
            super::Kept::Draft
        );
        assert_eq!(heard.get(), 1);
        crate::chat::drafts::set(room, "");
    }

    #[test]
    fn refused_draft_warns_unsent() {
        let refused = super::held_posts_notice(super::Kept::Refused, 0);
        assert_eq!(refused.len(), 1);
        assert!(refused[0].contains("couldn't be saved"), "{refused:?}");
        assert!(super::held_posts_notice(super::Kept::NoText, 0).is_empty());
        assert_eq!(super::held_posts_notice(super::Kept::NoText, 2).len(), 1);
    }

    fn hold_for(view: &crate::chat::ChatView, room: &str, text: &str) {
        let shown: crate::models::RoomObject = glib::Object::new();
        shown.set_room_id(room);
        view.imp().room.replace(Some(shown));
        view.imp()
            .focus
            .posts
            .replace(vec![TimelineCommand::Send(text.to_owned())]);
        view.imp().focus.posts_room.replace(Some(room.to_owned()));
    }

    #[test]
    fn held_post_skips_thread() {
        skip_without_gtk!();
        let (view, mut rx) = crate::chat::tests::view_with_command();
        view.imp().is_thread.set(true);
        hold_for(&view, "!thread:example.org", "for the room");
        view.flush_posts();
        assert!(rx.try_recv().is_err(), "no post to thread");
        assert_eq!(
            crate::chat::drafts::get("!thread:example.org"),
            "for the room"
        );
    }

    #[test]
    fn closed_timeline_post_becomes_draft() {
        skip_without_gtk!();
        let (view, rx) = crate::chat::tests::view_with_command();
        drop(rx);
        hold_for(&view, "!closed:example.org", "kept");
        view.flush_posts();
        assert_eq!(crate::chat::drafts::get("!closed:example.org"), "kept");
    }

    #[test]
    fn closing_tab_saves_held_post() {
        skip_without_gtk!();
        let (view, _rx) = crate::chat::tests::view_with_command();
        hold_for(&view, "!closing:example.org", "kept at close");
        view.shutdown();
        assert_eq!(
            crate::chat::drafts::get("!closing:example.org"),
            "kept at close"
        );
        assert!(view.imp().focus.posts.borrow().is_empty());
    }

    #[test]
    fn room_composer_shows_kept_text() {
        skip_without_gtk!();
        let (view, rx) = crate::chat::tests::view_with_command();
        drop(rx);
        view.imp().composer.save_drafts.set(true);
        hold_for(&view, "!shown:example.org", "back in the field");
        view.flush_posts();
        assert_eq!(view.composer_text(), "back in the field");
        view.set_composer_text("back in the field!");
        assert_eq!(
            crate::chat::drafts::get("!shown:example.org"),
            "back in the field!"
        );
    }

    #[test]
    fn kept_text_never_replaces_edit() {
        skip_without_gtk!();
        let (view, rx) = crate::chat::tests::view_with_command();
        drop(rx);
        view.imp().composer.save_drafts.set(true);
        view.set_composer_text("the edit");
        view.imp().composer.editing.replace(Some(
            matrix_sdk_ui::timeline::TimelineEventItemId::EventId(
                "$edited:example.org".try_into().unwrap(),
            ),
        ));
        hold_for(&view, "!editing:example.org", "held words");
        view.flush_posts();
        assert_eq!(view.composer_text(), "the edit");
        assert_eq!(
            crate::chat::drafts::get("!editing:example.org"),
            "held words"
        );
        view.end_edit();
        assert_eq!(view.composer_text(), "held words", "text kept");
    }

    fn voice_post(path: &std::path::Path) -> TimelineCommand {
        TimelineCommand::SendVoice {
            path: path.to_owned(),
            length: std::time::Duration::from_secs(3),
            waveform: Vec::new(),
            in_reply_to: None,
        }
    }

    #[test]
    fn held_voice_kept_for_room() {
        let _cache = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        crate::chat::voice::kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("take.ogg");
        std::fs::write(&path, b"ogg").expect("a write");
        let (view, rx) = crate::chat::tests::view_with_command();
        drop(rx);
        hold_for(&view, "!voice:example.org", "text");
        view.imp().focus.posts.borrow_mut().push(voice_post(&path));
        view.flush_posts();
        assert!(!path.exists(), "the cache file stayed");
        assert!(crate::chat::voice::kept::has("!voice:example.org"));
        let (_, back) = crate::chat::voice::kept::take("!voice:example.org").expect("kept");
        assert_eq!(std::fs::read(&back.path).expect("audio"), b"ogg");
        assert_eq!(back.length, std::time::Duration::from_secs(3));
        assert_eq!(crate::chat::drafts::get("!voice:example.org"), "text");
        assert!(view.imp().focus.posts.borrow().is_empty());
    }

    #[test]
    fn sessionless_voice_left_for_sweep() {
        let _cache = crate::test_support::isolate_user_dirs();
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("take.ogg");
        std::fs::write(&path, b"ogg").expect("a write");
        crate::chat::voice::kept::clear();
        assert_eq!(
            keep_held_recordings(Some("!r:example.org"), &[voice_post(&path)]),
            0
        );
        assert!(path.exists(), "unkept recording");
        assert!(!crate::chat::voice::kept::has("!r:example.org"));
    }

    #[test]
    fn held_voices_kept_in_order() {
        let _cache = crate::test_support::isolate_user_dirs();
        crate::chat::voice::kept::begin_session("@me:example.org");
        let dir = tempfile::tempdir().expect("a temporary directory");
        let room = "!r:example.org";
        let paths: Vec<_> = ["a", "b", "c"]
            .iter()
            .map(|name| {
                let path = dir.path().join(format!("{name}.ogg"));
                std::fs::write(&path, name).expect("a write");
                path
            })
            .collect();
        assert_eq!(
            keep_held_recordings(Some(room), &[voice_post(&paths[0])]),
            1
        );
        let posts = [voice_post(&paths[1]), voice_post(&paths[2])];
        assert_eq!(keep_held_recordings(Some(room), &posts), 2);
        assert!(
            paths.iter().all(|path| !path.exists()),
            "a kept file stayed"
        );
        for name in ["a", "b", "c"] {
            let (file, back) = crate::chat::voice::kept::take(room).expect("kept");
            assert_eq!(std::fs::read(&back.path).expect("audio"), name.as_bytes());
            crate::chat::voice::kept::forget(room, &file);
        }
        assert!(!crate::chat::voice::kept::has(room));
    }

    #[test]
    fn voice_without_room_stays() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("take.ogg");
        std::fs::write(&path, b"ogg").expect("a write");
        assert_eq!(keep_held_recordings(None, &[voice_post(&path)]), 0);
        assert!(path.exists());
    }

    #[test]
    fn keep_recordings_skips_other_posts() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let other = dir.path().join("b.png");
        std::fs::write(&other, b"png").expect("a write");
        let attachment = TimelineCommand::SendAttachment {
            path: other.clone(),
            mime: "image/png".to_owned(),
            caption: None,
            in_reply_to: None,
            clean: false,
        };
        let gone = voice_post(&dir.path().join("gone.ogg"));
        assert_eq!(keep_held_recordings(None, &[attachment, gone]), 0);
        assert!(other.exists(), "other file");
    }

    #[test]
    fn lost_post_notice_names_voice() {
        let words = super::held_posts_notice(super::Kept::NoText, 1);
        assert!(words[0].contains("voice message"), "{words:?}");
    }

    #[test]
    fn only_textless_post_is_lost() {
        assert!(
            !is_lost(&TimelineCommand::Send("   ".into())),
            "blank not lost"
        );
        assert!(!is_lost(&TimelineCommand::Send("a".into())));
        assert!(is_lost(&TimelineCommand::SendLocation {
            geo_uri: "geo:1,2".into(),
            in_reply_to: None,
        }));
        assert!(!is_lost(&TimelineCommand::Paginate), "not a post");
    }

    #[test]
    fn only_text_returns_to_draft() {
        use crate::matrix::ReplyBody;
        let reply =
            |body| TimelineCommand::Reply("$e:example.org".try_into().unwrap(), body, false);
        assert_eq!(
            draft_text(&TimelineCommand::Send("a".into())),
            Some("a".into())
        );
        assert_eq!(
            draft_text(&TimelineCommand::SendPlain("b".into())),
            Some("b".into())
        );
        assert_eq!(
            draft_text(&TimelineCommand::Emote("c".into())),
            Some("/me c".into())
        );
        assert_eq!(
            draft_text(&reply(ReplyBody::Markdown("d".into()))),
            Some("d".into())
        );
        assert_eq!(draft_text(&TimelineCommand::Paginate), None);
        assert_eq!(draft_text(&TimelineCommand::Send(String::new())), None);
    }

    #[test]
    fn going_live_sticks_to_bottom() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        let room: crate::models::RoomObject = glib::Object::new();
        room.set_has_unread(true);
        view.imp().focus.force_bottom.set(true);
        view.prime_read_state(&room);
        assert!(!view.imp().read.pending_restore.get());
        assert!(view.imp().scroll.stick_bottom.get());
        assert!(!view.imp().focus.force_bottom.get(), "force flag reset");
    }

    #[test]
    fn dropped_message_view_hides_pill() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        view.imp()
            .focus
            .target
            .replace(Some("$found:example.org".to_owned()));
        view.show_return_pills();
        assert!(view.imp().return_newest.is_visible());
        view.drop_log();
        assert!(!view.imp().return_newest.is_visible());
    }

    #[test]
    fn live_from_live_log_noop() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        assert!(!view.leave_focus(None));
    }
}
