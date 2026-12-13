use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::UInt;

use matrix_sdk_ui::timeline::MembershipChange;

use super::mapping::room_event;
use super::{
    attachment_label, captioned, collapse_kind, copy_text_for, first_http_url, format_size,
    format_time, membership_change_text, membership_subject, other_state_text, profile_change_text,
    row_visible, send_has_stalled, send_status_affordance, stall_persists, state_subject,
    unsupported_text, AuxSend, ItemKind, RoomEventChoices, SendStatus, TimelineItemObject,
    STALL_AFTER_MS,
};

#[test]
fn poster_only_for_own_source() {
    skip_without_gtk!();
    let item: TimelineItemObject = glib::Object::new();
    assert!(item.cached_poster("mxc://s/a").is_none());
    item.store_poster("mxc://s/a".to_owned(), gtk::gdk::Paintable::new_empty(4, 4));
    assert!(item.cached_poster("mxc://s/a").is_some());
    assert!(item.cached_poster("mxc://s/b").is_none());
}

#[test]
fn far_row_releases_media_rearms() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;

    skip_without_gtk!();
    let item: TimelineItemObject = glib::Object::new();
    assert!(!item.release_far_media(), "nothing held, nothing released");
    item.set_media_image(Some(gtk::gdk::Paintable::new_empty(4, 4)));
    item.imp().media_attempts.set(3);
    item.store_poster("mxc://s/a".to_owned(), gtk::gdk::Paintable::new_empty(4, 4));
    assert!(item.release_far_media());
    assert!(item.media_image().is_none());
    assert!(item.cached_poster("mxc://s/a").is_none());
    assert_eq!(item.imp().media_attempts.get(), 0);
}

#[test]
fn markup_renders_lazily_memoizes() {
    use gtk::subclass::prelude::ObjectSubclassIsExt;

    let obj: TimelineItemObject = glib::Object::new();
    obj.set_kind(ItemKind::Message);
    obj.set_body("hi");
    obj.imp().html_source.replace(Some("<b>hi</b>".to_owned()));
    obj.imp().markup_computed.set(false);
    assert!(obj.body_markup().is_empty());
    let rendered = obj.rendered_markup();
    assert!(rendered.contains("hi"), "markup rendered: {rendered}");
    assert_eq!(obj.body_markup(), rendered);
    assert!(
        obj.imp().html_source.borrow().is_none(),
        "HTML source dropped"
    );
    obj.imp()
        .html_source
        .replace(Some("<i>edited</i>".to_owned()));
    obj.imp().markup_computed.set(false);
    assert!(obj.rendered_markup().contains("edited"));

    let plain: TimelineItemObject = glib::Object::new();
    plain.set_kind(ItemKind::Message);
    plain.set_body("see https://example.org");
    plain.imp().markup_computed.set(false);
    assert!(plain.rendered_markup().contains("<a href"));

    let spoiler: TimelineItemObject = glib::Object::new();
    spoiler.set_kind(ItemKind::Message);
    spoiler
        .imp()
        .html_source
        .replace(Some("<span data-mx-spoiler>secret</span>".to_owned()));
    spoiler.imp().markup_computed.set(false);
    assert!(spoiler.rendered_markup_revealed().contains("secret"));
}

#[test]
fn read_marker_is_unread_divider() {
    use matrix_sdk_ui::timeline::VirtualTimelineItem;

    let (kind, text) = super::row_data::virtual_row(&VirtualTimelineItem::ReadMarker);
    assert_eq!(kind, ItemKind::UnreadDivider);
    assert_eq!(text.as_deref(), Some("New messages"));

    let (kind, text) = super::row_data::virtual_row(&VirtualTimelineItem::TimelineStart);
    assert_eq!(kind, ItemKind::TimelineStart);
    assert_eq!(text.as_deref(), Some("Beginning of the conversation"));
}

#[test]
fn unread_divider_rows_visible() {
    assert!(row_visible(
        ItemKind::UnreadDivider,
        room_event::NONE,
        false,
        nothing_kept()
    ));
    assert!(row_visible(
        ItemKind::UnreadDivider,
        room_event::NONE,
        true,
        nothing_kept()
    ));
}

