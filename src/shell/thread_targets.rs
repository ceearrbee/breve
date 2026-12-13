//! Where a thread can open (window, tab or side panel) and the menu that offers the targets.
//! Both thread lists pass the chosen target to [`crate::chat_window`] and [`crate::application`].

use adw::prelude::*;
use gtk::gio;

// Action group of the targets menu, installed on the row itself.
const GROUP: &str = "thread";

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ThreadOpenTarget {
    Window,
    /// A tab of its own, wherever the tab settings put the room.
    MainChat,
    Panel,
}

impl ThreadOpenTarget {
    pub(crate) const ALL: [Self; 3] = [Self::Window, Self::MainChat, Self::Panel];

    const fn action(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::MainChat => "main-chat",
            Self::Panel => "panel",
        }
    }

    fn label(self) -> String {
        match self {
            Self::Window => gettextrs::gettext("Open in New Window"),
            Self::MainChat => gettextrs::gettext("Open in Main View"),
            Self::Panel => gettextrs::gettext("Open in Side Panel"),
        }
    }
}

fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for target in ThreadOpenTarget::ALL {
        menu.append(
            Some(&target.label()),
            Some(&format!("{GROUP}.{}", target.action())),
        );
    }
    menu
}

/// Puts the targets menu on `row` for right-click, long press, and Menu or Shift+F10 while the row
/// is focused. Call once per row, and call [`detach`] when the row is recycled.
pub(crate) fn attach(row: &impl IsA<gtk::Widget>, chosen: impl Fn(ThreadOpenTarget) + 'static) {
    let widget = row.as_ref().clone();
    let chosen = std::rc::Rc::new(chosen);
    let actions = gio::SimpleActionGroup::new();
    for target in ThreadOpenTarget::ALL {
        let action = gio::SimpleAction::new(target.action(), None);
        let chosen = std::rc::Rc::clone(&chosen);
        action.connect_activate(move |_, _| chosen(target));
        actions.add_action(&action);
    }
    widget.insert_action_group(GROUP, Some(&actions));

    crate::support::platform::on_context_press(&widget, |widget, x, y| {
        pop_menu(widget, x, y);
    });
    crate::support::keys::on_menu_key(&widget, pop_from_keyboard);
}

/// Opens the menu at the center of `row`, for keyboard use. Returns whether it was shown.
pub(crate) fn pop_from_keyboard(row: &gtk::Widget) -> bool {
    let (x, y) = (f64::from(row.width()) / 2.0, f64::from(row.height()) / 2.0);
    pop_menu(row, x, y)
}

/// Unparents any popover on `row`. A popover left on a recycled row stops the list.
pub(crate) fn detach(row: &impl IsA<gtk::Widget>) {
    let row = row.as_ref();
    let mut child = row.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Ok(popover) = widget.downcast::<gtk::Popover>() {
            popover.unparent();
        }
    }
}

pub(crate) fn app_of(widget: &impl IsA<gtk::Widget>) -> Option<gtk::Application> {
    widget
        .as_ref()
        .root()
        .and_downcast::<gtk::Window>()
        .and_then(|window| window.application())
}

/// Opens the thread with root `thread` in `room` at `target`, under `app`. `panel` is the caller's
/// way to open the side panel.
pub(crate) fn take(
    app: &impl IsA<gtk::Application>,
    room: &crate::models::RoomObject,
    thread: matrix_sdk::ruma::OwnedEventId,
    target: ThreadOpenTarget,
    panel: impl FnOnce(matrix_sdk::ruma::OwnedEventId),
) {
    // Each target changes the view and a pending search-hit lookup is stale.
    crate::support::generation::start_open();
    match target {
        ThreadOpenTarget::Panel => panel(thread),
        ThreadOpenTarget::Window => crate::chat_window::open_thread_window(app, room, thread),
        ThreadOpenTarget::MainChat => {
            if let Some(app) = app
                .as_ref()
                .downcast_ref::<crate::application::MatrixClientApplication>()
            {
                app.open_room_thread(room, thread);
            }
        }
    }
}

fn pop_menu(row: &gtk::Widget, x: f64, y: f64) -> bool {
    // A popup on a parent with no root crashes, and a recycled row can lack one.
    if row.root().is_none() {
        return false;
    }
    detach(row);
    let popover = gtk::PopoverMenu::from_model(Some(&menu()));
    popover.set_parent(row);
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    #[expect(clippy::cast_possible_truncation)]
    let rect = gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1);
    popover.set_pointing_to(Some(&rect));
    crate::support::widgets::unparent_when_closed(&popover);
    popover.popup();
    true
}

#[cfg(test)]
mod tests {
    use super::{gio, menu, ThreadOpenTarget, GROUP};
    use gtk::prelude::*;

    #[test]
    fn target_retires_pending_lookup_first() {
        skip_without_gtk!();
        let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
        let room: crate::models::RoomObject = glib::Object::new();
        let thread = matrix_sdk::ruma::owned_event_id!("$root:example.org");
        let before = crate::support::generation::start_open();
        let ran = std::cell::Cell::new(false);
        super::take(&app, &room, thread, ThreadOpenTarget::Panel, |_| {
            assert!(!crate::support::generation::is_latest_open(before));
            ran.set(true);
        });
        assert!(ran.get());
    }

    #[test]
    fn menu_offers_each_target_once() {
        skip_without_gtk!();
        let menu = menu();
        assert!(crate::support::menu_case::broken(&menu).is_empty());
        assert_eq!(
            menu.n_items(),
            i32::try_from(ThreadOpenTarget::ALL.len()).unwrap()
        );
        for (index, target) in ThreadOpenTarget::ALL.iter().enumerate() {
            let target = format!("{GROUP}.{}", target.action());
            let named: String = menu
                .item_attribute_value(
                    i32::try_from(index).unwrap(),
                    gio::MENU_ATTRIBUTE_ACTION,
                    Some(glib::VariantTy::STRING),
                )
                .expect("the item names an action")
                .get()
                .expect("the action is a string");
            assert_eq!(named, target);
        }
    }

    #[test]
    fn each_target_has_own_action() {
        let mut seen = std::collections::HashSet::new();
        for target in ThreadOpenTarget::ALL {
            assert!(seen.insert(target.action()), "{target:?} repeats an action");
        }
    }
}
