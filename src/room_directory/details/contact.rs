//! Contact section: owners, admins and moderators of a readable room, with status and local time
//! from their profiles (MSC4133, MSC4426) and the support contact (MSC1929) of the alias server.
//! Sends no request until it opens. Report Room (MSC4151) goes to the user's homeserver.

use adw::prelude::*;
use futures_util::StreamExt;

use super::{note, section, ContactState, ContactUser, Data};
use crate::domain::directory::contact::{top_power_users, SupportContact};
use crate::room_directory::RoomDirectoryDialog;

const AT_ONCE: usize = 3;

impl RoomDirectoryDialog {
    pub(super) fn render_contact(&self, slot: &gtk::Box, data: &Data) {
        let content = section(slot, &gettextrs::gettext("Contact"));
        let expander = gtk::Expander::builder()
            .label(gettextrs::gettext("Admins and Moderators"))
            .expanded(data.contact_shown)
            .build();
        let inside = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(6)
            .build();
        match &data.contact {
            ContactState::Closed => {}
            ContactState::Waiting | ContactState::Loading => {
                let spinner = adw::Spinner::new();
                spinner.set_halign(gtk::Align::Start);
                inside.append(&spinner);
            }
            ContactState::Open {
                contact_users: people,
                support,
            } => {
                self.fill_contact_users(&inside, data, people);
                self.fill_support(&inside, support.as_ref());
            }
        }
        expander.set_child(Some(&inside));
        expander.connect_expanded_notify(weak!(self as dialog, move |expander| {
            let shown = expander.is_expanded();
            dialog.update(dialog.current_details(), |data| data.contact_shown = shown);
            if shown {
                dialog.open_contact();
            }
        }));
        content.append(&expander);
        let own = self
            .client()
            .and_then(|client| client.user_id().map(|user| user.server_name().to_string()))
            .unwrap_or_default();
        let report = gtk::Button::builder()
            .label(gettextrs::gettext("Report Room to {server}").replace("{server}", &own))
            .halign(gtk::Align::Start)
            .css_classes(["flat"])
            .build();
        report.connect_clicked(weak!(self as dialog, move |_| dialog.report_room()));
        content.append(&report);
    }

    fn fill_contact_users(&self, inside: &gtk::Box, data: &Data, list: &[ContactUser]) {
        if data.read_state().is_none() {
            inside.append(&note(&gettextrs::gettext(
                "Only members can see room admins and moderators.",
            )));
            return;
        }
        if list.is_empty() {
            inside.append(&note(&gettextrs::gettext(
                "No admins or moderators listed.",
            )));
        }
        for person in list {
            let mut lines = vec![crate::domain::roles::label(person.power_user.role)];
            if let Some(time) = &person.local_time {
                lines.push(gettextrs::gettext("Local time {time}").replace("{time}", time));
            }
            if let Some(status) = &person.status {
                lines.push(status.clone());
            }
            let row = gtk::Box::builder().spacing(8).build();
            let text = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .hexpand(true)
                .build();
            text.append(
                &gtk::Label::builder()
                    .label(&person.power_user.user_id)
                    .xalign(0.0)
                    .selectable(true)
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .build(),
            );
            text.append(&note(&lines.join(" · ")));
            row.append(&text);
            row.append(&self.message_button(&person.power_user.user_id));
            inside.append(&row);
        }
    }

