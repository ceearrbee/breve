//! Timeline rows: the actions, annotations, receipts and menu.

use std::cell::RefCell;
use std::rc::Rc;

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::models::ItemKind;

#[test]
fn deleted_avatar_shows_icon() {
    use crate::chat::avatar_look;
    use crate::models::ItemKind;

    assert_eq!(avatar_look(ItemKind::Message), (true, None));
    let (initials, icon) = avatar_look(ItemKind::Redacted);
    assert!(!initials);
    assert!(icon.is_some(), "tombstone glyph");
    assert_eq!(avatar_look(ItemKind::UnableToDecrypt), (true, None));
}

#[test]
fn only_structural_markers_no_content() {
    use crate::chat::timeline::counts_as_content;
    use crate::models::ItemKind;

    assert!(!counts_as_content(ItemKind::DateDivider));
    assert!(!counts_as_content(ItemKind::TimelineStart));
    assert!(!counts_as_content(ItemKind::UnreadDivider));
    assert!(counts_as_content(ItemKind::Message));
    assert!(counts_as_content(ItemKind::State));
    assert!(counts_as_content(ItemKind::Technical));
}

#[test]
fn actions_visible_covers_all_combinations() {
    assert!(!actions_visible(false, false));
    assert!(actions_visible(true, false));
    assert!(actions_visible(false, true));
    assert!(actions_visible(true, true));
}

#[test]
fn poll_end_gates_on_role() {
    let (me, other) = ("@me:example.org", "@other:example.org");
    let poll = |sender: &str, ended: bool, stable: bool| crate::models::PollData {
        sender_id: sender.to_owned(),
        ended,
        stable,
        ..crate::models::PollData::default()
    };
    assert!(can_end_poll(me, &poll(me, false, false), false));
    assert!(can_end_poll(me, &poll(me, false, true), false));
    // A moderator (redact power) ends someone else's open poll, in either form. The
    // relations of a stable poll use the sender's power level.
    assert!(can_end_poll(me, &poll(other, false, false), true));
    assert!(can_end_poll(me, &poll(other, false, true), true));
    assert!(!can_end_poll(me, &poll(other, false, false), false));
    assert!(!can_end_poll(me, &poll(me, true, false), false));
    assert!(!can_end_poll(me, &poll(other, true, false), true));
}

#[test]
fn bot_ban_needs_power_sender() {
    use crate::chat::helpers::can_bot_ban;
    use crate::models::ItemKind;
    let offered = |kind, sender, can_ban, event, enabled| {
        can_bot_ban(kind, sender, "@me:b", can_ban, event, enabled)
    };
    assert!(offered(ItemKind::Message, "@ana:b", true, true, true));
    // The room's switch is off: configured settings do nothing.
    assert!(!offered(ItemKind::Message, "@ana:b", true, true, false));
    // No ban power, no event ID, your own message, and a row that isn't a message.
    assert!(!offered(ItemKind::Message, "@ana:b", false, true, true));
    assert!(!offered(ItemKind::Message, "@ana:b", true, false, true));
    assert!(!offered(ItemKind::Message, "@me:b", true, true, true));
    assert!(!offered(ItemKind::Message, "", true, true, true));
    assert!(!offered(ItemKind::DateDivider, "@ana:b", true, true, true));
}

#[test]
fn delete_button_follows_message_redact() {
    use crate::chat::helpers::can_delete_message;
    use crate::models::ItemKind;
    assert!(can_delete_message(ItemKind::Message, true, false, true));
    // A moderator redacts another user's message.
    assert!(can_delete_message(ItemKind::Message, false, true, true));
    assert!(!can_delete_message(ItemKind::Message, false, false, true));
    // A message not sent yet has no event ID.
    assert!(!can_delete_message(ItemKind::Message, true, true, false));
    // A message that is already redacted, a date divider and a state row have no delete button.
    assert!(!can_delete_message(ItemKind::Redacted, true, true, true));
    assert!(!can_delete_message(ItemKind::DateDivider, true, true, true));
    assert!(!can_delete_message(ItemKind::State, false, true, true));
}

