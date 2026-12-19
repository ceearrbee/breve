use crate::support::test_users::{ALICE, BOB};
use matrix_sdk::ruma::events::room::message::{
    FileMessageEventContent, FormattedBody, MessageType, RoomMessageEventContent,
};
use matrix_sdk::ruma::{event_id, mxc_uri};
use matrix_sdk_test::async_test;
use matrix_sdk_test::event_factory::EventFactory;

use super::sdk::{first_message, one_event, timeline_items_in};

#[async_test]
async fn test_formatted_caption_renders_links() {
    let items = one_event(
        EventFactory::new()
            .image(
                "lake.jpg".to_owned(),
                mxc_uri!("mxc://localhost/lake").to_owned(),
            )
            .caption(
                Some("the lake".to_owned()),
                Some(FormattedBody::html(
                    r#"the <a href="https://lake.example">lake</a>"#,
                )),
            )
            .sender(*ALICE),
    )
    .await;
    assert_eq!(
        first_message(&items).rendered_markup(),
        r#"the <a href="https://lake.example">lake</a> (lake.example)"#
    );
}

#[async_test]
async fn test_file_name_precedes_formatted_caption() {
    let mut content = FileMessageEventContent::plain(
        "see this".to_owned(),
        mxc_uri!("mxc://localhost/notes").to_owned(),
    );
    content.filename = Some("notes.txt".to_owned());
    content.formatted = Some(FormattedBody::html("see <b>this</b>"));
    let items = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::new(MessageType::File(content)))
            .sender(*ALICE),
    )
    .await;
    let markup = first_message(&items).rendered_markup();
    assert!(markup.starts_with("📎 notes.txt"), "{markup}");
    assert!(markup.ends_with("see <b>this</b>"), "{markup}");
}

#[async_test]
async fn test_reply_quote_links_and_escapes() {
    let quoted = event_id!("$quoted:example.org");
    let items = Box::pin(timeline_items_in(false, |builder| {
        let factory = EventFactory::new();
        builder
            .add_timeline_event(
                factory
                    .text_msg("a < b, see www.example.org")
                    .sender(*BOB)
                    .event_id(quoted),
            )
            .add_timeline_event(factory.text_msg("yes").sender(*ALICE).reply_to(quoted))
    }))
    .await;
    let reply = items
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| event.content().in_reply_to().is_some())
        .map(|event| super::super::mapping::reply_quote(event.content()))
        .expect("the reply is in the timeline");
    let quote = reply.expect("the quoted event is in the timeline");
    assert!(
        quote.ends_with(r#": a &lt; b, see <a href="https://www.example.org">www.example.org</a>"#),
        "{quote}"
    );
}

#[async_test]
async fn test_reply_quote_names_image() {
    let quoted = event_id!("$picture:example.org");
    let items = Box::pin(timeline_items_in(false, |builder| {
        let factory = EventFactory::new();
        builder
            .add_timeline_event(
                factory
                    .image(
                        "lake.jpg".to_owned(),
                        mxc_uri!("mxc://localhost/lake").to_owned(),
                    )
                    .sender(*BOB)
                    .event_id(quoted),
            )
            .add_timeline_event(factory.text_msg("nice").sender(*ALICE).reply_to(quoted))
    }))
    .await;
    let reply = items
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| event.content().in_reply_to().is_some())
        .expect("the reply is in the timeline");
    let details = reply.content().in_reply_to().expect("a reply");
    assert_eq!(details.event_id, quoted, "quote target");
    let quote = super::super::mapping::reply_quote(reply.content()).expect("a quote");
    assert!(quote.ends_with("lake.jpg"), "{quote}");
}

#[async_test]
async fn test_emote_is_action() {
    let emote = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::emote_plain("is going"))
            .sender(*ALICE),
    )
    .await;
    assert!(first_message(&emote).is_emote());
    let text = one_event(EventFactory::new().text_msg("is going").sender(*ALICE)).await;
    assert!(!first_message(&text).is_emote());
}

#[async_test]
async fn test_action_reply_quote_is_action() {
    let quoted = event_id!("$action:example.org");
    let items = Box::pin(timeline_items_in(false, |builder| {
        let factory = EventFactory::new();
        builder
            .add_timeline_event(factory.emote("waves <hi>").sender(*BOB).event_id(quoted))
            .add_timeline_event(factory.text_msg("hello").sender(*ALICE).reply_to(quoted))
    }))
    .await;
    let reply = items
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| event.content().in_reply_to().is_some())
        .expect("the reply is in the timeline");
    let quote = super::super::mapping::reply_quote(reply.content()).expect("a quote");
    // Bob wrote the action and Alice replied. The profile isn't loaded. The name
    // is the local part of Bob's ID.
    assert_eq!(
        quote, "↩ * bob waves &lt;hi&gt;",
        "quote names original sender"
    );
}

