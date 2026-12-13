//! Context menu of a space tile on the icon strip, a `gio::Menu` in a `gtk::PopoverMenu` with its
//! own `space.*` action group. A move that can't happen is a disabled action.

use gtk::gio;

use super::bulk_read::mark_space_read;
use super::*;

type SpaceAction = Box<dyn Fn(&RosterView, &RoomObject)>;

const GROUP: &str = "space";
const HEADING_ID: &str = "heading";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one tile, read together"
)]
struct SpaceMenuFacts {
    muted: bool,
    pinned: bool,
    /// The user turned on arranging the icon strip.
    arrange: bool,
    /// True for a root tile. A sub-space always travels with its parent.
    root: bool,
}

fn item(label: &str, action: &str) -> gio::MenuItem {
    gio::MenuItem::new(Some(label), Some(&format!("{GROUP}.{action}")))
}

fn item_with_key(label: &str, action: &str, accel: &str) -> gio::MenuItem {
    let item = item(label, action);
    item.set_attribute_value("accel", Some(&accel.to_variant()));
    item
}

fn notifications() -> gio::Menu {
    use crate::matrix::NotifMode;
    let menu = gio::Menu::new();
    for (label, mode) in [
        (gettextrs::gettext("_Account Default"), NotifMode::Default),
        (gettextrs::gettext("A_ll Messages"), NotifMode::All),
        (
            gettextrs::gettext("Mentions and _Keywords"),
            NotifMode::Mentions,
        ),
        (gettextrs::gettext("_Mute"), NotifMode::Mute),
    ] {
        let choice = gio::MenuItem::new(Some(&label), None);
        choice.set_action_and_target_value(
            Some(&format!("{GROUP}.notify")),
            Some(&mode.index().to_variant()),
        );
        menu.append_item(&choice);
    }
    menu
}

fn space_menu(facts: SpaceMenuFacts) -> gio::Menu {
    let menu = gio::Menu::new();
    // A touch never sees the tooltip. The menu names its space.
    let head = gio::Menu::new();
    let heading = gio::MenuItem::new(None, None);
    heading.set_attribute_value("custom", Some(&HEADING_ID.to_variant()));
    head.append_item(&heading);
    menu.append_section(None, &head);

    let first = gio::Menu::new();
    first.append_item(&item_with_key(
        &gettextrs::gettext("_Space Settings"),
        "settings",
        "<Alt>Return",
    ));
    first.append_item(&item(&gettextrs::gettext("_Mark All as Read"), "mark-read"));
    menu.append_section(None, &first);

    // Pin and the moves reorder tiles without dragging. Selecting one turns the rail
    // arrangement on, which dragging also uses.
    let arrange = gio::Menu::new();
    arrange.append_item(&item(&gettextrs::gettext("_Pin to Top"), "pin"));
    arrange.append_submenu(
        Some(&gettextrs::gettext("_Room Notifications")),
        &notifications(),
    );
    if facts.root {
        arrange.append_item(&item_with_key(
            &gettextrs::gettext("Move _Up"),
            "move-up",
            "<Alt>Up",
        ));
        arrange.append_item(&item_with_key(
            &gettextrs::gettext("Move _Down"),
            "move-down",
            "<Alt>Down",
        ));
    }
    menu.append_section(None, &arrange);

    let end = gio::Menu::new();
    end.append_item(&item(
        &crate::shell::leave::LeaveKind::Space.mnemonic_label(),
        "leave",
    ));
    menu.append_section(None, &end);
    menu
}

fn arrange_on() {
    if !crate::settings::layout_toggles().spaces_reorder {
        crate::settings::SPACES_REORDER.set(true);
    }
}

