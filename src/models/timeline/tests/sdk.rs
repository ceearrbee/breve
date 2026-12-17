//! Tests that build real SDK timeline items with the mock server and event factory.

use std::sync::Arc;

use crate::support::test_users::{ALICE, BOB};
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::room::message::MessageType;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{event_id, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use matrix_sdk_test::{async_test, JoinedRoomBuilder};
use matrix_sdk_ui::timeline::{RoomExt, TimelineItem};

use super::{ItemKind, TimelineItemObject};
use crate::test_support::synced_timeline;

async fn timeline_items(
    add: impl FnOnce(JoinedRoomBuilder) -> JoinedRoomBuilder,
) -> Vec<Arc<TimelineItem>> {
    Box::pin(timeline_items_in(false, add)).await
}

pub(super) async fn timeline_items_in(
    encrypted: bool,
    add: impl FnOnce(JoinedRoomBuilder) -> JoinedRoomBuilder,
) -> Vec<Arc<TimelineItem>> {
    let (_server, _client, timeline) = synced_timeline(encrypted, add).await;
    timeline.items().await.into_iter().collect()
}

/// Waits up to two seconds for the message, which can arrive a moment after the sync on a
/// multi-threaded runtime.
pub(super) async fn timeline_items_with_event_in(
    encrypted: bool,
    add: impl FnOnce(JoinedRoomBuilder) -> JoinedRoomBuilder,
) -> Vec<Arc<TimelineItem>> {
    let (_server, _client, timeline) = synced_timeline(encrypted, add).await;
    crate::test_support::items_with_events(&timeline, 1).await
}

/// Boxing the future keeps each test's future small.
pub(super) async fn one_event(
    event: impl Into<Raw<AnySyncTimelineEvent>>,
) -> Vec<Arc<TimelineItem>> {
    Box::pin(timeline_items(|b| b.add_timeline_event(event))).await
}

fn find_kind(items: &[Arc<TimelineItem>], kind: ItemKind) -> Option<TimelineItemObject> {
    items
        .iter()
        .map(TimelineItemObject::new)
        .find(|obj| obj.kind() == kind)
}

pub(super) fn first_message(items: &[Arc<TimelineItem>]) -> TimelineItemObject {
    find_kind(items, ItemKind::Message).expect("a message item")
}

#[async_test]
async fn test_text_maps_to_message_kind() {
    let items = one_event(EventFactory::new().text_msg("hello there").sender(*ALICE)).await;
    let msg = first_message(&items);
    assert_eq!(msg.body(), "hello there");
    assert!(msg.sender().contains("alice"), "sender: {}", msg.sender());
    assert!(!msg.edited());
    assert!(msg.reactions().is_empty());
}

#[async_test]
async fn test_row_data_reads_without_object() {
    let items = one_event(EventFactory::new().text_msg("hello there").sender(*ALICE)).await;
    let item = items
        .iter()
        .find(|item| item.as_event().is_some())
        .expect("an event");
    let data = super::row_data(item, false, 0);
    assert_eq!(data.content.kind, ItemKind::Message);
    assert_eq!(data.content.body, "hello there");
    assert_eq!(data.content.sender_id, ALICE.as_str());
    assert_eq!(data.markup, super::MarkupSource::Plain);
    assert!(!data.content.edited);
    assert_eq!(
        data.content.hash_value(),
        super::row_data(item, false, 0).content.hash_value()
    );
}

#[async_test]
async fn test_row_data_reads_divider() {
    let items = one_event(
        EventFactory::new()
            .text_msg("hello")
            .sender(*ALICE)
            .server_ts(1_700_000_000_000_u64),
    )
    .await;
    let divider = items
        .iter()
        .map(|item| super::row_data(item, false, 0))
        .find(|data| data.content.kind == ItemKind::DateDivider)
        .expect("a date divider");
    assert!(!divider.timestamp.is_empty(), "divider has date");
    assert!(divider.content.sender_id.is_empty());
    assert_eq!(divider.markup, super::MarkupSource::None);
}

#[async_test]
async fn test_look_change_renders_html_again() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;
    let html = r##"<span data-mx-color="#2a6fb0">blue</span>"##;
    let f = EventFactory::new();
    let items = one_event(f.text_html("blue", html).sender(*ALICE)).await;
    let msg = first_message(&items);
    msg.recolor();
    assert_eq!(msg.revision(), 0, "nothing rendered yet");
    msg.set_body_markup("the old look");
    msg.imp().markup_computed.set(true);
    msg.recolor();
    assert!(!msg.imp().markup_computed.get(), "renders at next bind");
    msg.note_row_bound(true);
    let first = msg.rendered_markup();
    msg.set_body_markup("the old look");
    msg.recolor();
    assert_eq!(msg.revision(), 1, "bound row redraws");
    assert_eq!(msg.rendered_markup(), first);
    assert!(msg.imp().html_source.borrow().is_none());
    msg.recolor();
    assert_eq!(msg.revision(), 1, "same colors, no redraw");
    // A receipt drops the markup and leaves the drawn row as it is.
    let event = items.iter().find(|item| item.as_event().is_some());
    msg.update(event.expect("the message"));
    assert_eq!(msg.revision(), 1);
    msg.recolor();
    assert_eq!(msg.revision(), 2, "drawn before the receipt");

    let items = one_event(f.text_msg("plain").sender(*ALICE)).await;
    let plain = first_message(&items);
    plain.note_row_bound(true);
    plain.rendered_markup();
    plain.recolor();
    assert_eq!(plain.revision(), 0, "plain text, no colors");
}

