//! Context menu of a file: Show in Conversation, Open in Another App, Save As… and Copy Link to Message.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio};

use super::item::FileObject;
use super::{Action, RoomFilesView};

const GROUP: &str = "file";

const ACTIONS: [&str; 4] = ["open-in-log", "open-elsewhere", "save", "copy-link"];

// Show in Conversation and Copy Link to Message need the event. A file still uploading has none.
fn enables(name: &str, has_event: bool) -> bool {
    match name {
        "open-in-log" | "copy-link" => has_event,
        "open-elsewhere" | "save" => true,
        _ => false,
    }
}

fn model() -> gio::Menu {
    let menu = gio::Menu::new();
    let log = gio::Menu::new();
    log.append(
        Some(&gettextrs::gettext("S_how in Conversation")),
        Some("file.open-in-log"),
    );
    menu.append_section(None, &log);
    let file = gio::Menu::new();
    file.append(
        Some(&gettextrs::gettext("Open in _Another App")),
        Some("file.open-elsewhere"),
    );
    file.append(Some(&gettextrs::gettext("_Save As…")), Some("file.save"));
    menu.append_section(None, &file);
    let copy = gio::Menu::new();
    copy.append(
        Some(&gettextrs::gettext("Copy _Link to Message")),
        Some("file.copy-link"),
    );
    menu.append_section(None, &copy);
    menu
}

/// Returns whether the menu showed. A widget with no root shows nothing.
pub(crate) fn pop_menu(widget: &gtk::Widget, menu: &gio::Menu, at: Option<(f64, f64)>) -> bool {
    // A popup on a parent with no root crashes, and a recycled row can have no root.
    if widget.root().is_none() {
        return false;
    }
    let popover = gtk::PopoverMenu::from_model(Some(menu));
    popover.set_parent(widget);
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    let (x, y) = at.unwrap_or((
        f64::from(widget.width()) / 2.0,
        f64::from(widget.height()) / 2.0,
    ));
    // Converts a point in `f64` to a whole-pixel rectangle.
    #[expect(clippy::cast_possible_truncation)]
    popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    crate::support::widgets::unparent_when_closed(&popover);
    popover.popup();
    true
}

pub(super) fn attach(view: &RoomFilesView, cell: &gtk::Widget, item: &gtk::ListItem) {
    let (view, item) = (view.downgrade(), item.downgrade());
    let show = std::rc::Rc::new(move |cell: &gtk::Widget, x: f64, y: f64| {
        let (Some(view), Some(file)) = (
            view.upgrade(),
            item.upgrade()
                .and_then(|item| item.item())
                .and_downcast::<FileObject>(),
        ) else {
            return;
        };
        cell.insert_action_group(GROUP, Some(&actions(&view, &file)));
        pop_menu(cell, &model(), Some((x, y)));
    });
    let on_click = std::rc::Rc::clone(&show);
    crate::support::platform::on_context_press(cell, move |cell, x, y| on_click(cell, x, y));
    // The list item around the cell takes the focus and gets the keys.
    let keyed = std::cell::Cell::new(false);
    cell.connect_realize(move |cell| {
        let Some(holder) = cell.parent().filter(|_| !keyed.replace(true)) else {
            return;
        };
        let (weak, show) = (cell.downgrade(), std::rc::Rc::clone(&show));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(cell) = weak.upgrade().filter(|_| opens_menu(key, state)) else {
                return glib::Propagation::Proceed;
            };
            show(
                &cell,
                f64::from(cell.width()) / 2.0,
                f64::from(cell.height()) / 2.0,
            );
            glib::Propagation::Stop
        });
        holder.add_controller(keys);
    });
}

/// True for the Menu key or Shift+F10, unless Ctrl or Alt is held.
pub(super) fn opens_menu(key: gdk::Key, state: gdk::ModifierType) -> bool {
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let others = state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK);
    !others && (key == gdk::Key::Menu || (key == gdk::Key::F10 && shift))
}

fn actions(view: &RoomFilesView, file: &FileObject) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();
    let event_id = file.file().event_id.clone();
    for name in ACTIONS {
        let action = gio::SimpleAction::new(name, None);
        action.set_enabled(enables(name, event_id.is_some()));
        let (view, file, event_id) = (view.downgrade(), file.clone(), event_id.clone());
        action.connect_activate(move |_, _| {
            if let Some(view) = view.upgrade() {
                run(&view, name, &file, event_id.as_deref());
            }
        });
        group.add_action(&action);
    }
    group
}

