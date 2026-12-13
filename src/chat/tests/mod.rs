//! Unit tests for the chat view, one module per subject, plus shared fixtures.

mod account_name;
mod completion;
mod composer;
mod composer_focus;
mod composer_keys;
mod drafts;
mod earlier_room;
mod emote;
mod extras;
mod list_row;
mod media;
mod mention_avatars;
mod missing_media;
mod notice;
mod owned_keys;
mod picker;
mod players;
mod quote_header;
mod quote_jump;
mod reactions;
mod remote_text;
mod reply;
// `mallinfo2` is glibc only.
#[cfg(target_env = "gnu")]
mod row_cost;
mod row_geometry;
mod row_power;
mod rows;
mod short_screen;
mod slash;
mod tab_grid;
mod trust;
mod view;
mod warm;

use super::{
    actions_visible, can_end_poll, compose_outcome, typing_text, ComposeOutcome,
    TimelineEventItemId,
};

// Joined rooms, one per `ids` entry. Hold the first value, which owns the mock homeserver.
fn mock_rooms(ids: &[&'static str]) -> (impl Sized, Vec<crate::models::RoomObject>) {
    let context = glib::MainContext::new();
    let ids = ids.to_vec();
    let (server, rooms) = context.block_on(crate::test_support::on_runtime(async move {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let mut rooms = Vec::new();
        for id in ids {
            let id = matrix_sdk::ruma::RoomId::parse(id).expect("room id");
            rooms.push(server.sync_joined_room(&client, &id).await);
        }
        (server, rooms)
    }));
    let rooms = rooms.iter().map(crate::models::RoomObject::new).collect();
    (server, rooms)
}

fn an_id() -> TimelineEventItemId {
    TimelineEventItemId::TransactionId(matrix_sdk::ruma::TransactionId::new())
}

fn composer_is_empty(view: &super::ChatView) -> bool {
    use adw::subclass::prelude::*;
    use gtk::prelude::*;
    let buffer = view.imp().message_entry.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .is_empty()
}

// Next queued command that isn't `Typing`, as the composer sends one on each text change.
fn next_non_typing(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<super::TimelineCommand>,
) -> super::TimelineCommand {
    loop {
        match rx.try_recv() {
            Ok(super::TimelineCommand::Typing(_)) => {}
            Ok(command) => return command,
            Err(error) => panic!("expected a command, got {error:?}"),
        }
    }
}

/// Counts `Signal::DraftChanged` emissions while the returned application and label are alive.
/// The default application is only a weak pointer, so the caller must keep it.
pub(super) fn count_draft_changes() -> (
    crate::application::MatrixClientApplication,
    gtk::Label,
    std::rc::Rc<std::cell::Cell<u32>>,
) {
    let app = crate::application::MatrixClientApplication::new(
        "io.github.ceearrbee.Breve.Test",
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    gtk::gio::prelude::ApplicationExt::set_default(&app);
    let owner = gtk::Label::new(None);
    let heard = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = heard.clone();
    crate::application::listen(
        &owner,
        crate::application::Signal::DraftChanged,
        move || {
            counter.set(counter.get() + 1);
        },
    );
    (app, owner, heard)
}

pub(super) fn view_with_command() -> (
    super::ChatView,
    tokio::sync::mpsc::UnboundedReceiver<super::TimelineCommand>,
) {
    use adw::subclass::prelude::*;

    let view = super::ChatView::default();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    view.imp().command.replace(Some(tx));
    (view, rx)
}

fn item_of(kind: crate::models::ItemKind) -> crate::models::TimelineItemObject {
    let item: crate::models::TimelineItemObject = glib::Object::new();
    item.set_kind(kind);
    item
}

fn row_for(item: &crate::models::TimelineItemObject) -> super::row::ChatRow {
    let row = super::row::ChatRow::default();
    row.bind_item(item, None);
    row
}

fn slash_action(s: &str) -> crate::chat::slash::SlashAction {
    use crate::chat::slash::{parse_slash, SlashResult};
    match parse_slash(s) {
        Some(SlashResult::Action(a)) => a,
        other => panic!("expected action, got {other:?}"),
    }
}

fn settle_until(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..400 {
        crate::test_support::pump();
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    false
}

pub(crate) fn solid_paintable(width: i32, height: i32) -> gtk::gdk::Paintable {
    use gtk::prelude::*;

    let stride = usize::try_from(width * 3).expect("positive stride");
    let rows = usize::try_from(height).expect("positive height");
    let bytes = glib::Bytes::from_owned(vec![0u8; stride * rows]);
    gtk::gdk::MemoryTexture::new(
        width,
        height,
        gtk::gdk::MemoryFormat::R8g8b8,
        &bytes,
        stride,
    )
    .upcast()
}

fn a_sticker() -> crate::chat::stickers::Sticker {
    use matrix_sdk::ruma::events::room::ImageInfo;

    crate::chat::stickers::Sticker {
        body: "party".to_owned(),
        url: matrix_sdk::ruma::OwnedMxcUri::from("mxc://example.org/StIcKeR".to_owned()),
        info: ImageInfo::new(),
    }
}

// A 2x2, two-frame, 30 ms GIF, which is enough for a non-static animation.
const GIF_FIXTURE: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0xff, 0x0b, 0x4e, 0x45, 0x54, 0x53,
    0x43, 0x41, 0x50, 0x45, 0x32, 0x2e, 0x30, 0x03, 0x01, 0x00, 0x00, 0x00, 0x21, 0xf9, 0x04, 0x00,
    0x03, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x00, 0x08, 0x06,
    0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0x00, 0x21, 0xf9, 0x04, 0x01, 0x03, 0x00, 0x01, 0x00, 0x2c,
    0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x06, 0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0x00, 0x3b,
];

fn paused_animation() -> crate::models::AnimatedPaintable {
    use gtk::prelude::*;

    let paintable = glib::MainContext::default()
        .block_on(crate::models::animated_paintable_from_bytes(
            glib::Bytes::from_static(GIF_FIXTURE),
            false,
        ))
        .expect("the fixture is an animated GIF");
    paintable
        .downcast::<crate::models::AnimatedPaintable>()
        .expect("an animation decodes to an AnimatedPaintable")
}