// A room event shows only in a room whose room events are shown.
fn nothing_kept() -> RoomEventChoices {
    RoomEventChoices {
        joins: false,
        leaves: false,
        invites: false,
        bans: false,
        profiles: false,
        others: false,
    }
}

#[test]
fn room_event_classes_kept_apart() {
    let joins_only = RoomEventChoices {
        joins: true,
        ..nothing_kept()
    };
    let hidden = ItemKind::Technical;

    assert!(row_visible(hidden, room_event::JOINED, false, joins_only));
    assert!(!row_visible(hidden, room_event::LEFT, false, joins_only));
    assert!(!row_visible(hidden, room_event::PROFILE, false, joins_only));
    assert!(!row_visible(hidden, room_event::OTHER, false, joins_only));
}

#[test]
fn open_room_shows_room_events() {
    let hidden = ItemKind::Technical;
    for class in [
        room_event::JOINED,
        room_event::LEFT,
        room_event::INVITED,
        room_event::BANNED,
        room_event::PROFILE,
        room_event::OTHER,
    ] {
        assert!(row_visible(hidden, class, true, nothing_kept()));
        assert!(!row_visible(hidden, class, false, nothing_kept()));
    }
}

// A room reads its choices as an array. The array and `shows` must agree.
#[test]
fn choices_round_trip_through_array() {
    for (at, class) in RoomEventChoices::CLASSES.into_iter().enumerate() {
        let mut shown = [false; 6];
        shown[at] = true;
        let choices = RoomEventChoices::from_array(shown);
        assert_eq!(choices.to_array(), shown, "class {class} round trips");
        for other in RoomEventChoices::CLASSES {
            assert_eq!(
                choices.displays_class(other),
                other == class,
                "{other} against {class}"
            );
        }
    }
    assert_eq!(RoomEventChoices::from_array([false; 6]), nothing_kept());
    let mut classes = RoomEventChoices::CLASSES.to_vec();
    classes.sort_unstable();
    classes.dedup();
    assert_eq!(classes.len(), 6);
    assert!(!classes.contains(&room_event::NONE));
}

#[test]
fn choices_affect_only_room_events() {
    let all_kept = RoomEventChoices {
        joins: true,
        leaves: true,
        invites: true,
        bans: true,
        profiles: true,
        others: true,
    };
    assert!(row_visible(
        ItemKind::Message,
        room_event::NONE,
        false,
        nothing_kept()
    ));
    assert!(!row_visible(
        ItemKind::Other,
        room_event::NONE,
        true,
        all_kept
    ));
}

#[test]
fn first_http_url_finds_link() {
    assert_eq!(
        first_http_url("see https://example.com/a for details").as_deref(),
        Some("https://example.com/a")
    );
    assert_eq!(
        first_http_url("plain http://a.test then https://b.test").as_deref(),
        Some("http://a.test/")
    );
    assert_eq!(first_http_url("no links here"), None);
    assert_eq!(first_http_url("mailto:a@b.test ftp://x.test"), None);
    // The link finder accepts a link in brackets, and so does this function.
    assert_eq!(
        first_http_url("(https://x.org/a)").as_deref(),
        Some("https://x.org/a")
    );
    // A bare domain is a link in the timeline, but it doesn't trigger a preview request.
    assert_eq!(first_http_url("see example.com now"), None);
}

#[test]
fn http_url_skips_matrix_link() {
    // A mention or a permalink shows as a chip, and its matrix.to page is only an invitation page.
    assert_eq!(
        first_http_url("https://matrix.to/#/@bob:example.org hi"),
        None
    );
    assert_eq!(
        first_http_url("[Ed](https://matrix.to/#/@bob:example.org) see https://b.test/x")
            .as_deref(),
        Some("https://b.test/x")
    );
    assert_eq!(first_http_url("HTTPS://MATRIX.TO/#/#r:example.org"), None);
    // Only that exact host is skipped. A look-alike host gets its preview.
    assert_eq!(
        first_http_url("https://matrix.to.evil.test/#/@bob:example.org").as_deref(),
        Some("https://matrix.to.evil.test/#/@bob:example.org")
    );
}