#[async_test]
async fn test_edit_sets_flag_and_body() {
    let original = event_id!("$original:localhost");
    let items = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.text_msg("first").sender(*ALICE).event_id(original))
            .add_timeline_event(
                f.text_msg("*edited body")
                    .edit(original, MessageType::text_plain("edited body").into())
                    .sender(*ALICE),
            )
    })
    .await;
    let msg = first_message(&items);
    assert!(msg.edited());
    assert_eq!(msg.body(), "edited body");
}

#[async_test]
async fn test_preview_names_utd_and_deleted() {
    let items = one_event(
        EventFactory::new()
            .encrypted("ciphertext", "sender-key", "DEVICE", "session")
            .sender(*ALICE),
    )
    .await;
    let utd = items
        .iter()
        .find(|item| TimelineItemObject::new(item).kind() == ItemKind::UnableToDecrypt)
        .and_then(|item| item.as_event())
        .expect("an undecryptable item");
    let preview = crate::matrix::content_preview(utd.content());
    assert!(!preview.is_empty(), "blank UTD preview");
    assert!(preview.contains("read this message"), "preview: {preview}");

    let target = event_id!("$gone:localhost");
    let redacted = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.text_msg("gone").sender(*ALICE).event_id(target))
            .add_timeline_event(f.redaction(target).sender(*ALICE))
    })
    .await;
    let tombstone = redacted
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| {
            crate::matrix::content_preview(event.content())
                .to_lowercase()
                .contains("deleted")
        });
    assert!(tombstone.is_some(), "tombstone present");
}

#[async_test]
async fn test_redacted_maps_to_redacted_kind() {
    let target = event_id!("$doomed:localhost");
    let items = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.text_msg("doomed").sender(*ALICE).event_id(target))
            .add_timeline_event(f.redaction(target).sender(*ALICE))
    })
    .await;
    assert!(find_kind(&items, ItemKind::Redacted).is_some());
    assert!(find_kind(&items, ItemKind::Message).is_none());
}

#[async_test]
async fn test_voice_message_carries_its_waveform() {
    use matrix_sdk::ruma::events::room::message::{
        AudioMessageEventContent, RoomMessageEventContent,
    };

    let audio = |value: serde_json::Value| {
        let content: AudioMessageEventContent = serde_json::from_value(value).unwrap();
        EventFactory::new()
            .event(RoomMessageEventContent::new(MessageType::Audio(content)))
            .sender(*ALICE)
    };
    let voice = one_event(audio(serde_json::json!({
        "msgtype": "m.audio",
        "body": "Voice message",
        "url": "mxc://localhost/voice",
        "org.matrix.msc1767.audio": { "duration": 2500, "waveform": [0, 1024] },
        "org.matrix.msc3245.voice": {},
    })))
    .await;
    let shape = first_message(&voice).voice_shape().expect("a waveform");
    assert_eq!(shape.heights, [0.0, 1.0]);
    assert_eq!(shape.length, Some(std::time::Duration::from_millis(2500)));

    let song = one_event(audio(serde_json::json!({
        "msgtype": "m.audio",
        "body": "song.ogg",
        "url": "mxc://localhost/song",
    })))
    .await;
    let song = first_message(&song);
    assert!(song.is_audio() && song.voice_shape().is_none());
}

