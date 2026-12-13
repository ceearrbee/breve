use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{RoomObject, RoomSettingsWindow};

impl RoomSettingsWindow {
    /// The list is empty where the power levels don't allow bans.
    pub(super) fn load_banned(&self) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let stamp = self.imp().banned_load.bump();
        crate::support::widgets::on_tokio_ok(
            self,
            {
                let room = room.clone();
                async move { crate::matrix::moderation::banned(&room).await }
            },
            move |window, people| {
                if window.imp().banned_load.is_current(stamp) {
                    window.show_banned(&room, people);
                }
            },
        );
    }

    // Paged: a large public room can have thousands of bans.
    fn show_banned(
        &self,
        room: &matrix_sdk::Room,
        banned_members: Result<
            Vec<crate::matrix::BannedMember>,
            crate::domain::error_text::Failure,
        >,
    ) {
        let imp = self.imp();
        // Title and description aren't rows, so they stay.
        while let Some(row) = imp.banned_group.row(0) {
            imp.banned_group.remove(&row);
        }
        // A failed load isn't an empty list.
        let banned_members = match banned_members {
            Ok(people) => people,
            Err(failure) => {
                imp.banned_group.set_description(failure.words().as_deref());
                let window = self.downgrade();
                imp.banned_group.add(&crate::support::widgets::retry_row(
                    &gettextrs::gettext("Couldn't Load the Banned People"),
                    move || {
                        if let Some(window) = window.upgrade() {
                            window.load_banned();
                        }
                    },
                ));
                imp.banned_group.set_visible(true);
                imp.permissions_page.set_visible(true);
                self.refresh_sidebar();
                return;
            }
        };
        imp.banned_group.set_description(None);
        imp.banned_group.set_visible(!banned_members.is_empty());
        if banned_members.is_empty() {
            return;
        }
        let room_id = room.room_id().as_str();
        let bot = crate::moderation::bot::offers(room_id, crate::moderation::bot::BotAction::Unban);
        let list = crate::moderation::bot::list::has_list(room_id);
        let (window, room) = (self.downgrade(), room.clone());
        crate::support::paged::append_paged(
            &*imp.banned_group,
            std::rc::Rc::new(banned_members),
            &gettextrs::gettext("Show More People"),
            std::rc::Rc::new(move |person: &crate::matrix::BannedMember| {
                let row = banned_row(person, unban_action(&window, &room, person));
                // One menu for the extra actions keeps the name's width.
                if bot || list {
                    row.add_suffix(&more_menu(&room, person, bot, list));
                }
                row.upcast()
            }),
        );
        imp.permissions_page.set_visible(true);
        self.refresh_sidebar();
    }
}

fn banned_row(
    person: &crate::matrix::BannedMember,
    unban: impl Fn(&gtk::Button) + 'static,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&banned_name(person)))
        .subtitle(glib::markup_escape_text(banned_subtitle(person)))
        .build();
    let button = gtk::Button::with_label(&crate::moderation::Action::Unban.verb());
    button.set_valign(gtk::Align::Center);
    button.connect_clicked(move |button| unban(button));
    row.add_suffix(&button);
    row
}

