use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::{kept, Duration, Phase, Press, Recording};

fn show(view: &crate::chat::ChatView, room_id: &str) {
    let room: crate::models::RoomObject = glib::Object::new();
    room.set_room_id(room_id);
    view.imp().room.replace(Some(room));
}

fn hold(view: &crate::chat::ChatView, room_id: &str, dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("take.ogg");
    std::fs::write(&path, b"opus").expect("a write");
    view.hold_test_recording_file(room_id, &path);
    path
}

fn kept_in_room(dir: &std::path::Path) -> crate::chat::ChatView {
    kept::begin_session("@me:example.org");
    let view = crate::chat::ChatView::default();
    hold(&view, "!r:example.org", dir);
    view.keep_recording_across_expiry();
    view
}

#[test]
fn second_recording_queues_behind_first() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let first_dir = tempfile::tempdir().expect("a temporary directory");
    let first = crate::chat::ChatView::default();
    hold(&first, "!r:example.org", first_dir.path());
    first.keep_recording_across_expiry();

    let second_dir = tempfile::tempdir().expect("a temporary directory");
    let second = crate::chat::ChatView::default();
    let path = hold(&second, "!r:example.org", second_dir.path());
    std::fs::write(&path, b"later").expect("a write");
    second.keep_recording_across_expiry();

    let (file, back) = kept::take("!r:example.org").expect("the first recording waits");
    assert_eq!(std::fs::read(&back.path).expect("audio"), b"opus");
    kept::forget("!r:example.org", &file);
    let (_, back) = kept::take("!r:example.org").expect("the second waits behind it");
    assert_eq!(std::fs::read(&back.path).expect("audio"), b"later");
}

#[test]
fn bar_delete_restores_next_kept() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let dir = tempfile::tempdir().expect("a temporary directory");
    for (name, bytes) in [("a.ogg", b"first"), ("b.ogg", b"later")] {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).expect("a write");
        let recording = Recording {
            path,
            length: Duration::from_secs(3),
            levels: vec![0.5],
        };
        assert!(kept::stash("!r:example.org", &recording));
    }
    let view = crate::chat::ChatView::default();
    show(&view, "!r:example.org");
    view.restore_kept_recording();
    view.voice_press(Press::Delete);
    crate::test_support::pump();
    let voice = view.imp().voice.borrow();
    assert_eq!(voice.phase, Phase::Ready, "next recording waits");
    let on_bar = voice.kept.as_ref().expect("on the bar");
    assert_eq!(std::fs::read(&on_bar.path).expect("audio"), b"later");
}

#[test]
fn delete_button_asks_first() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join("a.ogg");
    std::fs::write(&path, b"first").expect("a write");
    let recording = Recording {
        path,
        length: Duration::from_secs(3),
        levels: vec![0.5],
    };
    assert!(kept::stash("!r:example.org", &recording));
    let view = crate::chat::ChatView::default();
    show(&view, "!r:example.org");
    view.restore_kept_recording();
    assert_eq!(view.imp().voice.borrow().phase, Phase::Ready);
    view.imp().voice_delete_button.emit_clicked();
    crate::test_support::pump();
    let voice = view.imp().voice.borrow();
    assert_eq!(voice.phase, Phase::Ready, "kept until confirmed");
    assert!(voice.kept.as_ref().is_some_and(|kept| kept.path.exists()));
}

// Tab 1 shows a restored recording and tab 2 of the room holds a new one at an expiry.
// Both stay kept, and Send on tab 1 brings the new one up next.
#[test]
fn deleting_restored_leaves_newer_recording() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let dir = tempfile::tempdir().expect("a temporary directory");
    let earlier = crate::chat::ChatView::default();
    hold(&earlier, "!r:example.org", dir.path());
    earlier.keep_recording_across_expiry();

    let first = crate::chat::ChatView::default();
    show(&first, "!r:example.org");
    first.restore_kept_recording();
    assert_eq!(first.imp().voice.borrow().phase, Phase::Ready);
    let later_dir = tempfile::tempdir().expect("a temporary directory");
    let second = crate::chat::ChatView::default();
    let path = hold(&second, "!r:example.org", later_dir.path());
    std::fs::write(&path, b"later").expect("a write");
    second.keep_recording_across_expiry();
    first.keep_recording_across_expiry();

    first.delete_recording();
    let (_, back) = kept::take("!r:example.org").expect("the new recording was lost");
    assert_eq!(std::fs::read(&back.path).expect("audio"), b"later");
}