fn run(view: &RoomFilesView, name: &str, file: &FileObject, event_id: Option<&str>) {
    match (name, event_id) {
        ("open-in-log", Some(event_id)) => view.invoke(Action::Jump, event_id, file),
        ("open-elsewhere", _) => super::media::open_externally(view, file),
        ("save", _) => super::media::save(view, file),
        ("copy-link", Some(event_id)) => copy_link(view, event_id),
        _ => {}
    }
}

fn copy_link(view: &RoomFilesView, event_id: &str) {
    let Some(room) = view.imp().room.borrow().clone() else {
        return;
    };
    let Ok(event_id) = matrix_sdk::ruma::OwnedEventId::try_from(event_id) else {
        return;
    };
    crate::support::widgets::on_tokio_ok(
        view,
        async move {
            match room.matrix_to_event_permalink(event_id.clone()).await {
                Ok(link) => link.to_string(),
                Err(error) => {
                    tracing::warn!(%error, "no route to room; link has no server");
                    room.room_id().matrix_to_event_uri(event_id).to_string()
                }
            }
        },
        |view, link| {
            view.clipboard().set_text(&link);
            crate::support::widgets::toast_near(view, &gettextrs::gettext("Link copied"));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // A reload empties the list while a row's menu is open. The menu must leave the freed row.
    #[test]
    fn open_menu_leaves_dropped_row() {
        skip_without_gtk!();
        let list = gtk::ListBox::new();
        let row = gtk::ListBoxRow::new();
        list.append(&row);
        let window = gtk::Window::builder().child(&list).build();
        window.present();
        crate::test_support::pump();
        assert!(pop_menu(row.upcast_ref(), &gio::Menu::new(), None));
        let popover = row
            .last_child()
            .filter(glib::object::ObjectExt::is::<gtk::Popover>)
            .expect("the menu sits on the row");
        let weak_row = row.downgrade();
        drop(row);

        list.remove_all();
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
    fn shift_f10_opens_menu() {
        use gdk::ModifierType as M;
        assert!(opens_menu(gdk::Key::Menu, M::empty()));
        assert!(opens_menu(gdk::Key::F10, M::SHIFT_MASK));
        assert!(!opens_menu(gdk::Key::F10, M::empty()), "F10 is main menu");
        assert!(!opens_menu(gdk::Key::F10, M::SHIFT_MASK | M::CONTROL_MASK));
        assert!(!opens_menu(gdk::Key::Return, M::empty()));
    }

    fn items() -> Vec<(String, String)> {
        let menu = model();
        let mut found = Vec::new();
        for section in 0..menu.n_items() {
            let Some(items) = menu.item_link(section, gio::MENU_LINK_SECTION) else {
                continue;
            };
            for at in 0..items.n_items() {
                let text = |name: &str| {
                    items
                        .item_attribute_value(at, name, None)
                        .and_then(|value| value.get::<String>())
                        .unwrap_or_default()
                };
                found.push((
                    text(gio::MENU_ATTRIBUTE_ACTION),
                    text(gio::MENU_ATTRIBUTE_LABEL),
                ));
            }
        }
        found
    }

    #[test]
    fn menu_lists_each_action_once() {
        let actions: Vec<String> = items().into_iter().map(|(action, _)| action).collect();
        let expected: Vec<String> = ACTIONS.iter().map(|name| format!("file.{name}")).collect();
        assert_eq!(actions, expected);
    }

    #[test]
    fn each_item_has_unique_mnemonic() {
        let found = items();
        let mut keys: Vec<char> = found
            .iter()
            .filter_map(|(_, label)| label.split('_').nth(1)?.chars().next())
            .map(|key| key.to_ascii_lowercase())
            .collect();
        assert_eq!(keys.len(), found.len(), "item has mnemonic");
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), found.len(), "no shared keys");
    }

    #[test]
    fn sent_file_offers_every_action() {
        for name in ACTIONS {
            assert!(enables(name, true), "{name}");
        }
    }

    #[test]
    fn no_message_disables_message_items() {
        assert!(!enables("open-in-log", false));
        assert!(!enables("copy-link", false));
        assert!(enables("open-elsewhere", false));
        assert!(enables("save", false));
    }

    #[test]
    fn unknown_action_is_off() {
        assert!(!enables("delete", true));
        assert!(!enables("", true));
    }

    #[test]
    fn menu_skips_widget_without_root() {
        skip_without_gtk!();
        let lone = gtk::Box::new(gtk::Orientation::Vertical, 0);
        assert!(!pop_menu(lone.upcast_ref(), &model(), None));
    }
}