fn more_menu(
    room: &matrix_sdk::Room,
    person: &crate::matrix::BannedMember,
    bot: bool,
    list: bool,
) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let name = banned_name(person);
    button.set_tooltip_text(Some(&gettextrs::gettext("More unban actions")));
    button.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("More unban actions for {name}").replace(
            "{name}",
            crate::support::chars::prefix(&name, NAME_IN_LABEL),
        ),
    )]);
    let group = gtk::gio::SimpleActionGroup::new();
    let menu = gtk::gio::Menu::new();
    let anchor = button.downgrade();
    if bot {
        let action = gtk::gio::SimpleAction::new("bot-unban", None);
        let (room, target, anchor) = (room.clone(), target_of(person), anchor.clone());
        action.connect_activate(move |_, _| {
            if let Some(anchor) = anchor.upgrade() {
                crate::moderation::bot::begin(
                    &anchor,
                    &room,
                    target.clone(),
                    crate::moderation::bot::BotAction::Unban,
                );
            }
        });
        group.add_action(&action);
        menu.append(
            Some(&gettextrs::gettext("Send Bot Unban…")),
            Some("banned.bot-unban"),
        );
    }
    if list {
        let action = gtk::gio::SimpleAction::new("list-remove", None);
        let (room, target) = (room.clone(), target_of(person));
        action.connect_activate(move |_, _| {
            if let Some(anchor) = anchor.upgrade() {
                crate::moderation::bot::list::remove(&anchor, &room, target.clone());
            }
        });
        group.add_action(&action);
        menu.append(
            Some(&gettextrs::gettext("Remove from Ban List…")),
            Some("banned.list-remove"),
        );
    }
    button.insert_action_group("banned", Some(&group));
    button.set_menu_model(Some(&menu));
    button
}

const NAME_IN_LABEL: usize = 80;

fn banned_name(person: &crate::matrix::BannedMember) -> String {
    crate::models::member_display_name(person.display_name.as_deref(), person.user_id.as_str())
}

fn target_of(person: &crate::matrix::BannedMember) -> crate::moderation::Target {
    crate::moderation::Target {
        user_id: person.user_id.clone(),
        name: banned_name(person),
    }
}

fn banned_subtitle(person: &crate::matrix::BannedMember) -> &str {
    person
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty())
        .unwrap_or(person.user_id.as_str())
}

