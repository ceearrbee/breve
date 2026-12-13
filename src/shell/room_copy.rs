//! Copy actions for a room, offered on right-click and long press.
//! Each menu item carries its text as the `copy` action target.

use adw::prelude::*;
use gtk::gio;

use crate::models::RoomObject;

pub(crate) const COPY: &str = "copy";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Handles {
    pub name: String,
    pub main_alias: Option<String>,
    /// The other user of a direct message.
    pub user_id: Option<String>,
    pub room_id: String,
    /// Link that opens the room; `None` for a direct message.
    pub invite_link: Option<String>,
}

/// Link to `sdk_room`: its alias if it has one, otherwise its ID with `via` servers taken
/// from the ID and from the user's own homeserver.
pub(crate) fn room_link(
    sdk_room: &matrix_sdk::Room,
    alias: Option<&matrix_sdk::ruma::RoomAliasId>,
) -> String {
    let mut via: Vec<matrix_sdk::ruma::OwnedServerName> = Vec::new();
    for server in [
        sdk_room.room_id().server_name(),
        sdk_room
            .client()
            .user_id()
            .map(matrix_sdk::ruma::UserId::server_name),
    ]
    .into_iter()
    .flatten()
    {
        if !via.iter().any(|seen| seen == server) {
            via.push(server.to_owned());
        }
    }
    crate::domain::matrix_uri::invite_link(alias, sdk_room.room_id(), &via)
}

impl Handles {
    pub(crate) fn of(room: &RoomObject) -> Self {
        let user_id = room.direct_user_id();
        let sdk_room = room.room();
        let alias = sdk_room.as_ref().and_then(|room| room.canonical_alias());
        let invite_link = sdk_room
            .as_ref()
            .filter(|_| !room.is_direct())
            .map(|sdk_room| room_link(sdk_room, alias.as_deref()));
        Self {
            name: room.display_name(),
            main_alias: alias.map(|alias| alias.to_string()),
            user_id: (room.is_direct() && !user_id.is_empty()).then_some(user_id),
            room_id: room.room_id(),
            invite_link,
        }
    }

    // Skips parts that are absent or blank.
    fn parts(&self) -> Vec<(Part, String)> {
        let known = |text: &str| !text.trim().is_empty();
        let mut parts = Vec::new();
        if known(&self.name) {
            parts.push((Part::Name, self.name.clone()));
        }
        if let Some(alias) = self.main_alias.as_ref().filter(|text| known(text)) {
            parts.push((Part::CanonicalAlias, alias.clone()));
        }
        if let Some(link) = self.invite_link.as_ref().filter(|text| known(text)) {
            parts.push((Part::InviteLink, link.clone()));
        }
        if let Some(user_id) = self.user_id.as_ref().filter(|text| known(text)) {
            parts.push((Part::UserId, user_id.clone()));
        }
        if known(&self.room_id) {
            parts.push((Part::RoomId, self.room_id.clone()));
        }
        parts
    }

    pub(crate) fn entries(&self) -> Vec<(String, String)> {
        self.parts()
            .into_iter()
            .map(|(part, text)| (part.label(), text))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Name,
    CanonicalAlias,
    InviteLink,
    UserId,
    RoomId,
}

impl Part {
    // Label in the standalone menu.
    fn label(self) -> String {
        match self {
            Self::Name => gettextrs::gettext("Copy Name"),
            Self::CanonicalAlias => gettextrs::gettext("Copy Address"),
            Self::InviteLink => gettextrs::gettext("Copy Invite Link"),
            Self::UserId => gettextrs::gettext("Copy User ID"),
            Self::RoomId => gettextrs::gettext("Copy Room ID"),
        }
    }

    // Label under the Copy submenu, with its mnemonic.
    fn short_label(self) -> String {
        match self {
            Self::Name => gettextrs::gettext("_Name"),
            Self::CanonicalAlias => gettextrs::gettext("_Address"),
            Self::InviteLink => gettextrs::gettext("_Invite Link"),
            Self::UserId => gettextrs::gettext("_User ID"),
            Self::RoomId => gettextrs::gettext("_Room ID"),
        }
    }
}

/// The Copy submenu: same items as [`menu`].
pub(crate) fn submenu(handles: &Handles, action: &str) -> gio::Menu {
    let menu = gio::Menu::new();
    for (part, text) in handles.parts() {
        let item = gio::MenuItem::new(Some(&part.short_label()), None);
        item.set_action_and_target_value(Some(action), Some(&text.to_variant()));
        menu.append_item(&item);
    }
    menu
}

/// Menu of `handles`, each item targeting `action` in a group that holds [`copy_action`].
pub(crate) fn menu(handles: &Handles, action: &str) -> gio::Menu {
    let menu = gio::Menu::new();
    for (label, text) in handles.entries() {
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some(action), Some(&text.to_variant()));
        menu.append_item(&item);
    }
    menu
}

pub(crate) fn copy_action() -> gio::SimpleAction {
    let action = gio::SimpleAction::new(COPY, Some(glib::VariantTy::STRING));
    action.connect_activate(|_, target| {
        let Some(text) = target.and_then(glib::Variant::get::<String>) else {
            return;
        };
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().set_text(&text);
        }
    });
    action
}

const GROUP: &str = "room-copy";