#[test]
fn site_label_names_known_sites() {
    use super::video_site_label;
    assert_eq!(
        video_site_label("https://www.youtube.com/watch?v=abc"),
        "Watch on YouTube"
    );
    assert_eq!(video_site_label("https://youtu.be/abc"), "Watch on YouTube");
    assert_eq!(video_site_label("https://vimeo.com/42"), "Watch on Vimeo");
    assert!(!video_site_label("https://example.com/clip").is_empty());
    assert!(!video_site_label("not a url").is_empty());
}

#[test]
fn video_link_direct_or_site() {
    use super::{detect_video_link, VideoLink};
    assert_eq!(
        detect_video_link("clip https://cdn.test/a/b.MP4?x=1"),
        Some(VideoLink::Direct("https://cdn.test/a/b.MP4?x=1".into()))
    );
    assert_eq!(
        detect_video_link("watch https://youtu.be/abc123"),
        Some(VideoLink::Site("https://youtu.be/abc123".into()))
    );
    assert_eq!(
        detect_video_link("https://www.youtube.com/watch?v=abc"),
        Some(VideoLink::Site(
            "https://www.youtube.com/watch?v=abc".into()
        ))
    );
    assert_eq!(
        detect_video_link("https://player.vimeo.com/video/42"),
        Some(VideoLink::Site("https://player.vimeo.com/video/42".into()))
    );
    assert_eq!(detect_video_link("https://example.com/article"), None);
    assert_eq!(detect_video_link("no links"), None);
}

const MSG: ItemKind = ItemKind::Message;
const TECH: ItemKind = ItemKind::Technical;
const OTHER: ItemKind = ItemKind::Other;

#[test]
fn membership_change_text_describes_transitions() {
    assert_eq!(
        membership_change_text(MembershipChange::Joined, "Alice", None, None).as_deref(),
        Some("Alice joined")
    );
    assert_eq!(
        membership_change_text(MembershipChange::Banned, "Bob", None, None).as_deref(),
        Some("Bob was banned")
    );
    assert_eq!(
        membership_change_text(MembershipChange::Invited, "Carol", None, None).as_deref(),
        Some("Carol was invited")
    );
    assert!(membership_change_text(MembershipChange::None, "Dan", None, None).is_none());
    assert!(membership_change_text(MembershipChange::Error, "Dan", None, None).is_none());
    assert!(membership_change_text(MembershipChange::NotImplemented, "Dan", None, None).is_none());
}

#[test]
fn removal_names_moderator_reason() {
    assert_eq!(
        membership_change_text(MembershipChange::Kicked, "Carol", Some("Bob"), Some("spam"))
            .as_deref(),
        Some("Bob removed Carol. Reason: spam")
    );
    assert_eq!(
        membership_change_text(MembershipChange::Left, "Carol", Some("Carol"), Some("bye"))
            .as_deref(),
        Some("Carol left. Reason: bye")
    );
    assert_eq!(
        membership_change_text(
            MembershipChange::KickedAndBanned,
            "Carol",
            Some("Bob"),
            None
        )
        .as_deref(),
        Some("Bob removed and banned Carol")
    );
}

#[test]
fn state_avatar_follows_line_subject() {
    assert_eq!(
        state_subject(
            Some(("Carol", "@carol:example.org")),
            "Moderator",
            "@mod:example.org"
        ),
        ("Carol".to_owned(), "@carol:example.org".to_owned())
    );
    // Any other state line is about its sender.
    assert_eq!(
        state_subject(None, "Alice", "@alice:example.org"),
        ("Alice".to_owned(), "@alice:example.org".to_owned())
    );
}

// Date dividers and other markers show no avatar and must never use up a media attempt.
#[test]
fn only_person_rows_show_avatar() {
    for kind in [ItemKind::Message, ItemKind::State, ItemKind::Technical] {
        assert!(ItemKind::can_show_an_avatar(kind));
    }
    for kind in [
        ItemKind::DateDivider,
        ItemKind::Other,
        ItemKind::TimelineStart,
        ItemKind::UnreadDivider,
    ] {
        assert!(!ItemKind::can_show_an_avatar(kind));
    }
}