fn unban_action(
    window: &glib::WeakRef<RoomSettingsWindow>,
    room: &matrix_sdk::Room,
    person: &crate::matrix::BannedMember,
) -> impl Fn(&gtk::Button) + 'static {
    let target = target_of(person);
    let (room, window) = (room.clone(), window.clone());
    move |button| {
        let Some(window) = window.upgrade() else {
            return;
        };
        crate::moderation::moderate(
            button,
            room.clone(),
            crate::moderation::Action::Unban,
            target.clone(),
            "",
            false,
            weak!(window, move || window.load_banned()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn banned(reason: Option<&str>, name: Option<&str>) -> crate::matrix::BannedMember {
        crate::matrix::BannedMember {
            user_id: matrix_sdk::ruma::owned_user_id!("@bob:example.org"),
            display_name: name.map(ToOwned::to_owned),
            reason: reason.map(ToOwned::to_owned),
        }
    }

    #[test]
    fn banned_subtitle_reason_or_id() {
        assert_eq!(banned_subtitle(&banned(Some("spam"), None)), "spam");
        assert_eq!(
            banned_subtitle(&banned(Some("  "), None)),
            "@bob:example.org"
        );
        assert_eq!(banned_subtitle(&banned(None, None)), "@bob:example.org");
    }

    #[test]
    fn banned_row_targets_named_person() {
        let target = target_of(&banned(Some("spam"), Some("Bob")));
        assert_eq!(target.user_id, "@bob:example.org");
        assert_eq!(target.name, "Bob");
        assert_eq!(target_of(&banned(None, None)).name, "@bob:example.org");
    }

    fn mock_room() -> (impl Sized, matrix_sdk::Room) {
        let runtime = crate::test_support::current_runtime();
        runtime.block_on(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!bans:localhost"),
            )
            .await;
            (server, room)
        })
    }

    fn banned_members(count: usize) -> Vec<crate::matrix::BannedMember> {
        (0..count)
            .map(|n| crate::matrix::BannedMember {
                user_id: matrix_sdk::ruma::OwnedUserId::try_from(format!("@user{n}:example.org"))
                    .expect("an id"),
                display_name: None,
                reason: None,
            })
            .collect()
    }

    fn rows(window: &RoomSettingsWindow) -> Vec<gtk::Widget> {
        let group = &window.imp().banned_group;
        (0..).map_while(|index| group.row(index)).collect()
    }

    fn more(window: &RoomSettingsWindow) -> Option<adw::ButtonRow> {
        rows(window).last()?.clone().downcast().ok()
    }

    #[test]
    fn other_unbans_share_one_menu() {
        skip_without_gtk!();
        let (_server, room) = mock_room();
        let person = banned(None, Some("Bob"));
        let items = |bot, list| {
            more_menu(&room, &person, bot, list)
                .menu_model()
                .map(|model| model.n_items())
        };
        assert_eq!(items(true, true), Some(2));
        assert_eq!(items(true, false), Some(1));
        assert_eq!(items(false, true), Some(1));
    }

    #[test]
    fn long_ban_list_pages() {
        skip_without_gtk!();
        let (_server, room) = mock_room();
        let window = RoomSettingsWindow::default();
        window.show_banned(&room, Ok(banned_members(250)));
        let page = crate::domain::paging::PAGE;
        assert_eq!(rows(&window).len(), page + 1, "page and more row");
        assert_eq!(
            more(&window).expect("a row for more").title(),
            "Show More People"
        );

        more(&window)
            .expect("a row for more")
            .emit_by_name::<()>("activated", &[]);
        assert_eq!(rows(&window).len(), 2 * page + 1);
        more(&window)
            .expect("a row for more")
            .emit_by_name::<()>("activated", &[]);
        assert_eq!(rows(&window).len(), 250, "last page");
        assert!(more(&window).is_none());
    }

    #[test]
    fn second_load_replaces_rows() {
        skip_without_gtk!();
        let (_server, room) = mock_room();
        let window = RoomSettingsWindow::default();
        let page = crate::domain::paging::PAGE;
        window.show_banned(&room, Ok(banned_members(250)));
        window.show_banned(&room, Ok(banned_members(250)));
        assert_eq!(rows(&window).len(), page + 1);

        window.show_banned(&room, Ok(banned_members(3)));
        assert_eq!(rows(&window).len(), 3);
        assert!(more(&window).is_none());
        assert!(window.imp().banned_group.get_visible());

        window.show_banned(&room, Ok(Vec::new()));
        assert!(rows(&window).is_empty());
        assert!(!window.imp().banned_group.get_visible());
    }

    #[test]
    fn failed_ban_load_clears_rows() {
        skip_without_gtk!();
        let (_server, room) = mock_room();
        let window = RoomSettingsWindow::default();
        window.show_banned(&room, Ok(banned_members(250)));
        window.show_banned(&room, Err(crate::domain::error_text::Failure::text("x")));
        let rows = rows(&window);
        assert_eq!(rows.len(), 1, "retry row");
        assert!(window.imp().banned_group.get_visible());
        assert_eq!(
            rows[0]
                .downcast_ref::<adw::ActionRow>()
                .map(|row| row.title().to_string())
                .as_deref(),
            Some("Couldn&apos;t Load the Banned People"),
            "title is Pango markup"
        );
    }

    #[test]
    fn unban_button_runs_its_action() {
        skip_without_gtk!();
        let ran = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = ran.clone();
        let row = banned_row(&banned(Some("spam"), Some("Bob")), move |_| seen.set(true));
        assert_eq!(row.title(), "Bob");
        assert_eq!(row.subtitle().as_deref(), Some("spam"));
        let button = row
            .last_child()
            .and_then(|suffix| find_button(&suffix))
            .expect("an Unban button");
        assert_eq!(button.label().as_deref(), Some("Unban"));
        button.emit_clicked();
        assert!(ran.get());
    }

    // `AdwActionRow` wraps a suffix in boxes, so the button isn't a direct child.
    fn find_button(widget: &gtk::Widget) -> Option<gtk::Button> {
        if let Ok(button) = widget.clone().downcast::<gtk::Button>() {
            return Some(button);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            if let Some(button) = find_button(&current) {
                return Some(button);
            }
            child = current.next_sibling();
        }
        None
    }
}
