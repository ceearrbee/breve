//! New Room form. It can start the room inside a space, and a private room in a space can let the
//! space's members join without an invite.

use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Client;

use super::action_form;
use super::new_room_rows::{text_is_usable, AliasRow, AvatarRow};

/// `space` is the space to start the room in, set when the form opens from a space.
pub(crate) fn present_new_room(
    parent: &impl IsA<gtk::Widget>,
    client: Client,
    space: Option<String>,
) {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();

    let name_row = adw::EntryRow::builder()
        .title(gettextrs::gettext("Name"))
        .build();
    let topic_row = adw::EntryRow::builder()
        .title(gettextrs::gettext("Topic"))
        .input_hints(crate::support::widgets::PROSE)
        .build();
    let public_row = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Public"))
        .subtitle(gettextrs::gettext("Anyone can find and join this room"))
        .build();
    let encrypted_row = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Encrypted"))
        .subtitle(encryption_subtitle(false))
        .active(true)
        .build();

    let server = client
        .user_id()
        .map(|user| user.server_name().to_string())
        .unwrap_or_default();
    let address = AliasRow::new(&server);
    let avatar_row = AvatarRow::new();

    group.add(&name_row);
    group.add(&topic_row);
    group.add(&avatar_row.row);
    group.add(&public_row);
    group.add(&address.row);
    group.add(&encrypted_row);

    let spaces = SpaceRows::new();
    page.add(&group);
    page.add(&spaces.group);
    let form = action_form(
        &gettextrs::gettext("New Room"),
        &gettextrs::gettext("_Create"),
        &page,
    );
    let (window, create) = (form.dialog, form.action);
    spaces.load(&client, space, &public_row);
    let address = Rc::new(address);
    connect_form_rules(
        &name_row,
        &public_row,
        Some(&encrypted_row),
        &address,
        &create,
    );
    name_row
        .bind_property("text", &avatar_row.avatar, "text")
        .sync_create()
        .build();

    create.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        page,
        move |button| {
            let room = crate::matrix::NewRoom {
                name: name_row.text().to_string(),
                topic: topic_row.text().to_string(),
                public: public_row.is_active(),
                encrypted: encrypted_row.is_active(),
                space: spaces.chosen(),
                space_members_join: spaces.members_row.is_active(),
                alias_localpart: address.alias_localpart(public_row.is_active()),
                avatar_file: avatar_row.avatar_file(),
            };
            // Disable the form so typing a name can't re-enable Create and make a second room.
            // The new stamp also invalidates any pending hit lookup.
            let stamp = crate::support::generation::start_open();
            let (form, button) = (page, button.clone());
            form.set_sensitive(false);
            button.set_sensitive(false);
            let client = client.clone();
            let work = crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::create_room(&client, &room)
                    .await
                    .map(|room| room.room_id().to_owned())
            });
            // Hold strong references across the request. The room exists even if the user closed
            // the form, and it still opens.
            glib::spawn_future_local(async move {
                let result = work.await;
                form.set_sensitive(true);
                button.set_sensitive(true);
                show_result(&window, result, stamp);
            });
        }
    ));
    window.present(Some(parent));
}

fn show_result(
    window: &adw::Dialog,
    result: Result<matrix_sdk::ruma::OwnedRoomId, crate::matrix::CreateError>,
    stamp: u64,
) {
    match result {
        Ok(room_id) => {
            // The open action offers to invite users. The room has no other members yet.
            super::open_created(&room_id, stamp);
            window.close();
        }
        // The room exists. Close the dialog and tell the user, in the window behind it, that the
        // space didn't list the room.
        Err(crate::matrix::CreateError::SpaceLink(error)) => {
            tracing::warn!(%error, "space did not list new room");
            let parent = window.parent();
            window.close();
            if let Some(parent) = parent {
                crate::support::widgets::toast_near(
                    &parent,
                    &gettextrs::gettext("Created the room, but couldn't add it to the space."),
                );
            }
        }
        Err(crate::matrix::CreateError::AddressTaken) => {
            crate::support::widgets::toast_near(
                window,
                &gettextrs::gettext(
                    "Another room already has this address. Enter a different address.",
                ),
            );
        }
        Err(error) => {
            // The dialog stays open. A silent failure would look like a request still running.
            tracing::warn!(%error, "failed to create room");
            crate::support::widgets::toast_near(
                window,
                &gettextrs::gettext("Couldn't create the room"),
            );
        }
    }
}

