//! Row of the Pins tab: avatar, colored name, date and time, message text and a note.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio};

use super::{text, Act};
use crate::domain::space_color::{sender_color_index, SENDER_COLOR_CLASSES};
use crate::matrix::PinnedMessage;

pub(super) type OnAct = Rc<dyn Fn(Act, &PinnedMessage)>;

const SENDER_AVATAR_SIZE: i32 = 28;

const GROUP: &str = "pin";

pub(super) fn row(pin: &PinnedMessage, on_act: &OnAct) -> gtk::ListBoxRow {
    let stamp = text::stamp_ms(pin.timestamp_ms);
    let picture = adw::Avatar::new(SENDER_AVATAR_SIZE, Some(&pin.sender), true);
    picture.set_valign(gtk::Align::Start);
    let name = gtk::Label::builder()
        .label(&pin.sender)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes([
            "heading",
            "member-name",
            SENDER_COLOR_CLASSES[sender_color_index(&pin.sender_id)],
        ])
        .build();
    let time = gtk::Label::builder()
        .label(&stamp)
        .tooltip_text(crate::support::time::format_full(pin.timestamp_ms))
        .css_classes(["dimmed", "caption", "numeric"])
        .build();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    head.append(&name);
    head.append(&time);
    let body = gtk::Label::builder()
        .label(&pin.body)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(4)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    if !pin.has_words {
        body.add_css_class("dimmed");
    }
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&head);
    text.append(&body);
    if let Some(note) = text::note(pin) {
        text.append(
            &gtk::Label::builder()
                .label(note)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::Middle)
                .css_classes(["dimmed", "caption"])
                .build(),
        );
    }
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(10)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    content.append(&picture);
    content.append(&text);
    let row = gtk::ListBoxRow::builder().child(&content).build();
    row.update_property(&[gtk::accessible::Property::Label(&text::spoken(pin, &stamp))]);
    row.insert_action_group(GROUP, Some(&actions(pin, on_act)));
    attach_menu(&row, pin, on_act);
    row
}

fn actions(pin: &PinnedMessage, on_act: &OnAct) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();
    for (name, act) in ACTS {
        let action = gio::SimpleAction::new(name, None);
        action.set_enabled(enabled(act, pin));
        let (pin, on_act) = (pin.clone(), Rc::clone(on_act));
        action.connect_activate(move |_, _| on_act(act, &pin));
        group.add_action(&action);
    }
    group
}

const ACTS: [(&str, Act); 7] = [
    ("open", Act::Open),
    ("thread", Act::Thread),
    ("reply", Act::Reply),
    ("quote", Act::Quote),
    ("copy", Act::CopyText),
    ("link", Act::CopyLink),
    ("unpin", Act::Unpin),
];

/// No text means no reply, quote or copy, and the earlier room is closed to replies. Only a thread
/// message opens a thread, and unpin needs power.
pub(super) fn enabled(act: Act, pin: &PinnedMessage) -> bool {
    match act {
        Act::Thread => text::thread_of(pin).is_some(),
        Act::Reply => pin.has_words && pin.earlier_room.is_none(),
        Act::Quote | Act::CopyText => pin.has_words,
        Act::Unpin => pin.can_unpin,
        Act::Open | Act::CopyLink => true,
    }
}

pub(super) fn menu_model() -> gio::Menu {
    let item = |label: &str, action: &str, accel: Option<&str>| {
        let item = gio::MenuItem::new(Some(label), Some(&format!("{GROUP}.{action}")));
        if let Some(accel) = accel {
            item.set_attribute_value("accel", Some(&accel.to_variant()));
        }
        item
    };
    let section = |items: &[gio::MenuItem]| {
        let section = gio::Menu::new();
        for item in items {
            section.append_item(item);
        }
        section
    };
    let thread = item(&gettextrs::gettext("Open _Thread"), "thread", None);
    thread.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    let menu = gio::Menu::new();
    menu.append_section(
        None,
        &section(&[
            item(
                &gettextrs::gettext("S_how in Conversation"),
                "open",
                Some("Return"),
            ),
            thread,
        ]),
    );
    menu.append_section(
        None,
        &section(&[
            item(&gettextrs::gettext("_Reply"), "reply", None),
            item(&gettextrs::gettext("_Quote"), "quote", None),
        ]),
    );
    menu.append_section(
        None,
        &section(&[
            item(
                &gettextrs::gettext("_Copy Text"),
                "copy",
                Some("<Control>c"),
            ),
            item(&gettextrs::gettext("Copy _Link to Message"), "link", None),
        ]),
    );
    menu.append_section(
        None,
        &section(&[item(&gettextrs::gettext("_Unpin"), "unpin", Some("Delete"))]),
    );
    menu
}