#[async_test]
async fn test_thread_preview_action_form() {
    let items = Box::pin(timeline_items_in(false, |builder| {
        let factory = EventFactory::new();
        let latest = factory
            .emote("waves")
            .sender(*BOB)
            .server_ts(1_700_000_000_000_u64)
            .into_raw_sync()
            .cast_unchecked();
        builder.add_timeline_event(
            factory
                .text_msg("thread root")
                .sender(*ALICE)
                .event_id(event_id!("$root:example.org"))
                .with_bundled_thread_summary(latest, 1, false),
        )
    }))
    .await;
    // Bob sent the reply and Alice sent the root. The name is Bob's ID.
    assert_eq!(
        first_message(&items).thread_preview(),
        format!("* {} waves", BOB.as_str()),
        "preview names reply sender"
    );
}

#[async_test]
async fn test_line_uses_action_for_emote() {
    let emote = one_event(EventFactory::new().emote("is going").sender(*ALICE)).await;
    let emote = first_message(&emote);
    let line = emote.with_action("is going");
    assert_eq!(line, format!("* {} is going", emote.sender()));
    let text = one_event(EventFactory::new().text_msg("is going").sender(*ALICE)).await;
    assert_eq!(first_message(&text).with_action("is going"), "is going");
}

#[async_test]
async fn test_notice_is_marked() {
    let notice = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::notice_plain("Backup done"))
            .sender(*ALICE),
    )
    .await;
    assert!(first_message(&notice).is_notice());
    let text = one_event(EventFactory::new().text_msg("Backup done").sender(*ALICE)).await;
    assert!(!first_message(&text).is_notice());
    let emote = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::emote_plain("is done"))
            .sender(*ALICE),
    )
    .await;
    assert!(!first_message(&emote).is_notice());
}

#[async_test]
async fn test_server_notice_links_admin_contact() {
    use matrix_sdk::ruma::events::room::message::{
        LimitType, ServerNoticeMessageEventContent, ServerNoticeType,
    };
    let mut content = ServerNoticeMessageEventContent::new(
        "This server has hit its monthly active user limit.".to_owned(),
        ServerNoticeType::UsageLimitReached,
    );
    content.admin_contact = Some("mailto:admin@example.org".to_owned());
    content.limit_type = Some(LimitType::MonthlyActiveUser);
    let items = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::new(MessageType::ServerNotice(
                content,
            )))
            .sender(*ALICE),
    )
    .await;
    let notice = first_message(&items);
    assert!(notice.is_notice());
    let markup = notice.rendered_markup();
    assert!(markup.contains("monthly active user limit"), "{markup}");
    assert!(
        markup.contains(r#"<a href="mailto:admin@example.org">admin@example.org</a>"#),
        "{markup}"
    );

    let plain = ServerNoticeMessageEventContent::new(
        "Maintenance at noon".to_owned(),
        ServerNoticeType::from("m.server_notice.maintenance"),
    );
    let items = one_event(
        EventFactory::new()
            .event(RoomMessageEventContent::new(MessageType::ServerNotice(
                plain,
            )))
            .sender(*ALICE),
    )
    .await;
    assert!(first_message(&items).is_notice());
    assert_eq!(first_message(&items).body(), "Maintenance at noon");
}

// Italic and bold show as formatting, but the Markdown marks of the plain body don't.
#[async_test]
async fn test_reply_quote_maps_emphasis() {
    let quoted = event_id!("$formatted:example.org");
    let items = Box::pin(timeline_items_in(false, |builder| {
        let factory = EventFactory::new();
        builder
            .add_timeline_event(
                factory
                    .text_html(
                        "_soft_ and **loud**",
                        "<em>soft</em> and <strong>loud</strong>",
                    )
                    .sender(*BOB)
                    .event_id(quoted),
            )
            .add_timeline_event(factory.text_msg("yes").sender(*ALICE).reply_to(quoted))
    }))
    .await;
    let quote = items
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| event.content().in_reply_to().is_some())
        .and_then(|event| super::super::mapping::reply_quote(event.content()))
        .expect("a quote");
    assert!(quote.ends_with(": <i>soft</i> and <b>loud</b>"), "{quote}");
    assert!(!quote.contains('_') && !quote.contains("**"), "{quote}");
}

// The quoted message can be any size, and the quote line shows only one row of it.
#[async_test]
async fn test_long_reply_quote_is_cut() {
    let quoted = event_id!("$long:example.org");
    let long = "word ".repeat(20_000);
    let items = Box::pin(timeline_items_in(false, |builder| {
        let factory = EventFactory::new();
        builder
            .add_timeline_event(factory.text_msg(long.clone()).sender(*BOB).event_id(quoted))
            .add_timeline_event(factory.text_msg("ok").sender(*ALICE).reply_to(quoted))
    }))
    .await;
    let quote = items
        .iter()
        .filter_map(|item| item.as_event())
        .find(|event| event.content().in_reply_to().is_some())
        .and_then(|event| super::super::mapping::reply_quote(event.content()))
        .expect("a quote");
    let limit = 600;
    assert!(quote.chars().count() <= limit, "{}", quote.chars().count());
    assert!(quote.ends_with('…'), "the cut shows");
}