/// Form rules for a room or space. It needs a name, and Enter in the name row creates it.
/// A public one shows an alias suggested from the name, and an invalid alias disables Create.
/// Anyone can read a public room, so it starts unencrypted. A space has no `encrypted_row`.
pub(super) fn connect_form_rules(
    name_row: &adw::EntryRow,
    public_row: &adw::SwitchRow,
    encrypted_row: Option<&adw::SwitchRow>,
    address: &Rc<AliasRow>,
    create: &gtk::Button,
) {
    // The rows hold these closures through their handlers, but each closure holds the rows weakly.
    let refresh = Rc::new(glib::clone!(
        #[weak]
        name_row,
        #[weak]
        public_row,
        #[weak]
        create,
        #[weak(rename_to = alias_row)]
        address.row,
        move || {
            let usable = text_is_usable(&alias_row.text(), public_row.is_active());
            create.set_sensitive(name_is_usable(&name_row.text()) && usable);
        }
    ));
    if let Some(encrypted_row) = encrypted_row {
        public_row.connect_active_notify(weak!(encrypted_row, move |public| {
            encrypted_row.set_active(!public.is_active());
            encrypted_row.set_subtitle(&encryption_subtitle(public.is_active()));
        }));
    }
    public_row.connect_active_notify(glib::clone!(
        #[weak(rename_to = alias_row)]
        address.row,
        #[strong]
        refresh,
        move |public| {
            alias_row.set_visible(public.is_active());
            refresh();
        }
    ));
    address.row.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    create.set_sensitive(false);
    name_row.connect_changed(glib::clone!(
        #[strong]
        address,
        move |row| {
            address.follow_name(&row.text());
            refresh();
        }
    ));
    name_row.connect_entry_activated(weak!(create, move |_| {
        if create.is_sensitive() {
            create.emit_clicked();
        }
    }));
}

pub(super) fn name_is_usable(name: &str) -> bool {
    !name.trim().is_empty()
}

fn encryption_subtitle(public: bool) -> String {
    if public {
        gettextrs::gettext(
            "Off for a public room, because anyone can join and read the messages. You can't turn encryption off later.",
        )
    } else {
        gettextrs::gettext("Only the members can read the messages. You can't turn it off later.")
    }
}

struct SpaceRows {
    group: adw::PreferencesGroup,
    choice: adw::ComboRow,
    members_row: adw::SwitchRow,
    ids: std::rc::Rc<std::cell::RefCell<Vec<Option<String>>>>,
}

impl SpaceRows {
    fn new() -> Self {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Space"))
            .visible(false)
            .build();
        let choice = adw::ComboRow::builder()
            .title(gettextrs::gettext("In the space"))
            .build();
        let members_row = adw::SwitchRow::builder()
            .title(gettextrs::gettext("Members of the space can join"))
            .subtitle(gettextrs::gettext("They can join without an invite"))
            .active(true)
            .build();
        group.add(&choice);
        group.add(&members_row);
        Self {
            group,
            choice,
            members_row,
            ids: std::rc::Rc::default(),
        }
    }

    fn chosen(&self) -> Option<matrix_sdk::ruma::OwnedRoomId> {
        let index = self.choice.selected() as usize;
        self.ids
            .borrow()
            .get(index)
            .cloned()
            .flatten()
            .and_then(|id| matrix_sdk::ruma::OwnedRoomId::try_from(id).ok())
    }