    fn fill_support(&self, inside: &gtk::Box, support: Option<&SupportContact>) {
        let Some(support) = support else {
            inside.append(&note(&gettextrs::gettext(
                "This homeserver lists no support contact.",
            )));
            return;
        };
        inside.append(&note(&gettextrs::gettext("Homeserver support contact")));
        for person in &support.entries {
            let row = gtk::Box::builder().spacing(8).build();
            let text = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .hexpand(true)
                .build();
            let id = person
                .matrix_id
                .clone()
                .or_else(|| person.email.clone())
                .unwrap_or_default();
            text.append(
                &gtk::Label::builder()
                    .label(&id)
                    .xalign(0.0)
                    .selectable(true)
                    .ellipsize(gtk::pango::EllipsizeMode::Middle)
                    .build(),
            );
            text.append(&note(&person.role_label()));
            row.append(&text);
            if let Some(matrix_id) = &person.matrix_id {
                row.append(&self.message_button(matrix_id));
            }
            if let Some(email) = person.email.clone() {
                let copy = gtk::Button::with_label(&gettextrs::gettext("Copy Email"));
                copy.set_valign(gtk::Align::Center);
                copy.connect_clicked(weak!(self as dialog, move |button| {
                    button.clipboard().set_text(&email);
                    dialog.toast(&gettextrs::gettext("Email address copied"));
                }));
                row.append(&copy);
            }
            inside.append(&row);
        }
        if let Some(page) = support.page.clone() {
            let open = gtk::Button::builder()
                .label(gettextrs::gettext("Open Support Page"))
                .halign(gtk::Align::Start)
                .tooltip_text(&page)
                .build();
            open.connect_clicked(weak!(self as dialog, move |_| {
                crate::support::uri::open_link_from(&dialog, &page);
            }));
            inside.append(&open);
        }
    }

    /// Asks before it opens or starts a direct message.
    fn message_button(&self, user_id: &str) -> gtk::Button {
        let button = gtk::Button::with_label(&gettextrs::gettext("Message"));
        button.set_valign(gtk::Align::Center);
        button.update_property(&[gtk::accessible::Property::Label(
            &gettextrs::gettext("Message {person}").replace("{person}", user_id),
        )]);
        let user_id = user_id.to_owned();
        button.connect_clicked(weak!(self as dialog, move |_| dialog.message_user(&user_id)));
        button
    }

    /// Reads the profiles and the support file once. Before the room state arrives, the section
    /// waits for it. The state names the users.
    pub(crate) fn open_contact(&self) {
        let Some(data) = self.data() else {
            return;
        };
        if !matches!(data.contact, ContactState::Closed) {
            return;
        }
        let generation = self.current_details();
        let waits = data.state.is_none();
        let next = if waits {
            ContactState::Waiting
        } else {
            ContactState::Loading
        };
        if !self.update(generation, |data| data.contact = next) {
            return;
        }
        self.rerender(super::Section::after(super::Cause::Contact));
        if !waits {
            self.load_contact(generation);
        }
    }

    pub(super) fn load_contact(&self, generation: u64) {
        let (Some(client), Some(data)) = (self.client(), self.data()) else {
            return;
        };
        let list = data
            .read_state()
            .map(|state| top_power_users(&state.owners(), &state.power_users))
            .unwrap_or_default();
        let server = support_server(&data);
        crate::support::widgets::on_tokio(
            self,
            async move {
                let people: Vec<ContactUser> = futures_util::stream::iter(list)
                    .map(|person| {
                        let client = client.clone();
                        async move {
                            let (status, zone) = match matrix_sdk::ruma::OwnedUserId::try_from(
                                person.user_id.as_str(),
                            ) {
                                Ok(user) => crate::matrix::contact_fields(&client, &user).await,
                                Err(_) => (None, None),
                            };
                            ContactUser {
                                power_user: person,
                                status,
                                local_time: zone
                                    .as_deref()
                                    .and_then(crate::support::time::time_in_zone),
                            }
                        }
                    })
                    .buffered(AT_ONCE)
                    .collect()
                    .await;
                let support = match server {
                    Some(server) => crate::matrix::support_contact::support_contact(&server).await,
                    None => None,
                };
                (people, support)
            },
            move |dialog, loaded| {
                // A stopped load closes the section. Opening it again retries.
                let contact = loaded.map_or(ContactState::Closed, |(people, support)| {
                    ContactState::Open {
                        contact_users: people,
                        support,
                    }
                });
                if dialog.update(generation, |data| data.contact = contact) {
                    dialog.rerender(super::Section::after(super::Cause::Contact));
                }
            },
        );
    }
}

// The homeserver of the room alias, else of the room ID, else the directory's server.
fn support_server(data: &Data) -> Option<String> {
    data.room
        .alias
        .as_ref()
        .map(|alias| alias.server_name().to_string())
        .or_else(|| data.room.id_server().map(ToOwned::to_owned))
        .or_else(|| (!data.listed_by.is_empty()).then(|| data.listed_by.clone()))
}
