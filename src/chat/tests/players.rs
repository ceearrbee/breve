//! A message row's players: audio, video, video site and voice message.

use adw::subclass::prelude::*;
use gtk::prelude::*;

// Dropping a paused stream frees `GstPlay` while its pause is queued (`crate::support::media`).
#[test]
fn disposed_row_retires_its_audio() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let audio = gtk::gio::File::for_path("/nonexistent.ogg");
    crate::chat::row::video::play_audio(&imp.extras().media_video_slot, &imp.media_audio, &audio);
    let stream = imp
        .media_audio
        .get()
        .and_then(gtk::MediaControls::media_stream)
        .and_downcast::<crate::support::audio_stream::AudioStream>()
        .expect("the controls hold a stream");
    drop(row);
    // Retired means paused, with no mute left behind in the sound server for the next stream.
    assert!(
        !stream.is_muted() && !stream.is_playing(),
        "the stream is retired"
    );
}

#[test]
fn disposed_row_deletes_video_copy() {
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("a temporary directory");
    let copy = dir.path().join("clip.mp4");
    std::fs::write(&copy, b"video").expect("a write");
    let row = crate::chat::row::ChatRow::default();
    row.imp().link_video_file.replace(Some(copy.clone()));
    drop(row);
    assert!(!copy.exists(), "the copy is deleted");
}

#[test]
fn each_play_sets_player_actions() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let file = gtk::gio::File::for_path("/nonexistent.webm");
    crate::chat::row::video::play(
        &imp.extras().media_video_slot,
        &imp.media_video,
        &file,
        None,
        None,
    );
    crate::chat::row::video::play(
        &imp.extras().media_video_slot,
        &imp.media_video,
        &file,
        Some("row.open-media"),
        Some("row.enlarge-media"),
    );
    let player = imp.media_video.get().expect("the play builds the player");
    assert_eq!(player.open_action(), Some("row.open-media"));
    assert_eq!(
        player.enlarge_action().as_deref(),
        Some("row.enlarge-media")
    );
}

// A video player costs more than all the row's other widgets, so a row builds one on play.
#[test]
fn video_player_built_on_play() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    for slot in [
        &*imp.extras().media_video_slot,
        &*imp.extras().link_video_slot,
    ] {
        assert!(slot.first_child().is_none(), "no early player");
        assert!(!slot.get_visible());
    }
    let file = gtk::gio::File::for_path("/nonexistent.webm");
    crate::chat::row::video::play(
        &imp.extras().media_video_slot,
        &imp.media_video,
        &file,
        None,
        None,
    );
    let player = imp.media_video.get().expect("the play builds the player");
    assert!(imp.extras().media_video_slot.get_visible());
    assert_eq!(
        player.parent().as_ref(),
        Some(imp.extras().media_video_slot.upcast_ref())
    );
    assert!(player.file().is_some());
    let (width, height) = crate::chat::row::video::player_size(0, 0);
    let (bar, natural, _, _) = player.measure(gtk::Orientation::Horizontal, -1);
    assert_eq!(
        natural,
        width.max(bar),
        "16:9 before the first frame: {bar} {natural}"
    );
    let (tall, ..) = player.measure(gtk::Orientation::Vertical, width);
    assert!(tall >= height, "the box of a picture: {tall}");

    crate::chat::row::video::play(
        &imp.extras().media_video_slot,
        &imp.media_video,
        &file,
        None,
        None,
    );
    assert_eq!(
        imp.extras().media_video_slot.observe_children().n_items(),
        1
    );

    let audio = gtk::gio::File::for_path("/nonexistent.ogg");
    crate::chat::row::video::play_audio(&imp.extras().media_video_slot, &imp.media_audio, &audio);
    let controls = imp.media_audio.get().expect("the play builds the controls");
    assert!(controls.get_visible() && !player.get_visible());
    let stream = controls
        .media_stream()
        .and_downcast::<crate::support::audio_stream::AudioStream>()
        .expect("the controls hold a stream");
    crate::chat::row::video::stop_audio(&imp.media_audio);
    assert!(controls.media_stream().is_none(), "no audio on recycle");
    assert!(
        !stream.is_muted() && !stream.is_playing(),
        "the stream is retired"
    );
    crate::chat::row::video::play_audio(&imp.extras().media_video_slot, &imp.media_audio, &audio);
    let second = controls
        .media_stream()
        .and_downcast::<crate::support::audio_stream::AudioStream>()
        .expect("the controls hold a stream");
    assert_ne!(second, stream);
    crate::chat::row::video::play_audio(&imp.extras().media_video_slot, &imp.media_audio, &audio);
    let third = controls
        .media_stream()
        .and_downcast::<crate::support::audio_stream::AudioStream>()
        .expect("the controls hold a stream");
    assert_ne!(third, second, "new play retires stream");
    assert!(!second.is_playing() && !second.is_muted());
    crate::chat::row::video::stop_audio(&imp.media_audio);
    crate::chat::row::video::play(
        &imp.extras().media_video_slot,
        &imp.media_video,
        &file,
        None,
        None,
    );
    assert!(player.get_visible() && !controls.get_visible());

    crate::chat::row::video::stop(&imp.extras().media_video_slot, &imp.media_video);
    assert!(!imp.extras().media_video_slot.get_visible());
    assert!(player.file().is_none(), "recycled row, no stream");
    crate::chat::row::video::stop(&imp.extras().link_video_slot, &imp.link_video);
    assert!(imp.link_video.get().is_none());
}

