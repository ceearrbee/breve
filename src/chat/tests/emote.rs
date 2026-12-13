//! `m.emote` (`/me`) on its row. The item wraps a real SDK event, so the row sees an action.

use adw::subclass::prelude::*;
use gtk::prelude::*;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;

use super::row_for;
use crate::models::{ItemKind, TimelineItemObject};

pub(super) fn item_of_event(content: RoomMessageEventContent, sender: &str) -> TimelineItemObject {
    use crate::support::test_users::ALICE;
    use matrix_sdk_test::event_factory::EventFactory;

    let items = glib::MainContext::new().block_on(crate::test_support::on_runtime(async move {
        let (_server, _client, timeline) = crate::test_support::synced_timeline(false, |b| {
            b.add_timeline_event(EventFactory::new().event(content).sender(*ALICE))
        })
        .await;
        crate::test_support::items_with_events(&timeline, 1).await
    }));
    let item = items
        .iter()
        .map(TimelineItemObject::new)
        .find(|item| item.kind() == ItemKind::Message)
        .expect("a message item");
    item.set_sender(sender);
    item
}

// `at` must be on a character boundary.
fn char_at(text: &str, at: u32) -> Option<char> {
    let at = usize::try_from(at).ok()?;
    text.get(at..)?.chars().next()
}

// The prefix shifts the label text, and each avatar shape must still sit on its placeholder.
#[test]
fn emote_mention_avatar_uses_placeholder() {
    skip_without_gtk!();
    let item = item_of_event(
        RoomMessageEventContent::emote_html(
            "waves at Bob",
            r#"waves at <a href="https://matrix.to/#/@bob:example.org">Bob</a>"#,
        ),
        "Ana",
    );
    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    let text = imp.body_label.text();
    assert!(text.starts_with("* Ana waves at "), "{text}");
    let mention_avatars = imp.mention_avatars.borrow().clone();
    assert_eq!(mention_avatars.len(), 1, "avatar per mention");
    assert_eq!(
        char_at(&text, mention_avatars[0].index),
        Some('\u{202F}'),
        "avatar placeholder in {text:?}"
    );
}

#[test]
fn action_text_leads_with_name() {
    skip_without_gtk!();
    let item = item_of_event(RoomMessageEventContent::emote_plain("a < b & c"), "A&B");
    let row = row_for(&item);
    crate::test_support::pump();
    let label = &row.imp().body_label;
    assert_eq!(label.text(), "* A&B a < b & c");
    assert!(label.uses_markup(), "italic lead");
    assert!(label.label().starts_with("<i>"), "{}", label.label());
}

#[test]
fn emote_body_links_survive() {
    skip_without_gtk!();
    let item = item_of_event(
        RoomMessageEventContent::emote_plain("reads https://a.test/x?y=1&z=2 now"),
        "Ana",
    );
    let row = row_for(&item);
    crate::test_support::pump();
    let label = &row.imp().body_label;
    assert_eq!(label.text(), "* Ana reads https://a.test/x?y=1&z=2 now");
    assert!(
        label
            .label()
            .contains(r#"<a href="https://a.test/x?y=1&amp;z=2">"#),
        "{}",
        label.label()
    );
}

#[test]
fn reveal_spoiler_leaves_action_prefix() {
    skip_without_gtk!();
    let item = item_of_event(
        RoomMessageEventContent::emote_html(
            "hides a secret",
            "hides <span data-mx-spoiler>a secret</span>",
        ),
        "Ana",
    );
    let row = row_for(&item);
    crate::test_support::pump();
    let label = &row.imp().body_label;
    assert!(label.text().starts_with("* Ana hides "), "{}", label.text());

    row.reveal_spoilers();
    let text = label.text();
    assert!(text.starts_with("* Ana hides "), "{text}");
    assert!(text.contains("a secret"), "{text}");
    assert!(label.label().starts_with("<i>"), "{}", label.label());
}

#[test]
fn action_around_code_has_lead() {
    skip_without_gtk!();
    let item = item_of_event(
        RoomMessageEventContent::emote_plain("shows this\n```\nlet x = 1;\n```"),
        "Ana",
    );
    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert_eq!(imp.body_label.text(), "* Ana shows this");
    assert!(imp.body_label.get_visible());
    let extras = row.built_extras().expect("built for the code");
    assert!(extras.code_expander.get_visible());
}

#[test]
fn code_only_action_hides_label() {
    skip_without_gtk!();
    let item = item_of_event(
        RoomMessageEventContent::emote_plain("```\nlet x = 1;\n```"),
        "Ana",
    );
    let row = row_for(&item);
    crate::test_support::pump();
    assert!(!row.imp().body_label.get_visible());
}

// A bare `/me` has no text, so the row shows the sender's name instead of a blank line.
#[test]
fn wordless_action_shows_prefix() {
    skip_without_gtk!();
    let item = item_of_event(RoomMessageEventContent::emote_plain(""), "Ana");
    let row = row_for(&item);
    crate::test_support::pump();
    let label = &row.imp().body_label;
    assert!(label.get_visible(), "lead shown");
    assert_eq!(label.text(), "* Ana ");
}

#[test]
fn quote_only_action_hides_label() {
    skip_without_gtk!();
    let item = item_of_event(RoomMessageEventContent::emote_plain("> a quote"), "Ana");
    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(imp.quote_block.get_visible(), "the quote shows");
    assert!(!imp.body_label.get_visible(), "no lead under quote");
}