#[test]
fn receipt_cluster_fills_and_overflows() {
    use crate::chat::receipt_display;
    assert_eq!(receipt_display(0, 3), (0, None));
    assert_eq!(receipt_display(3, 3), (3, None));
    assert_eq!(receipt_display(4, 3), (2, Some(2)));
    assert_eq!(receipt_display(12, 3), (2, Some(10)));
    assert_eq!(receipt_display(1, 1), (1, None));
    assert_eq!(receipt_display(2, 1), (0, Some(2)));
}

#[test]
fn receipt_cluster_retries_blank_avatar() {
    use crate::chat::{receipt_refresh_plan, ReceiptPlan};

    // New readers: rebuild the row, whether or not avatars are blank.
    assert_eq!(receipt_refresh_plan(false, false), ReceiptPlan::Rebuild);
    assert_eq!(receipt_refresh_plan(false, true), ReceiptPlan::Rebuild);
    // The same readers, every avatar painted: touch nothing.
    assert_eq!(receipt_refresh_plan(true, false), ReceiptPlan::Skip);
    // The same readers, but an avatar is missing: ask again for it.
    assert_eq!(receipt_refresh_plan(true, true), ReceiptPlan::RetryPending);
}

#[test]
fn reply_label_pluralizes() {
    assert_eq!(crate::chat::row::reply_label(1), "💬 1 reply");
    assert_eq!(crate::chat::row::reply_label(3), "💬 3 replies");
}

// `.revealed` and `can-target` show the bar, never `visible`, which lets its transition play.
#[test]
fn hover_reveals_action_bar() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    row.set_offers(crate::chat::row::Offers::of(
        crate::models::ItemKind::Message,
        true,
        true,
    ));
    row.update_actions();
    assert!(row.built_action_bar().is_none(), "no reveal, no bar");

    row.imp().hovered.set(true);
    row.update_actions();
    let bar = row
        .built_action_bar()
        .expect("the reveal builds it")
        .bar
        .clone();
    assert!(bar.has_css_class("revealed"));
    assert!(bar.can_target());
    assert!(bar.is_visible());

    row.imp().hovered.set(false);
    row.update_actions();
    assert!(!bar.has_css_class("revealed"));
    assert!(!bar.can_target());
    assert!(bar.is_visible());
}

#[test]
fn touch_reveals_bar_until_focus() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let elsewhere = gtk::Button::with_label("elsewhere");
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&row);
    column.append(&elsewhere);
    let window = gtk::Window::new();
    window.set_child(Some(&column));
    window.present();
    // A window focuses its first focusable widget, which is in the row. The press starts from
    // focus elsewhere, after a tap.
    row.set_offers(crate::chat::row::Offers::of(
        crate::models::ItemKind::Message,
        true,
        true,
    ));
    elsewhere.grab_focus();
    crate::test_support::pump();
    assert!(row.built_action_bar().is_none(), "no press, no bar");

    assert!(row.reveal_for_touch(), "bar has action");
    crate::test_support::pump();
    let bar = row.action_bar().bar.clone();
    assert!(bar.has_css_class("revealed"));
    assert!(bar.can_target(), "revealed bar targetable");

    assert!(row.reveal_for_touch(), "second press keeps");
    crate::test_support::pump();
    assert!(bar.has_css_class("revealed"));

    elsewhere.grab_focus();
    crate::test_support::pump();
    assert!(!bar.has_css_class("revealed"));
    assert!(!bar.can_target());
    window.destroy();
}

