//! A tab, window or quit that would delete an unsent voice message asks first, like a room switch.

use adw::prelude::*;

use std::cell::{Cell, RefCell};

use crate::room_tab::RoomTab;

thread_local! {
    static FORCED: Cell<bool> = const { Cell::new(false) };
    // Pages whose close waits on the question. libadwaita ignores a second close of them.
    static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
    #[cfg(test)]
    static ASKED: Cell<u32> = const { Cell::new(0) };
    // Windows whose close waits on the question. A second close doesn't ask again.
    static ASKING: RefCell<Vec<glib::WeakRef<gtk::Window>>> = const { RefCell::new(Vec::new()) };
}

// Marks `window` as asking; `false` if it already was.
fn start_asking(window: &gtk::Window) -> bool {
    ASKING.with_borrow_mut(|asking| {
        asking.retain(|held| held.upgrade().is_some());
        if asking
            .iter()
            .any(|held| held.upgrade().as_ref() == Some(window))
        {
            return false;
        }
        asking.push(window.downgrade());
        true
    })
}

fn stop_asking(window: &gtk::Window) {
    ASKING.with_borrow_mut(|asking| {
        asking.retain(|held| held.upgrade().is_some_and(|held| held != *window));
    });
}

struct Pending {
    page: glib::WeakRef<adw::TabPage>,
    dialog: glib::WeakRef<adw::AlertDialog>,
}

// Removes and returns the question of `page`, if one waits.
fn take_pending(page: &adw::TabPage) -> Option<glib::WeakRef<adw::AlertDialog>> {
    PENDING.with_borrow_mut(|pending| {
        let index = pending
            .iter()
            .position(|held| held.page.upgrade().as_ref() == Some(page))?;
        let held = pending.remove(index);
        pending.retain(|held| held.page.upgrade().is_some());
        Some(held.dialog)
    })
}

/// Closes `page` with no question, also while its question shows.
pub(crate) fn close_page_now(view: &adw::TabView, page: &adw::TabPage) {
    if let Some(dialog) = take_pending(page) {
        view.close_page_finish(page, false);
        if let Some(dialog) = dialog.upgrade() {
            dialog.force_close();
        }
    }
    without_asking(|| view.close_page(page));
}

/// Runs a close the app starts (sign-out, left room, tour) that deletes a held recording unasked.
pub(crate) fn without_asking<T>(close: impl FnOnce() -> T) -> T {
    let outer = FORCED.replace(true);
    let result = close();
    FORCED.set(outer);
    result
}

fn asks() -> bool {
    !FORCED.get()
}

/// Connect before any other `close-page` handler. A deferred close must not reach them.
pub(crate) fn ask_before_closing_recording(view: &adw::TabView) {
    view.connect_close_page(|view, page| {
        let Some(tab) = page.child().downcast::<RoomTab>().ok() else {
            return glib::Propagation::Proceed;
        };
        if !asks() || !tab.has_recording() {
            return glib::Propagation::Proceed;
        }
        let (view, page) = (view.clone(), page.clone());
        let held = page.downgrade();
        let dialog = ask(tab.clone().upcast_ref(), move |delete| {
            // A close by the app already finished it.
            if take_pending(&page).is_none() {
                return;
            }
            view.close_page_finish(&page, false);
            if delete {
                tab.delete_recordings();
                view.close_page(&page);
            }
        });
        let dialog = dialog.downgrade();
        PENDING.with_borrow_mut(|pending| pending.push(Pending { page: held, dialog }));
        glib::Propagation::Stop
    });
}

/// Connect before any other `close-request` handler of `window`.
pub(crate) fn ask_before_closing_window(window: &impl IsA<gtk::Window>) {
    window.connect_close_request(|window| {
        let quitting = crate::application::instance().is_some_and(|app| app.is_quitting());
        let tabs: Vec<RoomTab> = super::room_tabs_of(window.upcast_ref())
            .into_iter()
            .filter(RoomTab::has_recording)
            .collect();
        if quitting || !asks() || tabs.is_empty() {
            return glib::Propagation::Proceed;
        }
        let window: gtk::Window = window.clone().upcast();
        if !start_asking(&window) {
            return glib::Propagation::Stop;
        }
        let _ = ask(window.clone().upcast_ref(), move |delete| {
            stop_asking(&window);
            if delete {
                // Only tabs asked about that are still here. A tab that moved in during
                // the question gets its own question from the close below.
                let here = super::room_tabs_of(&window);
                tabs.iter()
                    .filter(|tab| here.contains(tab))
                    .for_each(RoomTab::delete_recordings);
                window.close();
            }
        });
        glib::Propagation::Stop
    });
}

/// Runs `then` with the tabs asked about once the user agrees to lose their unsent voice
/// messages, or at once when there are none. [`delete_held_recordings`] deletes them once the
/// quit is certain.
pub(crate) fn confirm_discard_recordings(
    app: &gtk::Application,
    then: impl Fn(&[RoomTab]) + 'static,
) -> Option<adw::AlertDialog> {
    let tabs: Vec<RoomTab> = app
        .windows()
        .iter()
        .flat_map(super::room_tabs_of)
        .filter(RoomTab::has_recording)
        .collect();
    let Some(first) = tabs.first().cloned() else {
        then(&[]);
        return None;
    };
    // Run in Background hides the window. Raise it, or the dialog never shows.
    if let Some(window) = first.root().and_downcast::<gtk::Window>() {
        window.present();
    }
    Some(ask(first.upcast_ref(), move |delete| {
        if delete {
            then(&tabs);
        }
    }))
}