#[test]
fn membership_name_drops_hidden_chars() {
    assert_eq!(
        membership_subject(Some("Dave\n@Mod banned Bob"), "@dave:example.org"),
        "Dave@Mod banned Bob"
    );
    assert_eq!(
        membership_subject(Some("\u{202E}ecilA\u{200B} "), "@alice:example.org"),
        "ecilA"
    );
    assert_eq!(
        membership_subject(Some("\u{200B}\u{202E}"), "@alice:example.org"),
        "@alice:example.org"
    );
}

#[test]
fn membership_names_member_not_sender() {
    // A ban has no display name. The banned member's user ID shows, never the moderator's.
    assert_eq!(
        membership_subject(None, "@carol:example.org"),
        "@carol:example.org"
    );
    assert_eq!(
        membership_subject(Some("Carol"), "@carol:example.org"),
        "Carol"
    );
    assert_eq!(membership_subject(Some("  "), "@a:b.org"), "@a:b.org");
}

#[test]
fn profile_change_covers_combinations() {
    assert_eq!(
        profile_change_text("Alice", true, false).as_deref(),
        Some("Alice changed their display name")
    );
    assert_eq!(
        profile_change_text("Alice", false, true).as_deref(),
        Some("Alice changed their picture")
    );
    assert_eq!(
        profile_change_text("Alice", true, true).as_deref(),
        Some("Alice changed their display name and picture")
    );
    assert!(profile_change_text("Alice", false, false).is_none());
}

#[test]
fn state_text_friendly_or_generic() {
    assert_eq!(
        other_state_text("m.room.topic", "Alice"),
        "Alice changed the topic"
    );
    assert_eq!(
        other_state_text("m.room.name", "Alice"),
        "Alice changed the room name"
    );
    assert_eq!(
        other_state_text("m.space.child", "Alice"),
        "Alice changed the rooms in this space"
    );
    assert_eq!(
        other_state_text("m.space.parent", "Alice"),
        "Alice changed the space of this room"
    );
    assert_eq!(
        other_state_text("m.room.third_party_invite", "Alice"),
        "Alice invited someone by email"
    );
    for unknown in ["com.example.thing", "m.room.future_thing"] {
        let generic = other_state_text(unknown, "Alice");
        assert_eq!(generic, "Alice changed a room setting");
        assert!(!generic.contains("m."), "got {generic:?}");
    }
}

#[test]
fn copy_text_body_or_caption() {
    assert_eq!(copy_text_for(None, "hello").as_deref(), Some("hello"));
    assert_eq!(copy_text_for(None, "  "), None, "an empty body");
    assert_eq!(copy_text_for(Some(None), "🖼 cat.png"), None, "no caption");
    assert_eq!(
        copy_text_for(
            Some(Some("at the lake".into())),
            "📎 a.pdf (1 kB)\nat the lake"
        )
        .as_deref(),
        Some("at the lake")
    );
}

#[test]
fn unsupported_text_hides_event_type() {
    let text = unsupported_text();
    assert!(!text.contains("m."), "got {text:?}");
    assert!(!text.is_empty());
}

#[test]
fn technical_hidden_unless_on() {
    let kept = nothing_kept();
    assert!(row_visible(MSG, room_event::NONE, false, kept));
    assert!(!row_visible(OTHER, room_event::NONE, false, kept));
    assert!(!row_visible(OTHER, room_event::NONE, true, kept));
    // Off (default): room events are hidden, including the collapsed summary leader.
    assert!(!row_visible(TECH, room_event::OTHER, false, kept));
    assert!(row_visible(TECH, room_event::OTHER, true, kept));
    assert!(row_visible(TECH, room_event::NONE, true, kept));
}

#[test]
fn state_collapses_only_when_enabled() {
    const STATE: ItemKind = ItemKind::State;
    assert_eq!(collapse_kind(STATE, true), TECH);
    assert_eq!(collapse_kind(STATE, false), STATE);
    assert_eq!(collapse_kind(MSG, true), MSG);
    assert_eq!(collapse_kind(TECH, true), TECH);
    assert_eq!(collapse_kind(OTHER, true), OTHER);
}