// GTK shows no tooltip on touch, so each row part with tooltip text and each bar icon must answer a
// long press.
#[test]
fn every_tooltip_handles_long_press() {
    fn has_long_press_gesture(widget: &gtk::Widget) -> bool {
        let controllers = widget.observe_controllers();
        (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .any(|controller| controller.is::<gtk::GestureLongPress>())
    }

    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let parts: [(&str, gtk::Widget); 6] = [
        ("time", imp.timestamp_label.get().upcast()),
        ("gutter time", imp.gutter_time.get().upcast()),
        ("sender", imp.sender_label.get().upcast()),
        ("gutter name", imp.gutter_nick.get().upcast()),
        ("account", imp.account_label.get().upcast()),
        ("edited", imp.edited_label.get().upcast()),
    ];
    for (name, part) in parts {
        assert!(has_long_press_gesture(&part), "{name} has long press");
    }
    let mut action = row.action_bar().bar.first_child();
    while let Some(button) = action {
        assert!(
            has_long_press_gesture(&button),
            "{} answers a long press",
            button.widget_name()
        );
        action = button.next_sibling();
    }
}

#[test]
fn chat_row_loads_its_template() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    assert!(row.imp().row_overlay.is_visible());
    assert!(row.built_action_bar().is_none());
    row.imp().hovered.set(true);
    row.update_actions();
    assert!(row.built_action_bar().is_none(), "empty row, no bar");
}

// Receipts and reactions each have their own signal and don't refresh the whole row.
#[test]
fn unchanged_receipts_keep_avatars() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let receipts = row.imp().receipts_box.get();

    row.rebuild_receipts(&[
        "@bob:example.org".to_string(),
        "@carol:example.org".to_string(),
    ]);
    let first = receipts.first_child().expect("a receipt avatar was built");

    row.rebuild_receipts(&[
        "@bob:example.org".to_string(),
        "@carol:example.org".to_string(),
    ]);
    assert_eq!(
        receipts.first_child().as_ref(),
        Some(&first),
        "receipt avatars kept"
    );

    assert_eq!(first.tooltip_text().as_deref(), Some("@bob:example.org"));

    let mut avatar = receipts.first_child();
    while let Some(child) = avatar {
        child.add_css_class("receipt-avatar-settled");
        avatar = child.next_sibling();
    }
    row.rebuild_receipts(&[
        "@bob:example.org".to_string(),
        "@carol:example.org".to_string(),
    ]);
    assert_eq!(receipts.first_child().as_ref(), Some(&first));

    row.rebuild_receipts(&["@bob:example.org".to_string()]);
    assert_ne!(receipts.first_child().as_ref(), Some(&first));
}

// The "seen by" column keeps its width with or without readers, so a read doesn't move text.
#[test]
fn reader_column_at_line_end() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    row.set_direct_room(false, 1.0);
    let receipts = row.imp().receipts_box.get();

    assert_eq!(
        receipts.parent().as_ref(),
        Some(row.imp().message_box.upcast_ref::<gtk::Widget>()),
        "column in message line"
    );
    assert!(receipts.next_sibling().is_none(), "column at end");
    assert_eq!(receipts.valign(), gtk::Align::End);
    let width = receipts.width_request();
    assert!(width > 0, "column width held");
    assert!(receipts.get_visible(), "column stays visible");
    row.rebuild_receipts(&["@bob:example.org".to_string()]);
    assert_eq!(receipts.width_request(), width, "width unchanged by read");
}

#[test]
fn row_buttons_pass_item_id() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let captured: Rc<RefCell<Vec<crate::chat::RowAction>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = captured.clone();
    row.set_action_handler(move |action| sink.borrow_mut().push(action));

    row.imp()
        .item_id
        .replace(Some(crate::chat::TimelineEventItemId::TransactionId(
            matrix_sdk::ruma::TransactionId::new(),
        )));
    row.imp().body.replace("original".to_owned());

    row.imp()
        .event_id
        .replace(Some("$root:example.org".to_owned()));

    row.fire_reaction("👍");
    row.fire_edit();
    row.fire_redact();
    row.fire_open_thread();

    let actions = captured.borrow();
    assert!(matches!(&actions[0], crate::chat::RowAction::ToggleReaction(_, key) if key == "👍"));
    assert!(matches!(&actions[1], crate::chat::RowAction::Edit(_, body) if body == "original"));
    assert!(matches!(&actions[2], crate::chat::RowAction::Redact(..)));
    assert!(
        matches!(&actions[3], crate::chat::RowAction::OpenThread(root) if root == "$root:example.org")
    );
}