// An expiry closes the tab and sweeps the voice cache. The room reopens with the recording,
// like a draft.
#[test]
fn stopped_recording_restores_after_expiry() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let dir = tempfile::tempdir().expect("a temporary directory");
    let view = crate::chat::ChatView::default();
    let path = hold(&view, "!r:example.org", dir.path());

    view.keep_recording_across_expiry();
    assert!(kept::has("!r:example.org"));
    std::fs::remove_file(&path).expect("the sweep");
    drop(view);

    let back = crate::chat::ChatView::default();
    show(&back, "!r:example.org");
    back.restore_kept_recording();
    let voice = back.imp().voice.borrow();
    assert_eq!(voice.phase, Phase::Ready);
    let restored = voice.kept.as_ref().expect("the recording is back");
    assert_eq!(std::fs::read(&restored.path).expect("audio"), b"opus");
    assert_eq!(restored.length, std::time::Duration::from_secs(3));
    assert_eq!(voice.levels, vec![0.2, 0.8, 0.4]);
    assert!(back.imp().voice_bar.get_visible());
    assert!(!back.imp().composer_box.get_visible());
    assert!(kept::has("!r:example.org"), "quit sweeps cache");
}

// A quit after the restore sweeps the copy, and the next open brings the recording back.
// Send or Delete ends the kept copy.
#[test]
fn delete_forgets_restored_recording() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let _view = kept_in_room(dir.path());

    let first = crate::chat::ChatView::default();
    show(&first, "!r:example.org");
    first.restore_kept_recording();
    let copy = first
        .imp()
        .voice
        .borrow()
        .kept
        .as_ref()
        .expect("back")
        .path
        .clone();
    std::fs::remove_file(copy).expect("the quit sweep");
    drop(first);

    let second = crate::chat::ChatView::default();
    show(&second, "!r:example.org");
    second.restore_kept_recording();
    assert_eq!(second.imp().voice.borrow().phase, Phase::Ready);
    second.voice_press(super::phase::Press::Delete);
    assert!(!kept::has("!r:example.org"), "recording still kept");
}

// Open in New Tab gives a room two tabs. One bar shows the recording, so it sends once.
#[test]
fn kept_recording_on_one_bar() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let _view = kept_in_room(dir.path());

    let first = crate::chat::ChatView::default();
    show(&first, "!r:example.org");
    first.restore_kept_recording();
    let second = crate::chat::ChatView::default();
    show(&second, "!r:example.org");
    second.restore_kept_recording();
    assert_eq!(first.imp().voice.borrow().phase, Phase::Ready);
    assert_eq!(second.imp().voice.borrow().phase, Phase::Idle);

    drop(first);
    second.restore_kept_recording();
    assert_eq!(
        second.imp().voice.borrow().phase,
        Phase::Ready,
        "second bar takes recording"
    );
}

#[test]
fn closing_restored_recording_not_forgotten() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let _view = kept_in_room(dir.path());
    let back = crate::chat::ChatView::default();
    show(&back, "!r:example.org");
    back.restore_kept_recording();
    back.drop_recording();
    assert!(kept::has("!r:example.org"));
}

#[test]
fn restored_recording_ages_from_close() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let _view = kept_in_room(dir.path());
    let back = crate::chat::ChatView::default();
    show(&back, "!r:example.org");
    back.restore_kept_recording();
    kept::age_all(Duration::from_hours(24 * 8));
    back.drop_recording();
    kept::begin_session("@me:example.org");
    assert!(kept::has("!r:example.org"));
}

#[test]
fn signal_quit_saves_one_copy() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let dir = tempfile::tempdir().expect("a temporary directory");
    let view = crate::chat::ChatView::default();
    hold(&view, "!r:example.org", dir.path());
    view.keep_stopped_recording();
    view.drop_recording();
    let back = crate::chat::ChatView::default();
    show(&back, "!r:example.org");
    back.restore_kept_recording();
    back.keep_stopped_recording();
    back.drop_recording();
    let again = crate::chat::ChatView::default();
    show(&again, "!r:example.org");
    again.restore_kept_recording();
    kept::forget(
        "!r:example.org",
        &again
            .imp()
            .voice
            .borrow()
            .restored
            .clone()
            .expect("restored")
            .1,
    );
    assert!(!kept::has("!r:example.org"), "one recording was kept");
}

#[test]
fn sign_out_deletes_kept_recordings() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let view = kept_in_room(dir.path());
    assert!(kept::has("!r:example.org"));

    kept::clear();
    assert!(!kept::has("!r:example.org"));
    view.keep_recording_across_expiry();
    assert!(!kept::has("!r:example.org"), "sign-out keeps nothing");
}

#[test]
fn empty_bar_has_nothing_to_save() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let view = crate::chat::ChatView::default();
    show(&view, "!r:example.org");
    view.keep_recording_across_expiry();
    assert!(!kept::has("!r:example.org"), "empty bar keeps none");
    view.hold_test_microphone();
    view.keep_recording_across_expiry();
    assert!(!kept::has("!r:example.org"), "no recorder, nothing kept");
}