fn attach_menu(row: &gtk::ListBoxRow, pin: &PinnedMessage, on_act: &OnAct) {
    crate::support::platform::on_context_press(row, |row, x, y| {
        crate::room_files::pop_menu(row, &menu_model(), Some((x, y)));
    });
    let keys = gtk::EventControllerKey::new();
    let (pin, on_act) = (pin.clone(), Rc::clone(on_act));
    keys.connect_key_pressed(move |keys, key, _, state| {
        let Some(row) = keys.widget() else {
            return glib::Propagation::Proceed;
        };
        match key_act(key, state) {
            Some(KeyAct::Menu) => {
                crate::room_files::pop_menu(&row, &menu_model(), None);
            }
            Some(KeyAct::Run(act)) if enabled(act, &pin) => on_act(act, &pin),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    row.add_controller(keys);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyAct {
    Menu,
    Run(Act),
}

pub(super) fn key_act(key: gdk::Key, state: gdk::ModifierType) -> Option<KeyAct> {
    let control = state.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    if key == gdk::Key::Menu || (key == gdk::Key::F10 && shift) {
        Some(KeyAct::Menu)
    } else if (key == gdk::Key::Delete || key == gdk::Key::KP_Delete) && !control {
        Some(KeyAct::Run(Act::Unpin))
    } else if (key == gdk::Key::c || key == gdk::Key::C) && control {
        Some(KeyAct::Run(Act::CopyText))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin() -> PinnedMessage {
        PinnedMessage {
            event_id: "$a".to_owned(),
            sender_id: "@alice:example.org".to_owned(),
            sender: "Alice".to_owned(),
            body: "the rules".to_owned(),
            has_words: true,
            can_unpin: true,
            ..PinnedMessage::default()
        }
    }

    #[test]
    fn menu_actions_once_unpin_last() {
        let menu = menu_model();
        let labels = crate::support::menu_case::labels(&menu);
        let mut actions = Vec::new();
        for section in 0..menu.n_items() {
            let Some(items) = menu.item_link(section, gio::MENU_LINK_SECTION) else {
                continue;
            };
            for at in 0..items.n_items() {
                actions.push(
                    items
                        .item_attribute_value(at, gio::MENU_ATTRIBUTE_ACTION, None)
                        .and_then(|value| value.get::<String>())
                        .expect("an action"),
                );
            }
        }
        let names: Vec<String> = ACTS.iter().map(|(name, _)| format!("pin.{name}")).collect();
        assert_eq!(actions, names);
        let keys: Vec<char> = labels
            .iter()
            .filter_map(|label| label[label.find('_')? + 1..].chars().next())
            .map(|key| key.to_ascii_lowercase())
            .collect();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(keys.len(), labels.len());
        assert_eq!(unique.len(), keys.len());
        assert!(crate::support::menu_case::broken(&menu).is_empty());
    }

    #[test]
    fn plain_pin_no_thread_action() {
        let pin = pin();
        for (_, act) in ACTS {
            assert_eq!(enabled(act, &pin), act != Act::Thread, "{act:?}");
        }
    }

    #[test]
    fn reader_cannot_unpin() {
        let pin = PinnedMessage {
            can_unpin: false,
            ..pin()
        };
        assert!(!enabled(Act::Unpin, &pin), "Delete key too");
        assert!(enabled(Act::Open, &pin));
    }

    #[test]
    fn earlier_pin_refuses_reply_only() {
        let old = PinnedMessage {
            earlier_room: Some("!old:example.org".to_owned()),
            replies: 1,
            ..pin()
        };
        for (_, act) in ACTS {
            assert_eq!(enabled(act, &old), act != Act::Reply, "{act:?}");
        }
    }

    #[test]
    fn wordless_pin_allows_four_actions() {
        let gone = PinnedMessage {
            has_words: false,
            thread_root: Some("$root".to_owned()),
            ..pin()
        };
        let on: Vec<Act> = ACTS
            .iter()
            .map(|(_, act)| *act)
            .filter(|act| enabled(*act, &gone))
            .collect();
        assert_eq!(on, [Act::Open, Act::Thread, Act::CopyLink, Act::Unpin]);
    }

    #[test]
    fn keys_of_row() {
        let none = gdk::ModifierType::empty();
        let control = gdk::ModifierType::CONTROL_MASK;
        let shift = gdk::ModifierType::SHIFT_MASK;
        assert_eq!(key_act(gdk::Key::Menu, none), Some(KeyAct::Menu));
        assert_eq!(key_act(gdk::Key::F10, shift), Some(KeyAct::Menu));
        assert_eq!(key_act(gdk::Key::F10, none), None);
        assert_eq!(
            key_act(gdk::Key::Delete, none),
            Some(KeyAct::Run(Act::Unpin))
        );
        assert_eq!(key_act(gdk::Key::Delete, control), None);
        assert_eq!(
            key_act(gdk::Key::c, control),
            Some(KeyAct::Run(Act::CopyText))
        );
        assert_eq!(key_act(gdk::Key::c, none), None, "letter alone is text");
    }

    #[test]
    fn row_words_optional() {
        skip_without_gtk!();
        let on_act: OnAct = Rc::new(|_, _| {});
        let gone = PinnedMessage {
            has_words: false,
            replies: 2,
            ..pin()
        };
        assert!(row(&gone, &on_act).child().is_some());
        assert!(row(&pin(), &on_act).child().is_some());
    }
}
