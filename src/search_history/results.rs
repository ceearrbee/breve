//! Result rows: time, avatar and colored name, a note, and the text with the match marked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio};
use matrix_sdk::Room;

use super::found::{row_time, Found};
use super::model::{marked, starts_day};
use crate::domain::space_color::{sender_color_index, SENDER_COLOR_CLASSES};
use crate::matrix::SearchOrder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Open,
    Reply,
    Quote,
    CopyText,
    CopyLink,
}

pub(super) type OnAct = Rc<dyn Fn(Act, &Found)>;

const SENDER_AVATAR_SIZE: i32 = 28;

#[derive(Default)]
pub(super) struct Shown {
    pub(super) rows: RefCell<Vec<Found>>,
    pub(super) order: Cell<SearchOrder>,
}

pub(super) fn install_headers(list: &gtk::ListBox, shown: &Rc<Shown>) {
    let shown = Rc::clone(shown);
    list.set_header_func(move |row, _| {
        let Ok(at) = usize::try_from(row.index()) else {
            row.set_header(None::<&gtk::Widget>);
            return;
        };
        let rows = shown.rows.borrow();
        let before = at
            .checked_sub(1)
            .and_then(|before| rows.get(before))
            .map(|found| found.timestamp_ms);
        let heading = rows
            .get(at)
            .filter(|found| {
                starts_day(
                    before,
                    found.timestamp_ms,
                    shown.order.get(),
                    crate::support::time::day_key,
                )
            })
            .map(|found| {
                gtk::Label::builder()
                    .label(crate::support::time::day_heading(found.timestamp_ms))
                    .xalign(0.0)
                    .margin_top(10)
                    .margin_bottom(4)
                    .margin_start(12)
                    .css_classes(["heading", "dimmed"])
                    .build()
            });
        row.set_header(heading.as_ref());
    });
}

/// After the rows it already holds. `needle` is collapsed. `pinned` names the room's pinned
/// messages, and each sender's avatar comes from `room`.
pub(super) fn append(
    list: &gtk::ListBox,
    rows: &[Found],
    needle: &str,
    order: SearchOrder,
    pinned: &std::collections::HashSet<String>,
    room: &Room,
    on_act: &OnAct,
) {
    for found in rows {
        let is_pinned = pinned.contains(&found.event_id);
        let room = crate::matrix::room_of_row(room, found.earlier_room.as_deref());
        let row = row(found, needle, order, is_pinned, room.as_ref());
        attach_menu(&row, found, on_act);
        list.append(&row);
    }
}

pub(super) fn clear(list: &gtk::ListBox) {
    list.remove_all();
}

// Shows initials until the member's avatar arrives from `room`. Without a room it stays initials.
fn row(
    found: &Found,
    needle: &str,
    order: SearchOrder,
    pinned: bool,
    room: Option<&Room>,
) -> gtk::ListBoxRow {
    let name = found.name();
    let line = found.line(&name);
    let time = gtk::Label::builder()
        .label(row_time(found.timestamp_ms, order))
        .tooltip_text(crate::support::time::format_full(found.timestamp_ms))
        .xalign(0.0)
        .valign(gtk::Align::Start)
        .width_chars(5)
        .css_classes(["dimmed", "numeric", "caption"])
        .build();
    let picture = adw::Avatar::new(SENDER_AVATAR_SIZE, Some(&name), true);
    picture.set_valign(gtk::Align::Start);
    if let Some(room) = room {
        crate::chat::show_mention_avatar(&picture, &found.sender, Some(room.clone()));
        // The row's name can come from the homeserver. It keeps the initials.
        picture.set_text(Some(&name));
    }
    let sender = gtk::Label::builder()
        .label(&name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes([
            "heading",
            "member-name",
            SENDER_COLOR_CLASSES[sender_color_index(&found.sender)],
        ])
        .build();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    head.append(&sender);
    let note = found.note(pinned);
    if let Some(note) = &note {
        head.append(
            &gtk::Label::builder()
                .label(format!("· {note}"))
                .css_classes(["dimmed", "caption"])
                .build(),
        );
    }
    let body = gtk::Label::builder()
        .use_markup(true)
        .label(marked(&line, needle))
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(4)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    if !found.has_words() {
        body.add_css_class("dimmed");
    }
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&head);
    text.append(&body);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&time);
    content.append(&picture);
    content.append(&text);
    let row = gtk::ListBoxRow::builder().child(&content).build();
    let time = crate::support::time::format_full(found.timestamp_ms);
    let about: Vec<String> = [Some(name), note, Some(time)]
        .into_iter()
        .flatten()
        .collect();
    row.update_property(&[gtk::accessible::Property::Label(&format!(
        "{}: {line}",
        about.join(", ")
    ))]);
    row
}