#[test]
fn thread_handler_receives_root_id() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let captured: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let sink = captured.clone();
    view.set_open_thread_handler(move |id| *sink.borrow_mut() = Some(id.to_string()));

    view.request_open_thread("$root:example.org");
    assert_eq!(captured.borrow().as_deref(), Some("$root:example.org"));

    *captured.borrow_mut() = None;
    view.request_open_thread("not-an-event-id");
    assert!(captured.borrow().is_none());
}

// A continuation hides the header, so the "(Edited)" notice can't live there.
#[test]
fn edited_notice_survives_grouped_run() {
    skip_without_gtk!();

    for is_own in [false, true] {
        let item = item_of(ItemKind::Message);
        item.set_sender("Alice");
        item.set_body("fixed it");
        item.set_is_own(is_own);

        let row = row_for(&item);
        crate::test_support::pump();
        let imp = row.imp();
        assert!(!imp.edited_label.get_visible(), "no edited notice");

        item.set_edited(true);
        item.set_revision(item.revision().wrapping_add(1));
        crate::test_support::pump();
        assert!(imp.edited_label.get_visible(), "own={is_own}");

        item.set_grouped(true);
        item.set_revision(item.revision().wrapping_add(1));
        crate::test_support::pump();
        assert!(!imp.header_box.get_visible(), "continuation hides header");
        assert!(
            imp.edited_label.get_visible(),
            "notice visible (own={is_own})"
        );
    }
}

#[test]
fn account_shows_on_hover_inline() {
    skip_without_gtk!();

    let item = item_of(ItemKind::Message);
    item.set_sender("Alice");
    item.set_sender_id("@alice:example.org");
    item.set_body("from my other account");

    let row = row_for(&item);
    crate::test_support::pump();
    let imp = row.imp();
    assert!(!imp.account_label.get_visible(), "no account mark");
    assert_eq!(imp.sender_label.tooltip_text(), None, "no account tooltip");

    item.set_account_tag("example.org");
    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    assert_eq!(
        imp.sender_label.tooltip_text().as_deref(),
        Some("@alice:example.org"),
        "full ID on hover"
    );
    assert_eq!(
        imp.gutter_nick.tooltip_text().as_deref(),
        Some("@alice:example.org"),
        "IRC gutter nick shows the full ID on hover"
    );
    assert!(!imp.account_label.get_visible(), "no mark beside name");

    crate::settings::ACCOUNT_BESIDE_NAME.set(true);
    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    assert!(imp.account_label.get_visible());
    assert_eq!(imp.account_label.label(), "example.org");

    item.set_account_tag("");
    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    assert!(!imp.account_label.get_visible());
    assert_eq!(imp.sender_label.tooltip_text(), None);
    crate::settings::ACCOUNT_BESIDE_NAME.set(false);
}

#[test]
fn in_place_update_rerenders_row() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_sender("Alice");
    item.set_body("original");

    let row = crate::chat::row::ChatRow::default();
    row.bind_item(&item, None);
    crate::test_support::pump();
    assert_eq!(row.imp().body_label.text(), "original");
    assert!(row.is_visible());

    // An in-place edit refills the body and increments `revision`. The row shows the change
    // without rebinding, which keeps the pointer grab.
    item.set_body("edited body");
    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    assert_eq!(row.imp().body_label.text(), "edited body");

    item.set_kind(ItemKind::Other);
    crate::test_support::pump();
    assert!(!row.is_visible());
}

#[test]
fn bound_row_spared_by_sweep() {
    skip_without_gtk!();
    let first = item_of(ItemKind::Message);
    let second = item_of(ItemKind::Message);
    for item in [&first, &second] {
        item.set_media_image(Some(gtk::gdk::Paintable::new_empty(1, 1)));
    }
    let row = crate::chat::row::ChatRow::default();
    row.bind_item(&first, None);
    assert!(!first.release_far_media(), "bound row spared");
    row.bind_item(&second, None);
    assert!(first.release_far_media(), "first item released");
    row.unbind_item(&second);
    assert!(second.release_far_media(), "unbound item released");
}