#[test]
fn recording_returns_to_own_conversation() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let view = kept_in_room(dir.path());

    let other = crate::chat::ChatView::default();
    show(&other, "!other:example.org");
    other.restore_kept_recording();
    assert_eq!(other.imp().voice.borrow().phase, Phase::Idle);
    assert!(kept::has("!r:example.org"));

    // A conversation that already holds a recording keeps its own.
    view.restore_kept_recording();
    assert!(kept::has("!r:example.org"), "kept until bar frees");
}

// Only an open brings the kept recording back. Setting field text, as an edit and its end
// do, must not take it from the folder into a view with no reason to show it.
#[test]
fn opening_conversation_restores_kept_recording() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let _view = kept_in_room(dir.path());
    assert!(kept::has("!r:example.org"));

    let back = crate::chat::ChatView::default();
    show(&back, "!r:example.org");
    back.restore_draft("some words");
    back.imp().composer.begin_edit(
        matrix_sdk_ui::timeline::TimelineEventItemId::EventId(
            "$edited:example.org".try_into().expect("an event ID"),
        ),
        "",
        "the old words",
    );
    back.restore_draft("the old words");
    back.end_edit();
    crate::test_support::pump();
    assert!(kept::has("!r:example.org"), "edit leaves recording kept");
    assert_eq!(back.imp().voice.borrow().phase, Phase::Idle);

    back.restore_opened_draft("");
    crate::test_support::pump();
    assert!(kept::has("!r:example.org"), "kept until Send or Delete");
    assert_eq!(back.imp().voice.borrow().phase, Phase::Ready);
}

// The button must offer Play again once the preview paused, or a click reads as Pause.
#[test]
fn hidden_conversation_stops_offering_pause() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    imp.voice.borrow_mut().player = Some(crate::support::audio_stream::AudioStream::for_filename(
        "/nonexistent.ogg",
    ));
    view.show_playing(true);
    assert_eq!(
        imp.voice_play_button.icon_name().as_deref(),
        Some("media-playback-pause-symbolic")
    );
    view.hold_recording();
    assert_eq!(
        imp.voice_play_button.icon_name().as_deref(),
        Some("media-playback-start-symbolic")
    );
}

#[test]
fn hold_without_preview_no_player() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    view.hold_recording();
    assert!(view.imp().voice.borrow().player.is_none());
}

#[test]
fn closed_conversation_deletes_its_recording() {
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join("take.ogg");
    std::fs::write(&path, b"ogg").expect("a write");
    let view = crate::chat::ChatView::default();
    view.imp().voice.borrow_mut().kept = Some(Recording {
        path: path.clone(),
        length: std::time::Duration::from_secs(3),
        levels: Vec::new(),
    });
    drop(view);
    assert!(!path.exists(), "the recording is deleted");
}

#[test]
fn bar_send_forgets_restored_recording() {
    let _cache = crate::test_support::isolate_user_dirs();
    skip_without_gtk!();
    kept::begin_session("@me:example.org");
    let dir = tempfile::tempdir().expect("a temporary directory");
    let path = dir.path().join("a.ogg");
    std::fs::write(&path, b"opus").expect("a write");
    let recording = Recording {
        path,
        length: Duration::from_secs(3),
        levels: vec![0.5],
    };
    assert!(kept::stash("!r:example.org", &recording));
    let (view, mut rx) = crate::chat::tests::view_with_command();
    show(&view, "!r:example.org");
    view.restore_kept_recording();
    view.voice_press(Press::Send);
    crate::test_support::pump();
    assert!(!kept::has("!r:example.org"), "send removes kept copy");
    assert_eq!(super::failed_send::sending_count(), 1);
    assert!(matches!(
        rx.try_recv(),
        Ok(crate::matrix::TimelineCommand::SendVoice { .. })
    ));
    assert!(rx.try_recv().is_err(), "sent twice");
}

#[test]
fn older_finish_reports_not_ours() {
    let older = std::path::Path::new("/tmp/older.ogg");
    let newer = std::path::PathBuf::from("/tmp/newer.ogg");
    let mut session = super::Session {
        finishing: Some(newer.clone()),
        keep_as: Some("key".to_owned()),
        ..Default::default()
    };
    assert_eq!(session.end_finish(older), super::Finished::NotOurs);
    assert_eq!(session.finishing.as_deref(), Some(newer.as_path()));
    assert_eq!(
        session.end_finish(&newer),
        super::Finished::Kept("key".to_owned())
    );
    assert!(session.finishing.is_none() && session.keep_as.is_none());
}
