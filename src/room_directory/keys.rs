//! Keys of Join a Room. Escape goes back from the details page, then clears the field, then closes.
//! An alert over the window keeps its own keys.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk;

use super::RoomDirectoryDialog;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Escape {
    /// Show the list again, at the narrow width.
    Back,
    ClearField,
    Close,
}

pub(crate) fn escape(details_pushed: bool, field_has_text: bool) -> Escape {
    if details_pushed {
        Escape::Back
    } else if field_has_text {
        Escape::ClearField
    } else {
        Escape::Close
    }
}

impl RoomDirectoryDialog {
    pub(super) fn setup_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| dialog.key_pressed(key, state)
        ));
        self.add_controller(keys);
    }

    pub(super) fn key_pressed(&self, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        // An alert over the window, or a menu, owns its keys.
        let in_menu = GtkWindowExt::focus(self)
            .is_some_and(|focus| focus.ancestor(gtk::Popover::static_type()).is_some());
        if self.visible_dialog().is_some() || in_menu {
            return glib::Propagation::Proceed;
        }
        let imp = self.imp();
        let control = state.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
        match key.to_lower() {
            gdk::Key::w if control && !shift => {
                gtk::prelude::GtkWindowExt::close(self);
                glib::Propagation::Stop
            }
            gdk::Key::l | gdk::Key::f if control => {
                imp.field.grab_focus();
                glib::Propagation::Stop
            }
            gdk::Key::Return | gdk::Key::KP_Enter if shift && !control => {
                self.copy_link();
                glib::Propagation::Stop
            }
            gdk::Key::Escape => {
                let pushed = imp.split.is_collapsed() && imp.split.shows_content();
                match escape(pushed, !imp.field.text().is_empty()) {
                    Escape::Back => imp.split.set_show_content(false),
                    Escape::ClearField => {
                        imp.field.set_text("");
                        imp.field.grab_focus();
                    }
                    Escape::Close => {
                        gtk::prelude::GtkWindowExt::close(self);
                    }
                }
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{escape, Escape};
    use adw::subclass::prelude::*;

    #[test]
    fn escape_backs_clears_then_closes() {
        assert_eq!(escape(true, true), Escape::Back);
        assert_eq!(escape(true, false), Escape::Back);
        assert_eq!(escape(false, true), Escape::ClearField);
        assert_eq!(escape(false, false), Escape::Close);
    }

    // An alert over the window, such as the ban-list question, takes its own Escape and Ctrl+W.
    // The window neither closes nor clears its field.
    #[test]
    fn window_ignores_keys_under_alert() {
        use adw::prelude::*;
        skip_without_gtk!();
        let window = super::RoomDirectoryDialog::default();
        window.present();
        let alert = adw::AlertDialog::new(Some("A Ban List Names This Room"), None);
        alert.add_response("cancel", "Cancel");
        alert.present(Some(&window));
        window.imp().field.set_text("abc");
        let none = gtk::gdk::ModifierType::empty();
        for (key, state) in [
            (gtk::gdk::Key::Escape, none),
            (gtk::gdk::Key::w, gtk::gdk::ModifierType::CONTROL_MASK),
            (gtk::gdk::Key::l, gtk::gdk::ModifierType::CONTROL_MASK),
        ] {
            assert_eq!(
                window.key_pressed(key, state),
                glib::Propagation::Proceed,
                "the window took {key:?}"
            );
        }
        assert_eq!(window.imp().field.text(), "abc", "field behind cleared");
        assert!(window.is_visible());
        window.close();
    }

    #[test]
    fn ctrl_w_closes_window() {
        use adw::prelude::*;
        skip_without_gtk!();
        let window = super::RoomDirectoryDialog::default();
        window.present();
        assert_eq!(
            window.key_pressed(gtk::gdk::Key::w, gtk::gdk::ModifierType::CONTROL_MASK),
            glib::Propagation::Stop
        );
        assert!(!window.is_visible());
    }
}