#[async_test]
async fn test_redaction_drops_inline_image() {
    let target = event_id!("$picture:localhost");
    let items = one_event(
        EventFactory::new()
            .image(
                "cat.png".to_owned(),
                matrix_sdk::ruma::mxc_uri!("mxc://localhost/cat").to_owned(),
            )
            .sender(*ALICE)
            .event_id(target),
    )
    .await;
    let image = first_message(&items);
    assert!(image.is_image());

    image.set_media_image(Some(gtk::gdk::Paintable::new_empty(16, 16)));
    assert!(image.media_image().is_some());

    // Redact it as the store does on the `Set` diff.
    let redacted = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(
            f.image(
                "cat.png".to_owned(),
                matrix_sdk::ruma::mxc_uri!("mxc://localhost/cat").to_owned(),
            )
            .sender(*ALICE)
            .event_id(target),
        )
        .add_timeline_event(f.redaction(target).sender(*ALICE))
    })
    .await;
    let tombstone = redacted
        .iter()
        .find(|item| TimelineItemObject::new(item).kind() == ItemKind::Redacted)
        .expect("a redacted item");
    image.update(tombstone);

    assert_eq!(image.kind(), ItemKind::Redacted);
    assert!(image.media_image().is_none(), "deleted image cleared");
}

#[async_test]
async fn test_sticker_picture_survives_update() {
    use matrix_sdk::ruma::events::room::ImageInfo;
    use matrix_sdk::ruma::UInt;

    let url = matrix_sdk::ruma::mxc_uri!("mxc://localhost/party").to_owned();
    let mut info = ImageInfo::new();
    info.width = Some(UInt::from(128u32));
    info.height = Some(UInt::from(96u32));
    info.mimetype = Some("image/png".to_owned());
    let items = one_event(
        EventFactory::new()
            .sticker(":party:", info, url)
            .sender(*ALICE)
            .event_id(event_id!("$party:localhost")),
    )
    .await;
    let sticker = first_message(&items);
    assert!(sticker.is_sticker() && sticker.sticker());
    // A sticker isn't an image message, so it isn't offered back to a pack.
    assert!(!sticker.is_image());
    // The declared size reserves the row's height before the pixels arrive.
    assert_eq!(sticker.image_dims(), Some((128, 96)));
    // Save and open-in-another-app need a source and a usable file name.
    let (_, name) = sticker.media_source().expect("a sticker is downloadable");
    assert_eq!(name, "party.png");

    // Fake the fetched image, then repopulate as a `Set` diff does.
    sticker.set_media_image(Some(gtk::gdk::Paintable::new_empty(16, 16)));
    let item = items
        .iter()
        .find(|item| {
            item.as_event()
                .is_some_and(|event| event.content().as_sticker().is_some())
        })
        .expect("the sticker item");
    sticker.update(item);

    assert!(sticker.media_image().is_some(), "sticker keeps picture");
    assert!(sticker.sticker(), "and stay a sticker");
}

#[async_test]
async fn test_redaction_drops_preview_and_avatar() {
    let target = event_id!("$linked:localhost");
    let items = one_event(
        EventFactory::new()
            .text_msg("look at https://example.invalid/page")
            .sender(*ALICE)
            .event_id(target),
    )
    .await;
    let message = first_message(&items);

    message.set_preview_state(TimelineItemObject::PREVIEW_READY);
    message.set_preview_url("https://example.invalid/page");
    message.set_preview_title("A page");
    message.set_preview_description("What the page says");
    message.set_preview_image(Some(gtk::gdk::Paintable::new_empty(16, 16)));
    message.set_media_failed(true);
    message.set_media_deferred(true);
    message.set_avatar(Some(gtk::gdk::Paintable::new_empty(16, 16)));

    let redacted = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(
            f.text_msg("look at https://example.invalid/page")
                .sender(*ALICE)
                .event_id(target),
        )
        .add_timeline_event(f.redaction(target).sender(*ALICE))
    })
    .await;
    let tombstone = redacted
        .iter()
        .find(|item| TimelineItemObject::new(item).kind() == ItemKind::Redacted)
        .expect("a redacted item");
    message.update(tombstone);

    assert_eq!(message.kind(), ItemKind::Redacted);
    assert_eq!(
        message.preview_state(),
        TimelineItemObject::PREVIEW_UNKNOWN,
        "card height released"
    );
    assert!(message.preview_url().is_empty(), "card closed");
    assert!(message.preview_title().is_empty());
    assert!(message.preview_description().is_empty());
    assert!(message.preview_image().is_none(), "link picture cleared");
    assert!(!message.media_failed() && !message.media_deferred());
    assert!(message.avatar().is_none(), "sender picture cleared");
}