#[test]
fn deleted_row_wears_glyph() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Redacted);
    item.set_sender("Alice");
    item.set_body("Message deleted");

    let row = row_for(&item);
    crate::test_support::pump();
    let avatar = row.imp().avatar.get();
    assert!(!avatar.shows_initials(), "tombstone no monogram");
    assert!(avatar.icon_name().is_some(), "glyph replaces avatar");

    item.set_kind(ItemKind::Message);
    item.set_revision(item.revision().wrapping_add(1));
    crate::test_support::pump();
    assert!(avatar.shows_initials(), "live message monogram");
}

#[test]
fn text_body_no_open_tooltip() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_sender("Alice");
    item.set_body("just words");

    let row = row_for(&item);
    crate::test_support::pump();
    assert!(
        row.imp().body_label.tooltip_text().is_none(),
        "no open-in-app tooltip"
    );
}

// Each class change costs a style pass, so the row changes only the class it set.
#[test]
fn recycled_row_drops_old_color() {
    use crate::chat::row::SenderPaint;
    use crate::domain::space_color::{SENDER_COLOR_CLASSES, SENDER_RING_CLASSES};

    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();

    row.paint_sender(SenderPaint::other(3, false, true));
    assert!(imp.sender_label.has_css_class(SENDER_COLOR_CLASSES[3]));
    assert!(imp.avatar.has_css_class(SENDER_RING_CLASSES[3]));

    row.paint_sender(SenderPaint::other(3, false, true));
    assert!(imp.sender_label.has_css_class(SENDER_COLOR_CLASSES[3]));

    row.paint_sender(SenderPaint::other(5, true, false));
    assert!(!imp.sender_label.has_css_class(SENDER_COLOR_CLASSES[3]));
    assert!(!imp.avatar.has_css_class(SENDER_RING_CLASSES[3]));
    assert!(imp.gutter_nick.has_css_class(SENDER_COLOR_CLASSES[5]));

    row.paint_sender(SenderPaint::own(false));
    assert!(!imp.gutter_nick.has_css_class(SENDER_COLOR_CLASSES[5]));
    assert!(imp.sender_label.has_css_class("own"));

    row.paint_sender(SenderPaint::default());
    assert!(!imp.sender_label.has_css_class("own"));
    for index in 0..crate::domain::space_color::SENDER_COLORS {
        assert!(!imp.sender_label.has_css_class(SENDER_COLOR_CLASSES[index]));
        assert!(!imp.gutter_nick.has_css_class(SENDER_COLOR_CLASSES[index]));
        assert!(!imp.avatar.has_css_class(SENDER_RING_CLASSES[index]));
    }
}

// Each `fire_*` drops its borrow of the bound ID before calling the handler, so a handler that
// rebinds the row doesn't hit a live borrow.
#[test]
fn rebinding_handler_does_not_abort() {
    use std::cell::Cell;

    skip_without_gtk!();
    let item = super::emote::item_of_event(
        matrix_sdk::ruma::events::room::message::RoomMessageEventContent::text_plain("hi"),
        "Alice",
    );
    let row = crate::chat::row::ChatRow::default();
    let weak = gtk::prelude::ObjectExt::downgrade(&row);
    let calls = Rc::new(Cell::new(0_u32));
    let counted = calls.clone();
    let rebound = item.clone();
    row.set_action_handler(move |_| {
        counted.set(counted.get() + 1);
        let Some(row) = weak.upgrade() else {
            return;
        };
        row.imp().item_id.replace(Some(super::an_id()));
        row.imp().event_id.replace(Some(String::from("$next")));
        row.imp().bound_item.replace(Some(rebound.clone()));
    });
    row.imp().item_id.replace(Some(super::an_id()));
    row.imp().event_id.replace(Some(String::from("$first")));
    row.imp().bound_item.replace(Some(item));

    row.fire_reaction("🙂");
    row.fire_edit();
    row.fire_redact();
    row.fire_discard_send();
    row.fire_open_thread();
    row.fire_reply();
    row.fire_pin();
    row.fire_report();
    row.fire_forward();
    row.fire_quote();
    row.fire_show_info();
    assert_eq!(calls.get(), 11, "each action handled");
}

