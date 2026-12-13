//! Buddy list keys of a conversation window. Ctrl+Shift+B and Alt+Home raise the buddy list,
//! Alt+Home also shows Home, and with one tab Ctrl+Tab steps through the list.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::window::MatrixClientWindow;

pub(super) fn install(klass: &mut <super::imp::ChatWindow as ObjectSubclass>::Class) {
    // A conversation window has no list to collapse, so the key shows the list.
    klass.install_action("win.toggle-sidebar", None, |window, _, _| {
        raise_buddy_list(window.upcast_ref());
    });
    klass.install_action("win.show-home", None, |window, _, _| {
        if let Some(main) = raise_buddy_list(window.upcast_ref()) {
            let _ = WidgetExt::activate_action(&main, "win.show-home", None);
        }
    });
}

/// With fewer than two tabs, Ctrl+Tab and Ctrl+Page Up/Down step through the buddy list, which
/// lets a step continue from window to window.
pub(super) fn route_switch_keys(window: &super::ChatWindow) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _, state| {
            let Some(forward) = crate::window::switch_key(keyval, state) else {
                return glib::Propagation::Proceed;
            };
            let tabs = u32::try_from(window.imp().tab_view.n_pages()).unwrap_or(u32::MAX);
            let steps_the_list = crate::window::tab_key_target(true, tabs, false)
                == crate::window::TabKeys::BuddyList;
            let main = buddy_list_window(window.upcast_ref());
            match main {
                Some(main) if steps_the_list && window.visible_dialog().is_none() => {
                    main.roster_view().cycle_conversation(forward);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        }
    ));
    window.add_controller(keys);
}

fn raise_buddy_list(window: &gtk::Window) -> Option<MatrixClientWindow> {
    let Some(main) = buddy_list_window(window) else {
        let _ = WidgetExt::activate_action(window, "app.show-roster", None);
        return None;
    };
    main.set_visible(true);
    main.present();
    Some(main)
}

// A hidden window counts. Run in Background hides it.
fn buddy_list_window(window: &gtk::Window) -> Option<MatrixClientWindow> {
    let of_app = window.application().and_then(|app| {
        app.windows()
            .into_iter()
            .find_map(|other| other.downcast::<MatrixClientWindow>().ok())
    });
    of_app.or_else(|| {
        gtk::Window::list_toplevels()
            .into_iter()
            .find_map(|other| other.downcast::<MatrixClientWindow>().ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buddy_list_keys_raise_window() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        crate::settings::HOME_SURFACE.set(true);
        let main = MatrixClientWindow::new(&app);
        let chat = super::super::ChatWindow::new(&app);

        main.set_visible(false);
        WidgetExt::activate_action(&chat, "win.toggle-sidebar", None)
            .expect("the chat window has the action");
        assert!(main.is_visible(), "Ctrl+Shift+B shows list");

        main.set_visible(false);
        WidgetExt::activate_action(&chat, "win.show-home", None)
            .expect("the chat window has the action");
        let shown = main.is_visible();
        let home = main.showing_home();
        chat.destroy();
        main.destroy();
        crate::settings::HOME_SURFACE.set(false);
        assert!(shown, "Alt+Home shows list");
        assert!(home, "Alt+Home shows Home");
    }
}