// A message that decrypts later renders again. The earlier reset must not stick.
#[test]
fn live_message_renders_content() {
    assert!(ItemKind::renders_content(ItemKind::Message));
    for kind in [
        ItemKind::Redacted,
        ItemKind::UnableToDecrypt,
        ItemKind::State,
        ItemKind::DateDivider,
    ] {
        assert!(!ItemKind::renders_content(kind));
    }
}

#[async_test]
async fn test_reaction_is_summarized_with_count() {
    let target = event_id!("$reacted:localhost");
    let items = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.text_msg("react to me").sender(*ALICE).event_id(target))
            .add_timeline_event(f.reaction(target, "👍").sender(*BOB))
    })
    .await;
    assert_eq!(
        first_message(&items).reactions(),
        vec![("👍".to_owned(), vec![BOB.to_string()])]
    );
}

// With the default `collapse_room_events`, a membership or topic event is an
// `ItemKind::Technical` room event with a body. `classify_content` has its own tests.
#[async_test]
async fn test_membership_collapses_to_room_event() {
    let items = one_event(
        EventFactory::new()
            .member(*BOB)
            .membership(MembershipState::Join),
    )
    .await;
    assert!(find_kind(&items, ItemKind::Message).is_none());
    let ev = find_kind(&items, ItemKind::Technical).expect("a room event");
    assert!(!ev.body().is_empty(), "has body");
}

#[async_test]
async fn test_topic_change_is_room_event() {
    let items = one_event(
        EventFactory::new()
            .room_topic("the new topic")
            .sender(*ALICE),
    )
    .await;
    let ev = find_kind(&items, ItemKind::Technical).expect("a room event");
    assert!(!ev.body().is_empty(), "topic-change line has a body");
}

#[async_test]
async fn test_custom_event_is_technical() {
    use gtk::prelude::*;

    // A custom event type (not `m.*`) passes the filter and is `ItemKind::Technical`,
    // behind the `N room events` summary.
    let items = one_event(
        EventFactory::new()
            .custom_message_like_event()
            .sender(*ALICE),
    )
    .await;
    assert!(
        find_kind(&items, ItemKind::State).is_none(),
        "custom event not state"
    );
    assert!(
        find_kind(&items, ItemKind::Technical).is_some(),
        "custom event is technical"
    );

    // A run of 1 is a line with no arrow in a closed room. An open room adds the arrow.
    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: items.into(),
    }]);
    let shut = super::RoomEventChoices::default();
    log.recompute_tech_groups(false, shut);
    let leader = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .find(|o| o.kind() == ItemKind::Technical)
        .expect("a technical item");
    assert_eq!(leader.tech_group_count(), 0, "run of one");
    assert!(!leader.tech_expanded() && !leader.tech_collapsed());
    log.recompute_tech_groups(true, shut);
    assert_eq!(
        (leader.tech_group_count(), leader.tech_expanded()),
        (1, true)
    );
    log.recompute_tech_groups(false, shut);
    assert!(!leader.tech_expanded(), "collapses again");
}

#[async_test]
async fn test_tech_run_recount_spans_batches() {
    use gtk::prelude::*;

    // A technical event in a later batch raises the leader's count. The bounded
    // pass walks left across the run.
    let items = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.custom_message_like_event().sender(*ALICE))
            .add_timeline_event(f.custom_message_like_event().sender(*ALICE))
    })
    .await;
    let (head, tail): (Vec<_>, Vec<_>) = {
        let split = items.len() - 1;
        let mut items = items;
        let tail = items.split_off(split);
        (items, tail)
    };
    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: head.into(),
    }]);
    let shut = super::RoomEventChoices::default();
    log.recompute_tech_groups(false, shut);
    log.apply(
        tail.into_iter()
            .map(|value| matrix_sdk_ui::eyeball_im::VectorDiff::PushBack { value })
            .collect(),
    );
    log.recompute_tech_groups(false, shut);
    let rows: Vec<TimelineItemObject> = (0..log.len())
        .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
        .filter(|o| o.kind() == ItemKind::Technical)
        .collect();
    assert_eq!(rows[0].tech_group_count(), 2, "count spans batches");
    assert!(rows[1].tech_collapsed(), "the second row folds");
    for collapsed in [false, true] {
        log.toggle_run(&rows[0].unique_key().expect("a key"));
        log.recompute_tech_groups(false, shut);
        assert_eq!(rows[1].tech_collapsed(), collapsed, "arrow toggles run");
    }
}