/// Attaches the room menu to `widget`, opened by right-click and long press. The caller handles
/// keyboard access through [`pop_from_keyboard`]. `handles` runs when the menu opens and sees
/// the room's current state.
pub(crate) fn attach(
    widget: &impl IsA<gtk::Widget>,
    handles: impl Fn() -> Option<Handles> + 'static,
) {
    let widget = widget.as_ref().clone();
    let group = gio::SimpleActionGroup::new();
    group.add_action(&copy_action());
    widget.insert_action_group(GROUP, Some(&group));
    crate::support::platform::on_context_press(&widget, move |widget, x, y| {
        pop_menu(widget, handles().as_ref(), x, y);
    });
    // A label can't take focus, so the room header calls `pop_from_keyboard` for keyboard access.
}

/// Opens the menu under `widget` for keyboard use. Returns whether it was shown.
pub(crate) fn pop_from_keyboard(widget: &gtk::Widget, handles: Option<&Handles>) -> bool {
    let (x, y) = (f64::from(widget.width()) / 2.0, f64::from(widget.height()));
    pop_menu(widget, handles, x, y)
}

// Returns whether the menu was shown.
fn pop_menu(widget: &gtk::Widget, handles: Option<&Handles>, x: f64, y: f64) -> bool {
    // A popover on an unrooted parent segfaults when popped up.
    let Some(handles) = handles else {
        return false;
    };
    if widget.root().is_none() {
        return false;
    }
    let popover = gtk::PopoverMenu::from_model(Some(&menu(handles, &format!("{GROUP}.{COPY}"))));
    popover.set_parent(widget);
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
    use super::*;

    #[test]
    fn copy_items_use_header_capitalization() {
        let handles = Handles {
            user_id: Some("@alice:example.org".to_owned()),
            ..group_room()
        };
        let menu = menu(&handles, "row.copy");
        assert_eq!(menu.n_items(), 4);
        assert!(crate::support::menu_case::broken(&menu).is_empty());
    }

    fn group_room() -> Handles {
        Handles {
            name: "Team".to_owned(),
            main_alias: Some("#team:example.org".to_owned()),
            user_id: None,
            room_id: "!abc:example.org".to_owned(),
            invite_link: None,
        }
    }

    fn texts(handles: &Handles) -> Vec<String> {
        handles
            .entries()
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }

    #[test]
    fn room_offers_name_alias_id() {
        assert_eq!(
            texts(&group_room()),
            ["Team", "#team:example.org", "!abc:example.org"]
        );
    }

    #[test]
    fn room_without_alias_offers_none() {
        let handles = Handles {
            main_alias: None,
            ..group_room()
        };
        assert_eq!(texts(&handles), ["Team", "!abc:example.org"]);
        let blank = Handles {
            main_alias: Some("  ".to_owned()),
            ..group_room()
        };
        assert_eq!(texts(&blank), ["Team", "!abc:example.org"]);
    }

    #[test]
    fn direct_message_offers_other_person() {
        let handles = Handles {
            name: "Alice".to_owned(),
            main_alias: None,
            user_id: Some("@alice:example.org".to_owned()),
            room_id: "!dm:example.org".to_owned(),
            invite_link: None,
        };
        assert_eq!(
            texts(&handles),
            ["Alice", "@alice:example.org", "!dm:example.org"]
        );
    }

    #[test]
    fn room_offers_link_after_address() {
        let handles = Handles {
            invite_link: Some("https://matrix.to/#/%23trip:hs".to_owned()),
            ..group_room()
        };
        let labels: Vec<String> = handles
            .entries()
            .into_iter()
            .map(|(label, _)| label)
            .collect();
        let alias_at = labels.iter().position(|label| label == "Copy Address");
        let invite_at = labels.iter().position(|label| label == "Copy Invite Link");
        assert!(
            alias_at.is_some() && invite_at == alias_at.map(|at| at + 1),
            "{labels:?}"
        );
    }

    #[test]
    fn submenu_names_each_part_once() {
        use crate::support::menu_case::rules;
        let handles = Handles {
            user_id: Some("@alice:example.org".to_owned()),
            invite_link: Some("https://matrix.to/#/%23team:hs".to_owned()),
            ..group_room()
        };
        let menu = submenu(&handles, "row.copy");
        let read = rules::sections(&menu);
        assert!(rules::faults(&read).is_empty());
        assert_eq!(
            rules::plain_labels(&read),
            [vec!["Name", "Address", "Invite Link", "User ID", "Room ID"]]
        );
        assert!(read[0]
            .iter()
            .all(|item| item.action.as_deref() == Some("row.copy")));
        assert_eq!(submenu(&Handles::default(), "row.copy").n_items(), 0);
    }

    #[test]
    fn unknown_room_offers_nothing() {
        assert!(Handles::default().entries().is_empty());
    }

    #[test]
    fn each_menu_item_carries_text() {
        let menu = menu(&group_room(), "room-copy.copy");
        assert_eq!(menu.n_items(), 3);
        for (index, (_, text)) in group_room().entries().into_iter().enumerate() {
            let index = i32::try_from(index).expect("small");
            let action = menu
                .item_attribute_value(index, gio::MENU_ATTRIBUTE_ACTION, None)
                .and_then(|value| value.get::<String>());
            let target = menu
                .item_attribute_value(index, gio::MENU_ATTRIBUTE_TARGET, None)
                .and_then(|value| value.get::<String>());
            assert_eq!(action.as_deref(), Some("room-copy.copy"));
            assert_eq!(target, Some(text));
        }
    }
}