fn menu_heading(name: &str) -> gtk::Label {
    let heading = gtk::Label::builder()
        .label(name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(24)
        .margin_start(6)
        .margin_end(6)
        .margin_top(3)
        .margin_bottom(3)
        .build();
    heading.add_css_class("heading");
    heading
}

impl RosterView {
    fn space_actions(&self, space: &RoomObject, facts: SpaceMenuFacts) -> gio::SimpleActionGroup {
        let group = gio::SimpleActionGroup::new();
        let space_id = space.room_id();
        let add = |name: &str, enabled: bool, run: SpaceAction| {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(enabled);
            let (view, space) = (self.downgrade(), space.downgrade());
            action.connect_activate(move |_, _| {
                if let (Some(view), Some(space)) = (view.upgrade(), space.upgrade()) {
                    run(&view, &space);
                }
            });
            group.add_action(&action);
        };
        add(
            "mark-read",
            true,
            Box::new(|_, space| mark_space_read(space)),
        );
        // A mode sets the push rules of each room in the space. Mute also moves the tile to
        // the end. The rooms can have different modes. The menu marks none.
        let notify = gio::SimpleAction::new("notify", Some(glib::VariantTy::UINT32));
        let (view, held) = (self.downgrade(), space.downgrade());
        notify.connect_activate(move |_, target| {
            let mode = target
                .and_then(glib::Variant::get::<u32>)
                .map(crate::matrix::NotifMode::from_index);
            if let (Some(view), Some(space), Some(mode)) = (view.upgrade(), held.upgrade(), mode) {
                view.set_space_mode(&space, mode);
            }
        });
        group.add_action(&notify);
        let pin = gio::SimpleAction::new_stateful("pin", None, &facts.pinned.to_variant());
        let held = space.downgrade();
        let view = self.downgrade();
        pin.connect_activate(move |_, _| {
            if let (Some(view), Some(space)) = (view.upgrade(), held.upgrade()) {
                arrange_on();
                view.arranged(crate::domain::spaces_store::set_pinned(
                    &space.room_id(),
                    !facts.pinned,
                ));
            }
        });
        group.add_action(&pin);
        let roots = self.displayed_roots();
        let (pinned_set, muted_set) = (
            crate::domain::spaces_store::pinned(),
            crate::domain::spaces_store::muted(),
        );
        for (name, direction) in [
            ("move-up", crate::domain::spaces_store::Nudge::Front),
            ("move-down", crate::domain::spaces_store::Nudge::Back),
        ] {
            // Disabled at the edge of its bucket.
            let can = crate::domain::spaces_store::can_nudge_space(
                &roots,
                &space_id,
                direction,
                &pinned_set,
                &muted_set,
            );
            add(
                name,
                can,
                Box::new(move |view, space| {
                    arrange_on();
                    view.nudge_space(&space.room_id(), direction);
                }),
            );
        }
        add(
            "settings",
            true,
            Box::new(|view, space| RoomSettingsWindow::default().present(view, space)),
        );
        add(
            "leave",
            true,
            Box::new(|view: &RosterView, space: &RoomObject| {
                crate::shell::leave::confirm(view, space);
            }),
        );
        group
    }

    fn space_facts(&self, space: &RoomObject) -> SpaceMenuFacts {
        let space_id = space.room_id();
        SpaceMenuFacts {
            muted: crate::domain::spaces_store::is_muted(&space_id),
            pinned: crate::domain::spaces_store::is_pinned(&space_id),
            arrange: crate::settings::layout_toggles().spaces_reorder,
            root: self.is_root_space(&space_id),
        }
    }

    /// Popover with its actions installed, for the menu button of the space's page.
    pub(crate) fn space_menu_popover(&self, space: &RoomObject) -> gtk::PopoverMenu {
        let facts = self.space_facts(space);
        let popover = gtk::PopoverMenu::from_model(Some(&space_menu(facts)));
        popover.add_child(&menu_heading(&space.display_name()), HEADING_ID);
        popover.insert_action_group(GROUP, Some(&self.space_actions(space, facts)));
        popover
    }

    pub(super) fn show_space_menu(&self, space: &RoomObject, anchor: &gtk::ToggleButton) {
        if anchor.root().is_none() {
            return;
        }
        let popover = self.space_menu_popover(space);
        popover.set_parent(anchor);
        popover.set_position(gtk::PositionType::Right);
        crate::support::widgets::unparent_when_closed(&popover);
        popover.popup();
    }
}

impl RosterView {
    fn focused_space_id(&self) -> Option<String> {
        let focus = self.root()?.focus()?;
        let tile = if focus.is::<gtk::ToggleButton>() {
            focus
        } else {
            focus.ancestor(gtk::ToggleButton::static_type())?
        };
        self.imp()
            .space
            .badges
            .borrow()
            .iter()
            .find(|(_, badge)| {
                badge.ancestor(gtk::ToggleButton::static_type()).as_ref() == Some(&tile)
            })
            .map(|(id, _)| id.clone())
    }

    /// Returns false if no tile has focus, in which case Alt+Up steps the list.
    pub(crate) fn nudge_focused_space(&self, forward: bool) -> bool {
        use crate::domain::spaces_store::{can_nudge_space, muted, pinned, Nudge};
        let Some(id) = self.focused_space_id() else {
            return false;
        };
        if !self.is_root_space(&id) {
            return false;
        }
        let direction = if forward { Nudge::Back } else { Nudge::Front };
        if can_nudge_space(&self.displayed_roots(), &id, direction, &pinned(), &muted()) {
            arrange_on();
            self.nudge_space(&id, direction);
            // The icon strip rebuilds its tiles. Focus moves to the new one.
            let badge = self.imp().space.badges.borrow().get(&id).cloned();
            if let Some(tile) = badge.and_then(|b| b.ancestor(gtk::ToggleButton::static_type())) {
                tile.grab_focus();
            }
        }
        true
    }

    pub(super) fn attach_space_keys(&self, tile: &gtk::ToggleButton, space: &RoomObject) {
        let (view, space) = (self.downgrade(), space.downgrade());
        crate::support::keys::on_settings_key(tile, move |_| {
            if let (Some(view), Some(space)) = (view.upgrade(), space.upgrade()) {
                RoomSettingsWindow::default().present(&view, &space);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{menu_heading, space_menu, SpaceMenuFacts};
    use gtk::gio;
    use gtk::prelude::*;

    const FACTS: SpaceMenuFacts = SpaceMenuFacts {
        muted: false,
        pinned: false,
        arrange: true,
        root: true,
    };

    #[test]
    fn space_menu_uses_header_capitalization() {
        for facts in [
            FACTS,
            SpaceMenuFacts {
                muted: true,
                pinned: true,
                ..FACTS
            },
        ] {
            let menu = space_menu(facts);
            assert!(crate::support::menu_case::broken(&menu).is_empty());
        }
    }

    fn actions(menu: &gio::Menu) -> Vec<String> {
        let mut names = Vec::new();
        for section in 0..menu.n_items() {
            let Some(inner) = menu.item_link(section, gio::MENU_LINK_SECTION) else {
                continue;
            };
            for index in 0..inner.n_items() {
                if let Some(name) = inner
                    .item_attribute_value(index, gio::MENU_ATTRIBUTE_ACTION, None)
                    .and_then(|value| value.get::<String>())
                {
                    names.push(name);
                }
            }
        }
        names
    }

    #[test]
    fn space_menu_names_its_space() {
        skip_without_gtk!();
        let heading = menu_heading("Rust and GNOME");
        assert_eq!(heading.text(), "Rust and GNOME");
        assert!(heading.has_css_class("heading"));
        assert_eq!(heading.ellipsize(), gtk::pango::EllipsizeMode::End);
    }

    #[test]
    fn heading_has_slot_in_menu() {
        skip_without_gtk!();
        let popover = gtk::PopoverMenu::from_model(Some(&space_menu(FACTS)));
        assert!(popover.add_child(&menu_heading("Space"), super::HEADING_ID));
    }

    #[test]
    fn arrange_items_follow_tile() {
        let all = actions(&space_menu(FACTS));
        assert!(all.iter().any(|name| name == "space.move-up"));

        let off = actions(&space_menu(SpaceMenuFacts {
            arrange: false,
            ..FACTS
        }));
        assert!(off.iter().any(|name| name == "space.pin"));
        assert!(
            off.iter().any(|name| name == "space.move-down"),
            "move turns arrangement on"
        );

        let sub = actions(&space_menu(SpaceMenuFacts {
            root: false,
            ..FACTS
        }));
        assert!(sub.iter().any(|name| name == "space.pin"));
        assert!(!sub.iter().any(|name| name == "space.move-down"));
    }

    #[test]
    fn space_menu_follows_menu_rules() {
        use crate::support::menu_case::rules;
        let menu = rules::sections(&space_menu(FACTS));
        assert!(
            rules::faults(&menu).is_empty(),
            "{:?}",
            rules::faults(&menu)
        );
        assert_eq!(
            rules::plain_labels(&menu)[1..],
            [
                vec!["Space Settings", "Mark All as Read"],
                vec!["Pin to Top", "Room Notifications", "Move Up", "Move Down"],
                vec!["Leave Space…"],
            ]
        );
        let keys: Vec<Option<&str>> = menu[1..]
            .iter()
            .flatten()
            .map(|item| item.accel.as_deref())
            .collect();
        assert_eq!(keys[0], Some("<Alt>Return"));
        assert_eq!(keys[4], Some("<Alt>Up"));
        assert_eq!(keys[5], Some("<Alt>Down"));
        let choices = menu[2][1].submenu.as_ref().expect("a submenu");
        assert_eq!(
            rules::plain_labels(choices),
            [vec![
                "Account Default",
                "All Messages",
                "Mentions and Keywords",
                "Mute"
            ]]
        );
    }

    #[test]
    fn notifications_stay_without_arrangement() {
        use crate::support::menu_case::rules;
        let menu = rules::sections(&space_menu(SpaceMenuFacts {
            arrange: false,
            ..FACTS
        }));
        assert_eq!(
            rules::plain_labels(&menu)[2],
            ["Pin to Top", "Room Notifications", "Move Up", "Move Down"]
        );
    }

    #[test]
    fn notifications_offer_four_modes() {
        use crate::matrix::NotifMode;
        let menu = super::notifications();
        let modes: Vec<Option<u32>> = (0..menu.n_items())
            .map(|at| {
                menu.item_attribute_value(at, gio::MENU_ATTRIBUTE_TARGET, None)
                    .and_then(|value| value.get::<u32>())
            })
            .collect();
        let want: Vec<Option<u32>> = [
            NotifMode::Default,
            NotifMode::All,
            NotifMode::Mentions,
            NotifMode::Mute,
        ]
        .iter()
        .map(|mode| Some(mode.index()))
        .collect();
        assert_eq!(modes, want);
        let action = menu
            .item_attribute_value(0, gio::MENU_ATTRIBUTE_ACTION, None)
            .and_then(|value| value.get::<String>());
        assert_eq!(action.as_deref(), Some("space.notify"));
    }

    #[test]
    fn every_item_names_space_action() {
        let names = actions(&space_menu(FACTS));
        assert!(names.iter().all(|name| name.starts_with("space.")));
        assert!(names.iter().any(|name| name == "space.leave"));
    }
}