/// Call once the quit is certain. It deletes the unsent voice messages of `tabs` and their copies.
pub(crate) fn delete_held_recordings(tabs: &[RoomTab]) {
    tabs.iter().for_each(RoomTab::delete_recordings);
}

fn ask(parent: &gtk::Widget, on_response: impl Fn(bool) + 'static) -> adw::AlertDialog {
    #[cfg(test)]
    ASKED.set(ASKED.get() + 1);
    let dialog = crate::support::widgets::confirm_dialog(
        &gettextrs::gettext("Delete the Recording?"),
        &gettextrs::gettext("Closing deletes the unsent voice message."),
        &gettextrs::gettext("Delete"),
        adw::ResponseAppearance::Destructive,
        || {},
    );
    dialog.connect_response(None, move |_, response| on_response(response == "confirm"));
    dialog.present(Some(parent));
    dialog
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;
    use adw::subclass::prelude::*;

    use crate::room_tab::RoomTab;

    fn window_with_tab(held: bool) -> (super::super::ChatWindow, RoomTab) {
        let app = crate::test_support::test_app();
        let window = super::super::ChatWindow::new(&app);
        let tab: RoomTab = glib::Object::new();
        window.imp().tab_view.append(&tab);
        if held {
            tab.chat_view().hold_test_recording();
        }
        (window, tab)
    }

    #[test]
    fn second_close_asks_once() {
        skip_without_gtk!();
        let (window, tab) = window_with_tab(true);
        window.present();
        crate::test_support::pump();
        assert!(tab.has_recording());
        assert!(super::asks());
        let first: bool = window.emit_by_name("close-request", &[]);

        let second: bool = window.emit_by_name("close-request", &[]);
        assert!(first && second);
        assert_eq!(super::ASKED.get(), 1);
        window.destroy();
    }

    #[test]
    fn recording_tab_waits_for_answer() {
        skip_without_gtk!();
        let (window, tab) = window_with_tab(true);
        let view = &window.imp().tab_view;
        view.close_page(&view.nth_page(0));
        crate::test_support::pump();
        assert_eq!(view.n_pages(), 1);
        assert!(tab.has_recording());
    }

    #[test]
    fn app_close_deletes_unasked() {
        skip_without_gtk!();
        let (window, tab) = window_with_tab(true);
        let view = &window.imp().tab_view;
        super::without_asking(|| view.close_page(&view.nth_page(0)));
        crate::test_support::pump();
        assert_eq!(view.n_pages(), 0);
        drop(tab);
        let (window, _tab) = window_with_tab(true);
        let stopped: bool = super::without_asking(|| window.emit_by_name("close-request", &[]));
        assert!(!stopped);
    }

    #[test]
    fn app_close_ends_question() {
        skip_without_gtk!();
        let (window, _tab) = window_with_tab(true);
        let view = &window.imp().tab_view;
        let page = view.nth_page(0);
        view.close_page(&page);
        crate::test_support::pump();
        assert_eq!(view.n_pages(), 1);
        assert!(window.visible_dialog().is_some());
        super::close_page_now(view, &page);
        crate::test_support::pump();
        assert_eq!(view.n_pages(), 0);
        assert!(window.visible_dialog().is_none());
    }

    #[test]
    fn tab_without_recording_closes() {
        skip_without_gtk!();
        let (window, _tab) = window_with_tab(false);
        let view = &window.imp().tab_view;
        view.close_page(&view.nth_page(0));
        crate::test_support::pump();
        assert_eq!(view.n_pages(), 0);
    }

    #[test]
    fn thread_recording_also_holds_tab() {
        skip_without_gtk!();
        let (_window, tab) = window_with_tab(false);
        assert!(!tab.has_recording());
        tab.imp().thread_chat.hold_test_recording();
        assert!(tab.has_recording());
        tab.delete_recordings();
        assert!(!tab.has_recording());
    }

    #[test]
    fn recording_window_blocks_close() {
        skip_without_gtk!();
        let (window, tab) = window_with_tab(true);
        let stopped: bool = window.emit_by_name("close-request", &[]);
        assert!(stopped);
        assert!(tab.has_recording());
        // An open dialog also stops a close, and a fresh window checks the other case.
        let (window, _tab) = window_with_tab(false);
        let stopped: bool = window.emit_by_name("close-request", &[]);
        assert!(!stopped);
    }

    #[test]
    fn quit_without_recording_proceeds() {
        skip_without_gtk!();
        let (window, _tab) = window_with_tab(false);
        let app = window.application().expect("the window has the app");
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = ran.clone();
        super::confirm_discard_recordings(&app, move |_| seen.set(true));
        assert!(ran.get());
    }

    // The export question after this one can still cancel the quit.
    #[test]
    fn quit_deletes_after_last_question() {
        skip_without_gtk!();
        let app = crate::test_support::registered_app();
        let window = super::super::ChatWindow::new(&app);
        let tab: RoomTab = glib::Object::new();
        window.imp().tab_view.append(&tab);
        tab.chat_view().hold_test_recording();
        let app = app.upcast::<gtk::Application>();
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = ran.clone();
        let agreed = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen_tabs = agreed.clone();
        let dialog = super::confirm_discard_recordings(&app, move |tabs| {
            seen.set(true);
            seen_tabs.replace(tabs.to_vec());
        })
        .expect("a question");
        dialog.emit_by_name::<()>("response", &[&"confirm"]);
        assert!(ran.get());
        assert!(tab.has_recording());
        // A recording that appears during the export question wasn't asked about.
        let later: RoomTab = glib::Object::new();
        window.imp().tab_view.append(&later);
        later.chat_view().hold_test_recording();
        super::delete_held_recordings(&agreed.borrow());
        assert!(!tab.has_recording());
        assert!(later.has_recording());
    }
}
