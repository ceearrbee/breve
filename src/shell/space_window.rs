//! A space's page in its own window, for the Classic layout. Its rooms open in their own chat
//! windows. There is one window per space, and opening the same space again raises it.

use std::cell::RefCell;
use std::collections::HashMap;

use adw::prelude::*;

use crate::models::RoomObject;
use crate::roster::space_view::SpaceView;
use crate::roster::RosterView;

const SIZE: (i32, i32) = (680, 760);

thread_local! {
    static OPEN: RefCell<HashMap<String, adw::Window>> = RefCell::new(HashMap::new());
}

pub(crate) fn present(roster: &RosterView, space: &RoomObject, parents: Vec<(String, String)>) {
    let id = space.room_id();
    let held = OPEN.with(|open| open.borrow().get(&id).cloned());
    if let Some(window) = held {
        if let Some(view) = window.content().and_then(|c| find_view(&c)) {
            view.show_space(space, parents);
        }
        window.present();
        return;
    }
    let view = SpaceView::default();
    view.set_roster(roster);
    view.show_space(space, parents);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&view));
    let window = adw::Window::builder()
        .title(space.display_name())
        .default_width(SIZE.0)
        .default_height(SIZE.1)
        .content(&toolbar)
        .build();
    if let Some(app) = roster
        .root()
        .and_downcast::<gtk::Window>()
        .and_then(|w| w.application())
    {
        window.set_application(Some(&app));
    }
    let close = gtk::ShortcutController::new();
    close.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>w"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    window.add_controller(close);
    let key = id.clone();
    window.connect_close_request(move |_| {
        OPEN.with(|open| open.borrow_mut().remove(&key));
        glib::Propagation::Proceed
    });
    OPEN.with(|open| open.borrow_mut().insert(id, window.clone()));
    window.present();
}

fn find_view(widget: &gtk::Widget) -> Option<SpaceView> {
    let toolbar = widget.downcast_ref::<adw::ToolbarView>()?;
    toolbar.content().and_downcast::<SpaceView>()
}

/// Closes the window for a space that is gone.
pub(crate) fn close(space_id: &str) {
    let held = OPEN.with(|open| open.borrow().get(space_id).cloned());
    if let Some(window) = held {
        window.close();
    }
}

/// At sign-out, closes every space window. Each holds the client of that account.
pub(crate) fn close_all() {
    let all: Vec<adw::Window> = OPEN.with(|open| open.borrow().values().cloned().collect());
    for window in all {
        window.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_window_forgotten_on_close() {
        skip_without_gtk!();
        let roster = RosterView::default();
        let space = crate::test_support::room_object("!games:example.org", "Games");
        present(&roster, &space, Vec::new());
        present(&roster, &space, Vec::new());
        let count = OPEN.with(|open| open.borrow().len());
        assert_eq!(count, 1, "second open reuses window");
        close("!games:example.org");
        crate::test_support::pump();
        assert!(OPEN.with(|open| open.borrow().is_empty()));
    }
}