// A row with no event ID sends no pin, and its menu keeps Pin and doesn't offer Unpin.
#[test]
fn pin_without_event_is_no_op() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    row.set_row_action("pin", true);
    row.set_row_action("unpin", false);
    row.fire_pin();
    let enabled = |name: &str| {
        row.imp()
            .row_actions
            .get()
            .and_then(|group| group.lookup_action(name))
            .is_some_and(|action| action.is_enabled())
    };
    assert!(enabled("pin"));
    assert!(!enabled("unpin"));
}

// An `Adw.ButtonContent` outside a button emits two critical warnings each time a conversation
// opens.
#[test]
fn button_content_belongs_to_button() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let mut stray = Vec::new();
    collect_stray_button_content(view.upcast_ref(), &mut stray);
    assert!(stray.is_empty(), "stray ButtonContent: {stray:?}");
}

fn collect_stray_button_content(widget: &gtk::Widget, stray: &mut Vec<String>) {
    if widget.is::<adw::ButtonContent>()
        && widget.ancestor(gtk::Button::static_type()).is_none()
        && widget.ancestor(adw::SplitButton::static_type()).is_none()
    {
        stray.push(widget.widget_name().to_string());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        collect_stray_button_content(&current, stray);
        child = current.next_sibling();
    }
}

// A rebuild costs seconds on the main loop. A key that no row reads must not rebuild the rows,
// and a hidden conversation waits. Tests have no `GSettings` schema and call the method
// that the settings listener calls.
#[test]
fn only_row_keys_rebuild_rows() {
    use std::cell::Cell;

    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let swaps = Rc::new(Cell::new(0_u32));
    view.imp().timeline_list.connect_factory_notify({
        let swaps = swaps.clone();
        move |_| swaps.set(swaps.get() + 1)
    });

    for key in ["spellcheck-enabled", "composer-wysiwyg", "skin"] {
        view.apply_settings_update(crate::settings::chat_updates(&[key]));
        crate::test_support::pump();
        view.flush_pending_updates();
        crate::test_support::pump();
        assert_eq!(swaps.get(), 0, "{key} builds no rows again");
    }

    view.apply_settings_update(crate::settings::chat_updates(&["message-style"]));
    view.apply_settings_update(crate::settings::chat_updates(&["line-width"]));
    crate::test_support::pump();
    assert_eq!(swaps.get(), 0, "no rebuild yet");

    view.flush_pending_updates();
    crate::test_support::pump();
    assert_eq!(swaps.get(), 1, "one rebuild");
    view.flush_pending_updates();
    crate::test_support::pump();
    assert_eq!(swaps.get(), 1, "flush keeps nothing");
}

// The send queue sends in strict order. A wedged request blocks every later request
// until a retry or abort targets that echo.
#[test]
fn retry_discard_both_name_echo() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let captured: Rc<RefCell<Vec<crate::chat::RowAction>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = captured.clone();
    row.set_action_handler(move |action| sink.borrow_mut().push(action));

    let txn = matrix_sdk::ruma::TransactionId::new();
    let id = crate::chat::TimelineEventItemId::TransactionId(txn.clone());
    row.imp().item_id.replace(Some(id.clone()));

    row.fire_retry_send();
    row.fire_discard_send();

    let actions = captured.borrow();
    assert_eq!(actions.len(), 2, "both buttons fired");
    assert!(
        matches!(&actions[0], crate::chat::RowAction::RetrySend(fired) if fired == &id),
        "retry id: {:?}",
        actions[0]
    );
    assert!(
        matches!(&actions[1], crate::chat::RowAction::DiscardSend(fired, _) if fired == &id),
        "discard id: {:?}",
        actions[1]
    );
}