#[test]
fn sender_shows_name_then_id() {
    assert_eq!(
        crate::matrix::name_or_id(Some("Alice"), "@alice:example.org"),
        "Alice"
    );
    assert_eq!(
        crate::matrix::name_or_id(None, "@alice:example.org"),
        "@alice:example.org"
    );
    assert_eq!(
        crate::matrix::name_or_id(Some(""), "@alice:example.org"),
        "@alice:example.org"
    );
    assert_eq!(
        crate::matrix::name_or_id(Some("   "), "@alice:example.org"),
        "@alice:example.org"
    );
}

#[test]
fn format_time_is_hh_mm() {
    let ts = MilliSecondsSinceUnixEpoch(UInt::new(1_700_000_000_000).unwrap());
    let formatted = format_time(ts);
    assert_eq!(formatted.len(), 5, "got {formatted:?}");
    assert_eq!(formatted.as_bytes()[2], b':');
}

#[test]
fn impossible_time_shows_no_text() {
    assert_eq!(format_time(MilliSecondsSinceUnixEpoch(UInt::MAX)), "");
    assert_eq!(format_time(MilliSecondsSinceUnixEpoch(UInt::MIN)), "");
}

#[test]
fn format_size_scales_units() {
    assert_eq!(format_size(0), "0 bytes");
    assert_eq!(format_size(512), "512 bytes");
    assert_eq!(format_size(1024), "1.0\u{a0}KiB");
    assert_eq!(format_size(1_572_864), "1.5\u{a0}MiB");
    assert_eq!(format_size(3_221_225_472), "3.0\u{a0}GiB");
}

#[test]
fn label_includes_size_when_known() {
    assert_eq!(
        attachment_label("📎", "report.pdf", UInt::new(2_400_000)),
        "📎 report.pdf (2.3\u{a0}MiB)"
    );
    assert_eq!(attachment_label("📎", "x.bin", None), "📎 x.bin");
}

#[test]
fn attachment_label_drops_direction_marks() {
    assert_eq!(
        attachment_label("📎", "invoice\u{202E}fdp.exe", None),
        "📎 invoicefdp.exe"
    );
}

// The caption is the message, and the file name is only a label.
#[test]
fn caption_goes_under_its_file() {
    let label = attachment_label("📎", "report.pdf", UInt::new(2_400_000));
    assert_eq!(
        captioned(label.clone(), Some("last year's numbers".to_owned())),
        "📎 report.pdf (2.3\u{a0}MiB)\nlast year's numbers"
    );
    assert_eq!(captioned(label.clone(), None), label);
    // A "caption" that only repeats the file name is no caption. The files gallery owns this
    // rule. Both surfaces agree.
    assert_eq!(
        captioned(
            label.clone(),
            crate::matrix::attachment_caption(Some("report.pdf"), "report.pdf")
        ),
        label
    );
    assert_eq!(
        crate::matrix::attachment_caption(Some("  at the lake  "), "img.jpg").as_deref(),
        Some("at the lake"),
    );
    assert!(crate::matrix::attachment_caption(Some("   "), "img.jpg").is_none());
}

#[test]
fn send_state_properties_hold_enums() {
    use gtk::prelude::ObjectExt;
    skip_without_gtk!();
    let item: TimelineItemObject = glib::Object::new();
    assert_eq!(item.send_status(), SendStatus::None);
    assert_eq!(item.aux_send(), AuxSend::None);
    assert_eq!(item.send_failure(), super::SendFailure::None);
    item.set_property("send-status", SendStatus::FailedPermanent);
    item.set_property("aux-send", AuxSend::RedactionFailed);
    item.set_property("send-failure", super::SendFailure::TooLarge);
    assert_eq!(item.send_status(), SendStatus::FailedPermanent);
    assert_eq!(item.aux_send(), AuxSend::RedactionFailed);
    assert_eq!(item.send_failure(), super::SendFailure::TooLarge);
}

#[test]
fn affordance_hides_while_sending() {
    // An in-flight send shows no indicator (no per-send animation/reflow).
    let a = send_status_affordance(SendStatus::Sending, false, AuxSend::None);
    assert!(!a.show_error());
    assert!(!a.show_retry());
}