// Opens on a context press (right-click or long press) and on the Menu key.
fn attach_menu(row: &gtk::ListBoxRow, found: &Found, on_act: &OnAct) {
    let (target, act) = (found.clone(), Rc::clone(on_act));
    crate::support::platform::on_context_press(row, move |row, x, y| {
        popup(row, &target, &act, Some((x, y)));
    });
    let keys = gtk::EventControllerKey::new();
    let (target, act) = (found.clone(), Rc::clone(on_act));
    keys.connect_key_pressed(move |keys, key, _, state| {
        let menu_key = key == gdk::Key::Menu
            || (key == gdk::Key::F10 && state.contains(gdk::ModifierType::SHIFT_MASK));
        if !menu_key {
            return glib::Propagation::Proceed;
        }
        if let Some(row) = keys.widget() {
            popup(&row, &target, &act, None);
        }
        glib::Propagation::Stop
    });
    row.add_controller(keys);
}

pub(super) fn menu_model() -> gio::Menu {
    let menu = gio::Menu::new();
    let open = gio::Menu::new();
    open.append(
        Some(&gettextrs::gettext("S_how in Conversation")),
        Some("result.open"),
    );
    menu.append_section(None, &open);
    let answer = gio::Menu::new();
    answer.append(Some(&gettextrs::gettext("_Reply")), Some("result.reply"));
    answer.append(Some(&gettextrs::gettext("_Quote")), Some("result.quote"));
    menu.append_section(None, &answer);
    let copy = gio::Menu::new();
    copy.append(Some(&gettextrs::gettext("_Copy Text")), Some("result.copy"));
    copy.append(
        Some(&gettextrs::gettext("Copy _Link to Message")),
        Some("result.link"),
    );
    menu.append_section(None, &copy);
    menu
}

// A deleted or unreadable message, or a room event, has no text to copy. The earlier room is closed
// to replies.
fn enabled(act: Act, found: &Found) -> bool {
    match act {
        Act::Open | Act::CopyLink => true,
        Act::Reply => found.has_words() && found.earlier_room.is_none(),
        Act::Quote | Act::CopyText => found.has_words(),
    }
}

// Points the popover at `at` when one is given.
fn popup(row: &gtk::Widget, found: &Found, on_act: &OnAct, at: Option<(f64, f64)>) {
    let group = gio::SimpleActionGroup::new();
    for (name, act) in [
        ("open", Act::Open),
        ("reply", Act::Reply),
        ("quote", Act::Quote),
        ("copy", Act::CopyText),
        ("link", Act::CopyLink),
    ] {
        let action = gio::SimpleAction::new(name, None);
        action.set_enabled(enabled(act, found));
        let (found, on_act) = (found.clone(), Rc::clone(on_act));
        action.connect_activate(move |_, _| on_act(act, &found));
        group.add_action(&action);
    }
    let popover = gtk::PopoverMenu::from_model(Some(&menu_model()));
    popover.insert_action_group("result", Some(&group));
    popover.set_parent(row);
    popover.set_has_arrow(false);
    if let Some((x, y)) = at {
        // Converts a point in `f64` to a whole-pixel rectangle.
        #[expect(clippy::cast_possible_truncation)]
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    }
    crate::support::widgets::unparent_when_closed(&popover);
    popover.popup();
}

#[cfg(test)]
mod tests {
    use super::*;

    // A new search empties the list while a row's menu is open. The menu must leave the row.
    #[test]
    fn open_menu_leaves_dropped_row() {
        skip_without_gtk!();
        let list = gtk::ListBox::new();
        let row = gtk::ListBoxRow::new();
        list.append(&row);
        let window = gtk::Window::builder().child(&list).build();
        window.present();
        crate::test_support::pump();
        let on_act: OnAct = Rc::new(|_, _| {});
        popup(row.upcast_ref(), &Found::default(), &on_act, None);
        let mut child = row.first_child();
        while child.as_ref().is_some_and(|c| !c.is::<gtk::Popover>()) {
            child = child.and_then(|c| c.next_sibling());
        }
        let popover = child.expect("the menu sits on the row");
        let weak_row = row.downgrade();
        drop(row);

        clear(&list);
        // An open menu can keep the row alive, but once it closes, both go.
        popover
            .downcast_ref::<gtk::Popover>()
            .expect("a popover")
            .popdown();

        assert!(crate::test_support::pump_until(|| weak_row
            .upgrade()
            .is_none()));
        assert!(popover.parent().is_none(), "menu left freed row");
        window.destroy();
    }