#[async_test]
async fn test_thread_root_exposes_count_id() {
    let root_id = event_id!("$root:localhost");
    let items = timeline_items(|b| {
        let f = EventFactory::new();
        // `with_bundled_thread_summary` wants a Raw<AnySyncMessageLikeEvent>.
        let latest = f
            .text_msg("a reply")
            .sender(*BOB)
            .server_ts(1_700_000_000_000_u64)
            .into_raw_sync()
            .cast_unchecked();
        b.add_timeline_event(
            f.text_msg("thread root")
                .sender(*ALICE)
                .event_id(root_id)
                .with_bundled_thread_summary(latest, 2, false),
        )
    })
    .await;

    let root = first_message(&items);
    assert_eq!(root.reply_count(), 2);
    assert_eq!(root.event_id(), root_id.to_string());
    assert_eq!(root.thread_preview(), "a reply");
    assert!(!root.thread_updated().is_empty());
}

#[async_test]
async fn test_plain_message_no_thread_summary() {
    let target = event_id!("$plain:localhost");
    let items = one_event(
        EventFactory::new()
            .text_msg("hi")
            .sender(*ALICE)
            .event_id(target),
    )
    .await;
    let msg = first_message(&items);
    assert_eq!(msg.reply_count(), 0);
    assert_eq!(msg.thread_preview(), "");
    // event_id is still set so a thread can be started from this message.
    assert_eq!(msg.event_id(), target.to_string());
}

pub(super) fn variant(
    diff: &matrix_sdk_ui::eyeball_im::VectorDiff<Arc<TimelineItem>>,
) -> &'static str {
    use matrix_sdk_ui::eyeball_im::VectorDiff::*;
    match diff {
        Append { .. } => "Append",
        Clear => "Clear",
        PushFront { .. } => "PushFront",
        PushBack { .. } => "PushBack",
        Insert { .. } => "Insert",
        Set { .. } => "Set",
        Remove { .. } => "Remove",
        Truncate { .. } => "Truncate",
        Reset { .. } => "Reset",
        PopFront => "PopFront",
        PopBack => "PopBack",
    }
}

// Only `Set` diffs carry the failure. The row updates in place and the timeline doesn't jump.
#[async_test]
async fn test_failed_send_marks_status_without_dropping() {
    use futures_util::StreamExt;
    use gtk::prelude::*;
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;

    let room_id = room_id!("!t3:localhost");
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    // A 500 is recoverable, so the send queue records the failure and stops itself.
    server.mock_room_send().error500().mount().await;
    let room = server.sync_joined_room(&client, room_id).await;
    // The send queue must be running for the request to actually be attempted.
    client.send_queue().set_enabled(true).await;
    let timeline = room.timeline_builder().build().await.unwrap();

    let (initial, stream) = timeline.subscribe().await;
    futures_util::pin_mut!(stream);

    let log = super::TimelineLog::new();
    log.apply(vec![matrix_sdk_ui::eyeball_im::VectorDiff::Reset {
        values: initial,
    }]);

    let _ = timeline
        .send(RoomMessageEventContent::text_plain("will fail").into())
        .await;

    // The failure arrives after the local echo. Read the stream for a few seconds.
    let mut variants = Vec::new();
    let mut saw_failed = false;
    for _ in 0..40 {
        if let Ok(Some(batch)) =
            tokio::time::timeout(std::time::Duration::from_millis(100), stream.next()).await
        {
            variants.extend(batch.iter().map(variant));
            log.apply(batch);
        }
        saw_failed = (0..log.len())
            .filter_map(|i| log.model().item(i).and_downcast::<TimelineItemObject>())
            .any(|obj| obj.send_status() == super::SendStatus::FailedRecoverable);
        if saw_failed {
            break;
        }
    }

    assert!(saw_failed, "failed-recoverable echo (diffs {variants:?})");
    assert!(
        !variants
            .iter()
            .any(|v| matches!(*v, "Remove" | "Clear" | "Truncate")),
        "failed send keeps item: {variants:?}"
    );
}