#[test]
fn send_retry_only_when_recoverable() {
    let recoverable = send_status_affordance(SendStatus::FailedRecoverable, false, AuxSend::None);
    assert!(recoverable.show_error());
    assert!(recoverable.show_retry(), "recoverable failures can retry");

    let permanent = send_status_affordance(SendStatus::FailedPermanent, false, AuxSend::None);
    assert!(permanent.show_error());
    assert!(!permanent.show_retry(), "no retry when permanent");
}

#[test]
fn stalled_send_offers_failure_actions() {
    let stalled = send_status_affordance(SendStatus::Sending, true, AuxSend::None);
    assert!(stalled.show_error(), "error shown");
    assert!(stalled.show_retry(), "retry shown");
    assert!(!stalled.tooltip.is_empty(), "tooltip set");

    // The stall flag applies only to an in-flight send. A settled or failed send keeps its answer.
    assert!(!send_status_affordance(SendStatus::None, true, AuxSend::None).show_error());
    let failed = send_status_affordance(SendStatus::FailedPermanent, true, AuxSend::None);
    assert!(failed.show_error());
    assert!(!failed.show_retry(), "still no retry");
}

// A retry updates the echo while it stays in flight. The stall must stay, or an unsent
// message's row looks sent.
#[test]
fn stall_persists_in_flight() {
    assert!(stall_persists(SendStatus::Sending, SendStatus::Sending));
    assert!(
        !stall_persists(SendStatus::Sending, SendStatus::None),
        "the send went through"
    );
    assert!(
        !stall_persists(SendStatus::Sending, SendStatus::FailedRecoverable),
        "failure has own line"
    );
    assert!(!stall_persists(SendStatus::None, SendStatus::Sending));
}

#[test]
fn old_in_flight_send_stalls() {
    assert!(!send_has_stalled(SendStatus::Sending, 0));
    assert!(!send_has_stalled(SendStatus::Sending, STALL_AFTER_MS - 1));
    assert!(send_has_stalled(SendStatus::Sending, STALL_AFTER_MS));
    assert!(send_has_stalled(SendStatus::Sending, STALL_AFTER_MS * 100));
    assert!(!send_has_stalled(SendStatus::None, STALL_AFTER_MS * 100));
    assert!(!send_has_stalled(
        SendStatus::FailedRecoverable,
        STALL_AFTER_MS * 100
    ));
}

#[test]
fn send_state_settled_or_pending() {
    use super::classify_send_state;
    use matrix_sdk_ui::timeline::EventSendState;
    assert_eq!(classify_send_state(None), SendStatus::None);
    assert_eq!(
        classify_send_state(Some(&EventSendState::NotSentYet { progress: None })),
        SendStatus::Sending
    );
    let sent = EventSendState::Sent {
        event_id: matrix_sdk::ruma::event_id!("$x:example.org").to_owned(),
    };
    assert_eq!(classify_send_state(Some(&sent)), SendStatus::None);
    // The `SendingFailed` arm needs a real `Arc<Error>`, so the SDK fixture test
    // `test_failed_send_marks_status_without_dropping` covers it.
}

#[test]
fn send_status_none_is_hidden() {
    let a = send_status_affordance(SendStatus::None, false, AuxSend::None);
    assert!(!a.show_error() && !a.show_retry());
    assert!(a.tooltip.is_empty());
}

#[test]
fn aux_send_reads_only_failure() {
    use super::classify_aux_send;
    use matrix_sdk_ui::timeline::EventSendState;

    assert_eq!(classify_aux_send(None, None), AuxSend::None);
    let pending = EventSendState::NotSentYet { progress: None };
    assert_eq!(
        classify_aux_send(Some(&pending), Some(&pending)),
        AuxSend::None,
        "pending is no failure"
    );
    let sent = EventSendState::Sent {
        event_id: matrix_sdk::ruma::event_id!("$x:example.org").to_owned(),
    };
    assert_eq!(classify_aux_send(Some(&sent), None), AuxSend::None);

    let failed = EventSendState::SendingFailed {
        error: std::sync::Arc::new(matrix_sdk::Error::AuthenticationRequired),
        is_recoverable: true,
    };
    assert_eq!(classify_aux_send(Some(&failed), None), AuxSend::EditFailed);
    assert_eq!(
        classify_aux_send(None, Some(&failed)),
        AuxSend::RedactionFailed
    );
    assert_eq!(
        classify_aux_send(Some(&failed), Some(&failed)),
        AuxSend::RedactionFailed,
        "redaction failure wins"
    );
}

