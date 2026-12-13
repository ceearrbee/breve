//! `app.show-around` runs the walk for one part of Breve, from Learn Breve in Help.

use super::*;
use crate::onboarding::walks::{self, WalkId};

impl MatrixClientApplication {
    /// A part that is already on screen starts its walk at once. Any other part opens first, and
    /// its walk starts when it appears.
    pub(super) fn setup_show_around_action(&self, window: &MatrixClientWindow) {
        let action = gio::SimpleAction::new("show-around", Some(glib::VariantTy::STRING));
        action.connect_activate(glib::clone!(
            #[weak(rename_to = app)]
            self,
            #[weak]
            window,
            move |_, target| {
                let Some(id) = target
                    .and_then(glib::Variant::str)
                    .and_then(WalkId::from_key)
                else {
                    return;
                };
                if !walks::request(id) {
                    app.open_for_walk(id, &window);
                }
            }
        ));
        self.add_action(&action);
    }

    fn open_for_walk(&self, id: WalkId, window: &MatrixClientWindow) {
        match id {
            WalkId::Home => {
                window.present();
                window.select_home();
            }
            WalkId::Conversation | WalkId::RoomSettings => {
                let Some(tab) = self.front_room_tab() else {
                    walks::cancel_request();
                    // The request comes from Help, so show the toast in the window the user is in.
                    crate::support::widgets::toast_in_active_window(&gettextrs::gettext(
                        "Open a conversation first.",
                    ));
                    return;
                };
                if let Some(root) = tab.root().and_downcast::<gtk::Window>() {
                    root.present();
                }
                if id == WalkId::RoomSettings {
                    tab.present_room_settings();
                }
            }
            WalkId::Settings => self.activate_action("preferences", None),
            WalkId::Requests => self.activate_action("requests", None),
        }
    }

    fn front_room_tab(&self) -> Option<crate::room_tab::RoomTab> {
        self.windows()
            .iter()
            .find_map(crate::chat_window::selected_room_tab)
    }
}