#[test]
fn itemless_row_asks_nothing() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let captured: Rc<RefCell<Vec<crate::chat::RowAction>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = captured.clone();
    row.set_action_handler(move |action| sink.borrow_mut().push(action));
    row.imp().item_id.replace(None);

    row.fire_retry_send();
    row.fire_discard_send();

    assert!(captured.borrow().is_empty(), "no item fires nothing");
}

#[test]
fn only_failed_send_builds_error() {
    use crate::models::{SendFailure, SendStatus};
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let item = item_of(ItemKind::Message);
    row.refresh_send_status(&item);
    assert!(row.imp().send_error_label.borrow().is_none());
    assert!(!row.imp().send_status_box.get_visible());

    item.set_send_failure(SendFailure::Refused);
    item.set_send_status(SendStatus::FailedPermanent);
    row.refresh_send_status(&item);
    let label = row.imp().send_error_label.borrow().clone().expect("built");
    assert_eq!(label.label(), "Not sent. The homeserver refused it.");
    assert!(row.imp().send_status_box.get_visible());
    assert!(row.imp().body_label.has_css_class("send-failed"));
    let retry = row.imp().send_retry_button.borrow().clone().expect("built");
    assert!(!retry.get_visible(), "no retry");

    item.set_send_failure(SendFailure::Offline);
    item.set_send_status(SendStatus::FailedRecoverable);
    row.refresh_send_status(&item);
    assert!(retry.get_visible());
    assert!(label.label().contains("online"));

    item.set_send_failure(SendFailure::None);
    item.set_send_status(SendStatus::None);
    row.refresh_send_status(&item);
    assert!(!row.imp().send_status_box.get_visible());
    assert!(!row.imp().body_label.has_css_class("send-failed"));
}

#[test]
fn media_echo_shows_upload_progress() {
    use crate::models::SendStatus;
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let captured: Rc<RefCell<Vec<crate::chat::RowAction>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = captured.clone();
    row.set_action_handler(move |action| sink.borrow_mut().push(action));
    let id =
        crate::chat::TimelineEventItemId::TransactionId(matrix_sdk::ruma::TransactionId::new());
    row.imp().item_id.replace(Some(id.clone()));
    let item = item_of(ItemKind::Message);
    item.set_send_status(SendStatus::Sending);
    row.refresh_send_status(&item);
    assert!(
        row.imp().upload_line.borrow().is_none(),
        "text echo, no bar"
    );

    item.set_upload_permille(250);
    row.refresh_send_status(&item);
    let parts = row.imp().upload_line.borrow();
    let parts = parts.as_ref().expect("built with the first upload");
    assert!(parts.line.get_visible());
    assert!((parts.bar.fraction() - 0.25).abs() < 1e-9);
    assert_eq!(parts.label.label(), "Sending 25%");

    item.set_upload_permille(900);
    row.refresh_upload(&item);
    assert_eq!(parts.label.label(), "Sending 90%", "tick moves bar");

    let cancel = parts.line.last_child().and_downcast::<gtk::Button>();
    cancel.expect("Cancel ends the line").emit_clicked();
    assert!(
        matches!(captured.borrow().as_slice(), [crate::chat::RowAction::DiscardSend(fired, _)] if fired == &id),
        "Cancel discards the echo"
    );

    item.set_send_stalled(true);
    row.refresh_send_status(&item);
    assert!(!parts.line.get_visible(), "stalled state hides bar");
    item.set_send_stalled(false);
    item.set_send_status(SendStatus::None);
    row.refresh_send_status(&item);
    assert!(!parts.line.get_visible(), "no bar when sent");
}

// A menu button with a model builds the full popover menu at once, a large part of a row's
// cost. The row builds it on open instead.
#[test]
fn row_menu_built_on_open() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    assert!(row.action_bar().menu.menu_model().is_none());
    assert!(imp.row_menu.n_items() > 0, "row menu populated");
    row.ensure_row_menu();
    let model = row.action_bar().menu.menu_model().expect("a model");
    assert_eq!(
        model.n_items(),
        imp.row_menu.n_items(),
        "sections match template"
    );
}