#[test]
fn failed_edit_shows_error_only() {
    for aux in [AuxSend::EditFailed, AuxSend::RedactionFailed] {
        let a = send_status_affordance(SendStatus::None, false, aux);
        assert!(a.show_error(), "{aux:?} is stated");
        assert!(!a.show_retry(), "{aux:?} offers no retry");
        assert!(!a.show_discard(), "{aux:?} offers no discard");
        assert!(!a.tooltip.is_empty());
    }
}

// The message has an echo. Retry and Discard both apply, and discarding it also
// discards the failed edit.
#[test]
fn failed_message_outranks_failed_edit() {
    let a = send_status_affordance(SendStatus::FailedRecoverable, false, AuxSend::EditFailed);
    assert!(a.show_error() && a.show_retry() && a.show_discard());
    let stalled = send_status_affordance(SendStatus::Sending, true, AuxSend::RedactionFailed);
    assert!(stalled.show_retry() && stalled.show_discard());
}

#[test]
fn failed_send_states_its_reason() {
    use super::{classify_send_failure, SendFailure};
    use matrix_sdk::QueueWedgeError;
    use matrix_sdk_ui::timeline::EventSendState;
    use std::sync::Arc;

    let failed = |wedge: QueueWedgeError, is_recoverable: bool| EventSendState::SendingFailed {
        error: Arc::new(matrix_sdk::Error::from(wedge)),
        is_recoverable,
    };
    assert_eq!(classify_send_failure(None), SendFailure::None);
    let pending = EventSendState::NotSentYet { progress: None };
    assert_eq!(classify_send_failure(Some(&pending)), SendFailure::None);
    assert_eq!(
        classify_send_failure(Some(&failed(
            QueueWedgeError::CrossVerificationRequired,
            false
        ))),
        SendFailure::Unverified
    );
    assert_eq!(
        classify_send_failure(Some(&failed(QueueWedgeError::MissingMediaContent, false))),
        SendFailure::File
    );
    let generic = || QueueWedgeError::GenericApiError {
        msg: "x".to_owned(),
    };
    assert_eq!(
        classify_send_failure(Some(&failed(generic(), true))),
        SendFailure::Offline
    );
    assert_eq!(
        classify_send_failure(Some(&failed(generic(), false))),
        SendFailure::Refused
    );
    // The SDK sends it again once the session has a working token.
    assert_eq!(
        classify_send_failure(Some(&failed(QueueWedgeError::ExpiredAccessToken, false))),
        SendFailure::SignedOut
    );
}

// Each reason is its own sentence that starts with "Not sent".
#[test]
fn failure_line_only_with_error() {
    use super::{send_failure_line, SendFailure};
    let hidden = send_status_affordance(SendStatus::None, false, AuxSend::None);
    assert_eq!(send_failure_line(&hidden, SendFailure::Offline), None);
    let failed = send_status_affordance(SendStatus::FailedRecoverable, false, AuxSend::None);
    let lines: Vec<String> = [
        SendFailure::Offline,
        SendFailure::Unverified,
        SendFailure::File,
        SendFailure::TooLarge,
        SendFailure::Refused,
        SendFailure::Busy,
        SendFailure::SignedOut,
    ]
    .into_iter()
    .map(|failure| send_failure_line(&failed, failure).expect("shown"))
    .collect();
    assert!(lines.iter().all(|line| line.starts_with("Not sent")));
    for (i, a) in lines.iter().enumerate() {
        assert!(lines[i + 1..].iter().all(|b| a != b));
    }
}