#[async_test]
async fn test_thread_counts_unbundled_reply() {
    let root_id = event_id!("$computed-root:localhost");
    let reply_id = event_id!("$computed-reply:localhost");
    let items = timeline_items(|b| {
        let f = EventFactory::new();
        b.add_timeline_event(f.text_msg("thread root").sender(*ALICE).event_id(root_id))
            .add_timeline_event(
                f.text_msg("a reply")
                    .sender(*BOB)
                    .event_id(reply_id)
                    .in_thread(root_id, reply_id),
            )
    })
    .await;

    let root = first_message(&items);
    assert_eq!(root.event_id(), root_id.to_string());
    assert_eq!(root.reply_count(), 1, "summary computed locally");
    assert_eq!(root.thread_preview(), "a reply");
}

#[async_test]
async fn test_thread_count_drops_after_redaction() {
    let room_id = room_id!("!test:localhost");
    let thread_root_id = event_id!("$redacted-root:localhost");
    let reply_id = event_id!("$redacted-reply:localhost");
    let f = EventFactory::new();
    let (server, client, timeline) = synced_timeline(false, |b| {
        b.add_timeline_event(
            f.text_msg("thread root")
                .sender(*ALICE)
                .event_id(thread_root_id),
        )
        .add_timeline_event(
            f.text_msg("a reply")
                .sender(*BOB)
                .event_id(reply_id)
                .in_thread(thread_root_id, reply_id),
        )
    })
    .await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    assert_eq!(first_message(&items).reply_count(), 1);

    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(f.redaction(reply_id).sender(*BOB)),
        )
        .await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    let thread_root = first_message(&items);
    assert_eq!(thread_root.event_id(), thread_root_id.to_string());
    assert_eq!(thread_root.reply_count(), 0, "redacted reply uncounted");
}

#[async_test]
async fn test_thread_count_rises_live_reply() {
    let room_id = room_id!("!test:localhost");
    let thread_root_id = event_id!("$live-root:localhost");
    let reply_id = event_id!("$live-reply:localhost");
    let f = EventFactory::new();
    let (server, client, timeline) = synced_timeline(false, |b| {
        b.add_timeline_event(
            f.text_msg("thread root")
                .sender(*ALICE)
                .event_id(thread_root_id),
        )
    })
    .await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    assert_eq!(first_message(&items).reply_count(), 0);

    server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(
                f.text_msg("a reply")
                    .sender(*BOB)
                    .event_id(reply_id)
                    .in_thread(thread_root_id, reply_id),
            ),
        )
        .await;
    let items: Vec<_> = timeline.items().await.into_iter().collect();
    let thread_root = first_message(&items);
    assert_eq!(thread_root.event_id(), thread_root_id.to_string());
    assert_eq!(thread_root.reply_count(), 1, "updates without poll");
    assert_eq!(thread_root.thread_preview(), "a reply");
}

// The reset and the new value must not notify separately.
#[async_test]
async fn test_repopulate_notifies_once() {
    use gtk::prelude::*;

    let items = one_event(EventFactory::new().text_msg("hi").sender(*ALICE)).await;
    let index = items
        .iter()
        .position(|item| TimelineItemObject::new(item).kind() == ItemKind::Message)
        .expect("a message item");
    let msg = TimelineItemObject::new(&items[index]);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    msg.connect_notify_local(Some("sender-id"), move |item, _| {
        log.borrow_mut().push(item.sender_id());
    });

    msg.update(&items[index]);

    assert_eq!(*seen.borrow(), [msg.sender_id()], "one notify, final value");
}

// A bound row learns about a failed edit or deletion from the `send-stalled` notification.
#[async_test]
async fn test_unchanged_update_notifies_send_line() {
    use gtk::prelude::*;

    let items = one_event(EventFactory::new().text_msg("hi").sender(*ALICE)).await;
    let index = items
        .iter()
        .position(|item| TimelineItemObject::new(item).kind() == ItemKind::Message)
        .expect("a message item");
    let msg = TimelineItemObject::new(&items[index]);
    let revision = msg.revision();
    let stalled = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = stalled.clone();
    msg.connect_notify_local(Some("send-stalled"), move |_, _| {
        count.set(count.get() + 1);
    });

    let mask = msg.update(&items[index]);

    assert!(!mask.content() && !mask.visibility());
    assert_eq!(msg.revision(), revision, "no content change, no revision");
    assert_eq!(stalled.get(), 1, "refresh every update");
}