#[test]
fn unreadable_message_offers_unlock() {
    skip_without_gtk!();
    let item = item_of(ItemKind::UnableToDecrypt);
    item.set_utd_help("Verify This Device…");
    let row = row_for(&item);
    crate::test_support::pump();
    let help = row.imp().utd_help_button.get();
    assert!(help.get_visible());
    assert_eq!(help.label().as_deref(), Some("Verify This Device…"));
    assert_eq!(help.action_name().as_deref(), Some("app.security"));

    // A message sent before this user joined: nothing on this device helps.
    item.set_utd_help("");
    crate::test_support::pump();
    assert!(!help.get_visible());
}

fn row_action_on(row: &crate::chat::row::ChatRow, name: &str) -> bool {
    row.imp()
        .row_actions
        .get()
        .and_then(|group| group.lookup_action(name))
        .is_some_and(|action| action.is_enabled())
}

#[test]
fn plain_message_hides_file_items() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_body("hello");
    let row = row_for(&item);
    crate::test_support::pump();
    for name in [
        "save-media",
        "open-media",
        "details",
        "edit-history",
        "add-sticker",
        "report",
    ] {
        assert!(!row_action_on(&row, name), "{name} must be off");
    }
    assert!(row_action_on(&row, "reply"), "no-rule item stays on");
}

#[test]
fn row_offers_mute_that_applies() {
    use crate::chat::helpers::mute_offer;
    assert_eq!(
        mute_offer(ItemKind::Message, true, Some(false)),
        (true, false)
    );
    assert_eq!(
        mute_offer(ItemKind::Message, true, Some(true)),
        (false, true)
    );
    assert_eq!(mute_offer(ItemKind::Message, true, None), (false, false));
    assert_eq!(
        mute_offer(ItemKind::Message, false, Some(false)),
        (false, false)
    );
    assert_eq!(
        mute_offer(ItemKind::Other, true, Some(false)),
        (false, false)
    );
}

#[test]
fn mark_unread_offered_outside_threads() {
    use crate::chat::helpers::mark_unread_offer;
    assert!(mark_unread_offer(true, false));
    assert!(!mark_unread_offer(true, true), "no marker in thread");
    assert!(!mark_unread_offer(false, false), "an echo");
}

#[test]
fn row_offers_pin_that_applies() {
    use crate::chat::helpers::pin_offer;
    assert_eq!(pin_offer(true, true, false), (true, false));
    assert_eq!(pin_offer(true, true, true), (false, true));
    assert_eq!(pin_offer(false, true, false), (false, false), "an echo");
    assert_eq!(pin_offer(true, false, false), (false, false), "no power");
    assert_eq!(pin_offer(true, false, true), (false, false));
}

#[test]
fn unsent_disables_link_forward_pin() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    let row = row_for(&item);
    let actions = row.imp().row_actions.get().expect("the row actions");
    for name in ["copy-link", "forward", "pin", "unpin"] {
        assert!(!actions.is_action_enabled(name), "{name} is off on an echo");
    }
    row.unbind_item(&item);
}

#[test]
fn unbound_row_forgets_its_message() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_body("a video");
    let row = row_for(&item);
    row.imp()
        .item_id
        .replace(Some(crate::chat::TimelineEventItemId::TransactionId(
            matrix_sdk::ruma::TransactionId::new(),
        )));
    row.unbind_item(&item);
    assert!(row.imp().item_id.borrow().is_none());
}

#[test]
fn unbound_row_drops_entrance() {
    skip_without_gtk!();
    let fresh = item_of(ItemKind::Message);
    fresh.set_fresh(true);
    let row = crate::chat::row::ChatRow::default();
    row.bind_item(&fresh, None);
    assert!(row.has_css_class("just-arrived"));
    row.unbind_item(&fresh);
    assert!(!row.has_css_class("just-arrived"));
}