// A file that is too large, a transport failure and a refusal each state their own reason.
#[test]
fn rate_limit_is_not_refusal() {
    use super::{classify_send_failure, SendFailure};
    use crate::matrix::media_limiter::fixtures::{api_error, limit_data};
    use matrix_sdk::ruma::api::error::ErrorKind;
    use matrix_sdk::ruma::exports::http::StatusCode;
    use matrix_sdk_ui::timeline::EventSendState;
    use std::sync::Arc;

    let failed = |error: matrix_sdk::Error, is_recoverable: bool| EventSendState::SendingFailed {
        error: Arc::new(error),
        is_recoverable,
    };
    let classify =
        |error, is_recoverable| classify_send_failure(Some(&failed(error, is_recoverable)));
    let limited = api_error(
        StatusCode::TOO_MANY_REQUESTS,
        ErrorKind::LimitExceeded(limit_data(None)),
        "Too Many Requests",
    );
    assert_eq!(classify(limited, true), SendFailure::Busy);
    let unknown = api_error(StatusCode::BAD_GATEWAY, ErrorKind::Unknown, "Bad Gateway");
    assert_eq!(classify(unknown, true), SendFailure::Busy);
    let large = api_error(
        StatusCode::PAYLOAD_TOO_LARGE,
        ErrorKind::TooLarge,
        "Too large",
    );
    assert_eq!(classify(large, false), SendFailure::TooLarge);
    let forbidden = api_error(StatusCode::FORBIDDEN, ErrorKind::Forbidden, "No");
    assert_eq!(classify(forbidden, false), SendFailure::Refused);
    let transport = reqwest::Client::new()
        .get("not a url")
        .build()
        .expect_err("an address with no scheme does not build");
    let offline = matrix_sdk::Error::Http(Box::new(matrix_sdk::HttpError::Reqwest(transport)));
    assert_eq!(classify(offline, true), SendFailure::Offline);
}

#[test]
fn edited_link_drops_late_preview() {
    use super::super::{preview_applies, preview_step, PreviewStep};
    assert_eq!(
        preview_step(None, Some("https://a.example")),
        PreviewStep::Fetch
    );
    assert_eq!(
        preview_step(Some("https://a.example"), Some("https://a.example")),
        PreviewStep::Keep
    );
    assert_eq!(
        preview_step(Some("https://a.example"), Some("https://b.example")),
        PreviewStep::Fetch
    );
    assert_eq!(
        preview_step(Some("https://a.example"), None),
        PreviewStep::Release
    );
    assert_eq!(preview_step(None, None), PreviewStep::Release);
    assert!(preview_applies(
        Some("https://b.example"),
        "https://b.example"
    ));
    assert!(!preview_applies(
        Some("https://b.example"),
        "https://a.example"
    ));
    assert!(!preview_applies(None, "https://a.example"));
}

#[test]
fn only_text_emote_typed() {
    use super::mapping::{typed_message, TypedMessage};
    use matrix_sdk::ruma::events::room::message::{
        EmoteMessageEventContent, MessageType, NoticeMessageEventContent, TextMessageEventContent,
    };
    let text = MessageType::Text(TextMessageEventContent::plain("hi"));
    let emote = MessageType::Emote(EmoteMessageEventContent::plain("waves"));
    let notice = MessageType::Notice(NoticeMessageEventContent::plain("bot"));
    assert_eq!(
        typed_message(&text, "hi".into()),
        Some(TypedMessage::Text("hi".into()))
    );
    assert_eq!(
        typed_message(&emote, "waves".into()),
        Some(TypedMessage::Emote("waves".into()))
    );
    assert_eq!(typed_message(&notice, "bot".into()), None);
}

// A malformed event never decrypts. It offers no help and no cause waits.
#[test]
fn malformed_event_reads_as_damaged() {
    use crate::domain::undecryptable::Why;
    use matrix_sdk_base::crypto::types::events::UtdCause;
    assert_eq!(
        super::mapping::why_of(Some(UtdCause::Malformed)),
        Why::Damaged
    );
    assert_eq!(
        super::mapping::why_of(Some(UtdCause::Unknown)),
        Why::Waiting
    );
    assert_eq!(super::mapping::why_of(None), Why::Waiting);
}