// Poster and player share one box, so playing doesn't shift the timeline and a tall video fits.
#[test]
fn poster_takes_player_box() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let bytes = glib::Bytes::from_owned(vec![0_u8; 9 * 16 * 4]);
    let texture =
        gtk::gdk::MemoryTexture::new(9, 16, gtk::gdk::MemoryFormat::R8g8b8a8, &bytes, 9 * 4);
    crate::chat::row::video::fit_paintable(
        &imp.extras().media_poster_frame,
        &*imp.extras().media_poster,
        texture.upcast_ref(),
    );
    let (width, height) = crate::chat::row::video::player_size(9, 16);
    assert!(height > width, "a tall box");
    assert_eq!(imp.extras().media_poster_frame.maximum_size(), width);
    assert_eq!(imp.extras().media_poster.height_request(), height);
}

#[test]
fn video_without_picture_shows_notice() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let slot = &*imp.extras().media_video_slot;
    let file = gtk::gio::File::for_path("/nonexistent.mp4");
    crate::chat::row::video::play(slot, &imp.media_video, &file, Some("row.open-media"), None);
    crate::chat::row::video::show_notice(slot, Some("row.open-media"));
    crate::chat::row::video::show_notice(slot, Some("row.open-media"));
    assert_eq!(slot.observe_children().n_items(), 2, "player and notice");
    let notice = slot.last_child().expect("the notice");
    let button = notice
        .last_child()
        .and_downcast::<gtk::Button>()
        .expect("a button that opens the file");
    assert_eq!(button.action_name().as_deref(), Some("row.open-media"));

    crate::chat::row::video::play(slot, &imp.media_video, &file, Some("row.open-media"), None);
    assert_eq!(slot.observe_children().n_items(), 1);
    crate::chat::row::video::show_notice(slot, None);
    let notice = slot.last_child().expect("the notice");
    assert!(
        notice.last_child().and_downcast::<gtk::Button>().is_none(),
        "no open button"
    );
    crate::chat::row::video::stop(slot, &imp.media_video);
    assert_eq!(
        slot.observe_children().n_items(),
        1,
        "no notice after recycle"
    );
}

#[test]
fn recycled_row_drops_site_player() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    row.stop_embed();
    let player = gtk::Label::new(Some("player"));
    imp.extras().link_video_slot.append(&player);
    imp.link_embed.replace(Some(player.clone().upcast()));
    row.stop_embed();
    assert!(imp.link_embed.borrow().is_none());
    assert!(player.parent().is_none(), "slot empty");
}

// Off-screen rows pause media and keep the position. A video site's player can't pause,
// so the row removes it.
#[test]
fn offscreen_row_pauses_media() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    row.pause_media();
    assert!(imp.media_voice.get().is_none(), "a pause builds nothing");

    row.show_voice(crate::models::VoiceShape {
        heights: vec![0.5],
        length: None,
    });
    let file = gtk::gio::File::for_path("/nonexistent.ogg");
    row.play_voice(&file);
    crate::chat::row::video::play(
        &imp.extras().media_video_slot,
        &imp.media_video,
        &file,
        None,
        None,
    );
    let embed = gtk::Label::new(Some("player"));
    imp.extras().link_video_slot.append(&embed);
    imp.link_embed.replace(Some(embed.clone().upcast()));

    row.pause_media();
    let voice = imp.media_voice.get().expect("the player").stream();
    let voice = voice.expect("the stream stays");
    assert!(!voice.is_playing());
    let video = imp.media_video.get().expect("the player");
    assert!(video.file().is_some(), "video kept in place");
    assert!(!video.stream().is_some_and(|s| s.is_playing()));
    assert!(imp.link_embed.borrow().is_none() && embed.parent().is_none());
}

#[test]
fn voice_message_shows_waveform() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    row.stop_voice();
    assert!(imp.media_voice.get().is_none(), "a stop builds nothing");

    row.show_voice(crate::models::VoiceShape {
        heights: vec![0.2, 0.8, 0.5],
        length: Some(std::time::Duration::from_secs(3)),
    });
    let player = imp
        .media_voice
        .get()
        .expect("a voice message builds the player");
    assert!(imp.extras().media_video_slot.get_visible() && player.root.get_visible());
    assert_eq!(player.time.label(), "0:03");
    assert_eq!(player.button.tooltip_text().as_deref(), Some("Play"));
    assert_eq!(player.wave.accessible_role(), gtk::AccessibleRole::Slider);
    assert!(player.wave.is_focusable(), "wave focusable");

    let file = gtk::gio::File::for_path("/nonexistent.ogg");
    row.play_voice(&file);
    assert!(player.stream().is_some());

    row.stop_voice();
    assert!(player.stream().is_none(), "recycled row, no audio");
    assert!(!player.root.get_visible());

    crate::chat::row::video::play_audio(&imp.extras().media_video_slot, &imp.media_audio, &file);
    assert_eq!(
        imp.extras().media_video_slot.observe_children().n_items(),
        2
    );
    row.show_voice(crate::models::VoiceShape {
        heights: vec![0.5],
        length: None,
    });
    let controls = imp.media_audio.get().expect("the controls");
    assert!(player.root.get_visible() && !controls.get_visible());
    assert_eq!(player.time.label(), "", "no length, no time");
}

// The next item's empty URL reads as unchanged, but unbinding must delete the old video copy.
#[test]
fn unbound_row_deletes_video_copy() {
    skip_without_gtk!();
    let dir = tempfile::tempdir().expect("tempdir");
    let copy = dir.path().join("video.mp4");
    std::fs::write(&copy, b"x").expect("write");
    let item: crate::models::TimelineItemObject = glib::Object::new();
    let row = crate::chat::row::ChatRow::default();
    row.bind_item(&item, None);
    row.imp().link_video_file.replace(Some(copy.clone()));
    row.unbind_item(&item);
    assert!(!copy.exists(), "the copy is gone");
}