    fn load(&self, client: &Client, start: Option<String>, public_row: &adw::SwitchRow) {
        let client = client.clone();
        let (group, choice, members_row) = (
            self.group.clone(),
            self.choice.clone(),
            self.members_row.clone(),
        );
        let ids = self.ids.clone();
        // The members switch applies only to a private room in a space.
        let follow = glib::clone!(
            #[weak]
            choice,
            #[weak]
            members_row,
            #[weak]
            public_row,
            move || {
                members_row.set_visible(choice.selected() > 0 && !public_row.is_active());
            }
        );
        public_row.connect_active_notify(glib::clone!(
            #[strong]
            follow,
            move |_| follow()
        ));
        choice.connect_selected_notify(glib::clone!(
            #[strong]
            follow,
            move |_| follow()
        ));
        crate::support::widgets::on_tokio_ok(
            &self.group,
            async move { crate::matrix::manageable_spaces(&client).await },
            move |_, spaces| {
                if spaces.is_empty() {
                    return;
                }
                let mut labels = vec![gettextrs::gettext("No space")];
                let mut list = vec![None];
                for (id, name) in spaces {
                    labels.push(name);
                    list.push(Some(id));
                }
                let at = start
                    .as_ref()
                    .and_then(|start| list.iter().position(|id| id.as_ref() == Some(start)))
                    .unwrap_or(0);
                ids.replace(list);
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                choice.set_model(Some(&gtk::StringList::new(&labels)));
                choice.set_selected(u32::try_from(at).unwrap_or(0));
                group.set_visible(true);
                follow();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_without_space_plain_room() {
        skip_without_gtk!();
        let rows = SpaceRows::new();
        assert!(!rows.group.get_visible());
        assert!(rows.chosen().is_none());

        rows.ids
            .replace(vec![None, Some("!space:example.org".to_owned())]);
        rows.choice
            .set_model(Some(&gtk::StringList::new(&["No space", "A space"])));
        rows.choice.set_selected(1);
        assert_eq!(
            rows.chosen().map(|id| id.to_string()).as_deref(),
            Some("!space:example.org")
        );
        rows.choice.set_selected(0);
        assert!(rows.chosen().is_none());
    }

    #[test]
    fn room_needs_name() {
        assert!(super::name_is_usable("Lounge"));
        assert!(!super::name_is_usable(""));
        assert!(!super::name_is_usable("   "));
    }

    #[test]
    fn encryption_subtitle_matches_visibility() {
        let private = super::encryption_subtitle(false);
        let public = super::encryption_subtitle(true);
        assert!(private.contains("can't turn it off later"));
        assert!(public.contains("can't turn encryption off later"));
        assert!(public.contains("anyone can join"));
    }

    #[test]
    fn wired_form_frees_address_row() {
        skip_without_gtk!();
        let name_row = adw::EntryRow::new();
        let public_row = adw::SwitchRow::new();
        let encrypted_row = adw::SwitchRow::new();
        let create = gtk::Button::new();
        let address = Rc::new(AliasRow::new("example.org"));
        let (weak_address, weak_row) = (Rc::downgrade(&address), address.row.downgrade());
        connect_form_rules(
            &name_row,
            &public_row,
            Some(&encrypted_row),
            &address,
            &create,
        );
        public_row.set_active(true);
        name_row.set_text("Lounge");
        assert!(create.is_sensitive());
        drop((name_row, public_row, encrypted_row, create, address));
        crate::test_support::pump();
        assert!(weak_address.upgrade().is_none());
        assert!(weak_row.upgrade().is_none());
    }

    #[test]
    fn space_form_needs_name() {
        skip_without_gtk!();
        let name_row = adw::EntryRow::new();
        let public_row = adw::SwitchRow::new();
        let create = gtk::Button::new();
        let address = Rc::new(AliasRow::new("example.org"));
        connect_form_rules(&name_row, &public_row, None, &address, &create);
        assert!(!create.is_sensitive());
        name_row.set_text("Club");
        assert!(create.is_sensitive());
        public_row.set_active(true);
        assert!(address.row.is_visible());
    }

    #[test]
    fn public_room_starts_unencrypted() {
        skip_without_gtk!();
        let name_row = adw::EntryRow::new();
        let public_row = adw::SwitchRow::new();
        let encrypted_row = adw::SwitchRow::builder().active(true).build();
        let create = gtk::Button::new();
        let address = Rc::new(AliasRow::new("example.org"));
        connect_form_rules(
            &name_row,
            &public_row,
            Some(&encrypted_row),
            &address,
            &create,
        );
        public_row.set_active(true);
        assert!(!encrypted_row.is_active());
        public_row.set_active(false);
        assert!(encrypted_row.is_active());
    }
}
