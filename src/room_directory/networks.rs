//! Bridged networks of the user's homeserver in the server menu. Each network is its own directory.
//! Other servers show none, as the request names no server.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::RoomDirectoryDialog;
use crate::support::actions::simple_action;

impl RoomDirectoryDialog {
    pub(super) fn add_network_action(&self, group: &gio::SimpleActionGroup) {
        let network = gio::SimpleAction::new_stateful(
            "network",
            Some(glib::VariantTy::STRING),
            &String::new().to_variant(),
        );
        network.connect_change_state(weak!(self as dialog, move |action, value| {
            let Some(id) = value.and_then(glib::Variant::get::<String>) else {
                return;
            };
            action.set_state(&id.to_variant());
            dialog.network_chosen(&id);
        }));
        group.add_action(&network);
    }

    /// One read when the window opens. A homeserver with no bridges adds nothing to the menu.
    pub(super) fn load_networks(&self) {
        let Some(client) = self.client() else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::directory_networks(&client).await },
            |dialog, result| match result {
                Ok(networks) if !networks.is_empty() => {
                    dialog.imp().networks.replace(networks);
                    let at = dialog.chosen_server_index();
                    dialog.fill_servers(at);
                }
                Ok(_) => {}
                Err(error) => tracing::info!(%error, "failed to load homeserver networks"),
            },
        );
    }

    /// The menu section under the user's homeserver: Matrix, then each network.
    pub(super) fn network_section(&self) -> Option<gio::Menu> {
        let networks = self.imp().networks.borrow();
        if networks.is_empty() {
            return None;
        }
        let section = gio::Menu::new();
        let matrix = gio::MenuItem::new(Some(&gettextrs::gettext("Matrix Rooms")), None);
        matrix.set_action_and_target_value(Some("directory.network"), Some(&"".to_variant()));
        section.append_item(&matrix);
        for network in networks.iter() {
            let label = network_label(&network.desc, &network.protocol);
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(
                Some("directory.network"),
                Some(&network.instance_id.to_variant()),
            );
            section.append_item(&item);
        }
        Some(section)
    }

    /// The label of the server button: the network while one is chosen.
    pub(super) fn network_button_label(&self) -> Option<String> {
        let state = self.imp().state.borrow();
        let id = state.network.as_ref()?;
        self.imp()
            .networks
            .borrow()
            .iter()
            .find(|known| &known.instance_id == id)
            .map(|known| network_label(&known.desc, &known.protocol))
    }

    pub(super) fn set_network_mark(&self, id: &str) {
        if let Some(action) = self
            .imp()
            .menu_actions
            .get()
            .and_then(|group| simple_action(group, "network"))
        {
            action.set_state(&id.to_variant());
        }
    }

    fn chosen_server_index(&self) -> usize {
        let state = self.imp().state.borrow();
        state
            .server
            .as_ref()
            .and_then(|server| {
                state
                    .servers
                    .iter()
                    .position(|seen| seen == server.as_str())
            })
            .unwrap_or(0)
    }

    // A network belongs to the user's homeserver. Selecting one also selects that server.
    fn network_chosen(&self, id: &str) {
        let network = (!id.is_empty()).then(|| id.to_owned());
        let label = {
            let networks = self.imp().networks.borrow();
            let state = self.imp().state.borrow();
            let own = state.servers.first().cloned().unwrap_or_default();
            networks
                .iter()
                .find(|known| Some(&known.instance_id) == network.as_ref())
                .map_or(own, |known| network_label(&known.desc, &known.protocol))
        };
        self.imp().server_button.set_label(&label);
        // The menu marks the user's homeserver, which holds the network.
        if let Some(own) = self.imp().state.borrow().servers.first() {
            self.set_server_mark(own);
        }
        {
            let mut state = self.imp().state.borrow_mut();
            if state.network == network && state.server.is_none() {
                return;
            }
            state.network = network;
            state.server = None;
        }
        self.run_field();
    }
}

/// `Libera (irc)`: the name the bridge gives, then its protocol.
pub(super) fn network_label(desc: &str, protocol: &str) -> String {
    if desc.is_empty() {
        protocol.to_owned()
    } else {
        format!("{desc} ({protocol})")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn network_named_with_protocol() {
        assert_eq!(super::network_label("Libera", "irc"), "Libera (irc)");
        assert_eq!(super::network_label("", "irc"), "irc");
    }
}