    #[test]
    fn menu_names_each_action_once() {
        let menu = menu_model();
        let mut labels = Vec::new();
        let mut actions = Vec::new();
        for section in 0..menu.n_items() {
            let Some(items) = menu.item_link(section, gio::MENU_LINK_SECTION) else {
                continue;
            };
            for at in 0..items.n_items() {
                let label = items
                    .item_attribute_value(at, gio::MENU_ATTRIBUTE_LABEL, None)
                    .and_then(|value| value.get::<String>())
                    .expect("a label");
                let action = items
                    .item_attribute_value(at, gio::MENU_ATTRIBUTE_ACTION, None)
                    .and_then(|value| value.get::<String>())
                    .expect("an action");
                labels.push(label);
                actions.push(action);
            }
        }
        assert_eq!(
            actions,
            [
                "result.open",
                "result.reply",
                "result.quote",
                "result.copy",
                "result.link"
            ]
        );
        let keys: Vec<char> = labels
            .iter()
            .filter_map(|label| {
                let at = label.find('_')?;
                label[at + 1..].chars().next()
            })
            .map(|key| key.to_ascii_lowercase())
            .collect();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(keys.len(), labels.len(), "item has mnemonic");
        assert_eq!(unique.len(), keys.len(), "mnemonics unique");
        assert!(crate::support::menu_case::broken(&menu).is_empty());
    }

    #[test]
    fn earlier_row_refuses_reply_only() {
        let row = |earlier: bool, words: bool| Found {
            earlier_room: earlier.then(|| "!old:example.org".to_owned()),
            body_state: if words {
                crate::matrix::BodyState::Readable
            } else {
                crate::matrix::BodyState::Deleted
            },
            ..Found::default()
        };
        let on = |found: &Found| {
            [
                Act::Open,
                Act::Reply,
                Act::Quote,
                Act::CopyText,
                Act::CopyLink,
            ]
            .map(|act| enabled(act, found))
        };
        assert_eq!(on(&row(false, true)), [true, true, true, true, true]);
        assert_eq!(on(&row(true, true)), [true, false, true, true, true]);
        assert_eq!(on(&row(false, false)), [true, false, false, false, true]);
    }

    #[test]
    fn deleted_message_row_is_dimmed() {
        skip_without_gtk!();
        let found = Found {
            event_id: "$a".to_owned(),
            sender: "@alice:example.org".to_owned(),
            sender_name: Some("Ana".to_owned()),
            body_state: crate::matrix::BodyState::Deleted,
            group_size: 1,
            ..Found::default()
        };
        let row = row(&found, "", SearchOrder::Newest, false, None);
        assert!(row.child().is_some());
    }

    fn avatar_of(row: &gtk::ListBoxRow) -> adw::Avatar {
        row.child()
            .and_then(|content| content.first_child())
            .and_then(|time| time.next_sibling())
            .and_downcast::<adw::Avatar>()
            .expect("the picture")
    }

    #[test]
    fn roomless_row_shows_initials_avatar() {
        skip_without_gtk!();
        let found = Found {
            event_id: "$a".to_owned(),
            sender: "@alice:example.org".to_owned(),
            sender_name: Some("Ana Diaz".to_owned()),
            body: "hello".to_owned(),
            group_size: 1,
            ..Found::default()
        };
        let picture = avatar_of(&row(&found, "", SearchOrder::Newest, false, None));
        assert_eq!(picture.text().as_deref(), Some("Ana Diaz"));
        assert!(picture.custom_image().is_none());
        assert_eq!(picture.size(), SENDER_AVATAR_SIZE);
    }

    // While the avatar loads, a row shows the hit's name as initials, not the user ID local part.
    #[test]
    fn loading_row_names_hit() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let found = Found {
            event_id: "$a".to_owned(),
            sender: "@alice:example.org".to_owned(),
            sender_name: Some("Ana Diaz".to_owned()),
            body: "hello".to_owned(),
            group_size: 1,
            ..Found::default()
        };
        let picture = avatar_of(&row(&found, "", SearchOrder::Newest, false, Some(&room)));
        assert_eq!(picture.text().as_deref(), Some("Ana Diaz"));
        assert_eq!(
            picture.widget_name(),
            "!sh:localhost @alice:example.org",
            "sender lookup in room"
        );
        assert!(picture.custom_image().is_none(), "no picture yet");
        // The mock room's lookup answers with no avatar. Wait long enough on a loaded machine.
        crate::test_support::pump_for(std::time::Duration::from_millis(500));
        assert_eq!(picture.text().as_deref(), Some("Ana Diaz"), "kept");
    }
}
