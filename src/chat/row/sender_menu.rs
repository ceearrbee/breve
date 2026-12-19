//! Menu of a sender: a right click, a touch long press or the Menu key on their name or picture.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use matrix_sdk::Room;

use super::actions::power::{moderation_power, Snapshot};
use super::ChatRow;
use crate::domain::profile_header::Membership;
use crate::matrix::power::{Change, UserLevel};
use crate::moderation::{Action, Target};
use crate::support::keys::menu_key_pressed;

const GROUP: &str = "person";

type Run = Box<dyn Fn(&ChatRow, Room, Target)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent items of one menu"
)]
struct Offer {
    mention: bool,
    /// Whether the person is muted. `None` where the user can't change it.
    muted: Option<bool>,
    kick: bool,
    ban: bool,
    redact: bool,
}

impl Offer {
    /// A message from the room before an upgrade gets no moderation, as its powers are another
    /// room's.
    fn of(
        joined: bool,
        earlier: bool,
        power: Option<&Snapshot>,
        sender: &str,
        membership: Option<Membership>,
    ) -> Self {
        let Some(power) = power.filter(|_| joined && !earlier) else {
            return Self {
                mention: joined,
                ..Self::default()
            };
        };
        Self {
            mention: joined,
            muted: power.mute_of(sender),
            // The store can miss a member who never loaded, and the homeserver then decides.
            kick: power.can_kick(sender)
                && !matches!(membership, Some(Membership::Leave | Membership::Ban)),
            ban: power.can_ban_user(sender) && membership != Some(Membership::Ban),
            redact: power.can_redact_others,
        }
    }
}

fn model(offer: Offer) -> gio::Menu {
    let section = |items: &[(bool, String, &str)]| {
        let section = gio::Menu::new();
        for (shown, label, action) in items {
            if *shown {
                section.append(Some(label), Some(&format!("{GROUP}.{action}")));
            }
        }
        section
    };
    let menu = gio::Menu::new();
    menu.append_section(
        None,
        &section(&[
            (true, gettextrs::gettext("View _Profile"), "profile"),
            (offer.mention, gettextrs::gettext("Me_ntion"), "mention"),
        ]),
    );
    let moderate = section(&[
        (
            offer.muted == Some(false),
            gettextrs::gettext("_Mute in Room"),
            "mute",
        ),
        (
            offer.muted == Some(true),
            gettextrs::gettext("_Unmute in Room"),
            "unmute",
        ),
        (offer.kick, gettextrs::gettext("_Remove from Room…"), "kick"),
        (offer.ban, gettextrs::gettext("_Ban…"), "ban"),
    ]);
    if moderate.n_items() > 0 {
        menu.append_section(None, &moderate);
    }
    menu
}

impl ChatRow {
    pub(super) fn setup_sender_menu(&self) {
        let imp = self.imp();
        for widget in [
            imp.sender_label.upcast_ref::<gtk::Widget>(),
            imp.gutter_nick.upcast_ref(),
            imp.avatar.upcast_ref(),
        ] {
            crate::support::platform::on_context_press(
                widget,
                weak!(self as row, move |widget, x, y| row
                    .ask_sender_menu(widget, x, y)),
            );
            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(weak!(
                self as row,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |keys, key, _, state| {
                    let widget = keys.widget();
                    let Some(widget) = widget.filter(|_| menu_key_pressed(key, state)) else {
                        return glib::Propagation::Proceed;
                    };
                    row.ask_sender_menu(&widget, 0.0, f64::from(widget.height()));
                    glib::Propagation::Stop
                }
            ));
            widget.add_controller(keys);
        }
    }

    // Power comes from a shared read, which answers at once for a room on screen.
    fn ask_sender_menu(&self, widget: &gtk::Widget, x: f64, y: f64) {
        let Some((room, target)) = self.sender_target() else {
            return;
        };
        let Some(point) = widget.compute_point(self, &point_at(x, y)) else {
            return;
        };
        let power = moderation_power(&room);
        let (asked, user_id) = (room.clone(), target.user_id.clone());
        let read = async move {
            let member = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::member_profile(&asked, &user_id, false).await
            });
            (power.await, member.await.ok().flatten())
        };
        crate::support::widgets::when_ready(self, read, move |row, (power, member)| {
            let same = row
                .sender_target()
                .is_some_and(|(_, now)| now.user_id == target.user_id);
            if same {
                let offer = Offer::of(
                    room.state() == matrix_sdk::RoomState::Joined,
                    row.is_earlier(),
                    power.as_deref(),
                    target.user_id.as_str(),
                    member.map(|member| member.membership),
                );
                row.sender_menu(&room, &target, offer, point).popup();
            }
        });
    }

    fn sender_menu(
        &self,
        room: &Room,
        target: &Target,
        offer: Offer,
        point: gtk::graphene::Point,
    ) -> gtk::PopoverMenu {
        let menu = gtk::PopoverMenu::from_model(Some(&model(offer)));
        menu.add_css_class(super::name_card::CARD_CLASS);
        menu.insert_action_group(GROUP, Some(&self.sender_actions(room, target, offer)));
        menu.set_parent(self);
        menu.set_has_arrow(false);
        menu.set_halign(gtk::Align::Start);
        #[expect(clippy::cast_possible_truncation)]
        let at = gtk::gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1);
        menu.set_pointing_to(Some(&at));
        crate::support::widgets::unparent_when_closed(&menu);
        menu
    }

    // The row can bind another message while the menu is open, so each action holds its person.
    fn sender_actions(&self, room: &Room, target: &Target, offer: Offer) -> gio::SimpleActionGroup {
        let group = gio::SimpleActionGroup::new();
        let add = |name: &str, run: Run| {
            let action = gio::SimpleAction::new(name, None);
            let (room, target) = (room.clone(), target.clone());
            action.connect_activate(weak!(self as row, move |_, _| {
                run(&row, room.clone(), target.clone());
            }));
            group.add_action(&action);
        };
        add(
            "profile",
            Box::new(|row, room, target| {
                let client = room.client();
                crate::new_conversation::present_profile(
                    row,
                    &client,
                    target.user_id.as_str(),
                    Some(room),
                );
            }),
        );
        add(
            "mention",
            Box::new(|_, room, target| super::name_card::mention(room, target.user_id, None)),
        );
        for (name, to) in [("mute", UserLevel::Mute), ("unmute", UserLevel::Unmute)] {
            add(
                name,
                Box::new(move |row, room, target| set_muted(row, room, &target, to)),
            );
        }
        for (name, action) in [("kick", Action::Kick), ("ban", Action::Ban)] {
            add(
                name,
                Box::new(move |row, room, target| {
                    crate::moderation::moderate(row, room, action, target, "", offer.redact, || {});
                }),
            );
        }
        group
    }
}

#[expect(clippy::cast_possible_truncation)]
fn point_at(x: f64, y: f64) -> gtk::graphene::Point {
    gtk::graphene::Point::new(x as f32, y as f32)
}

pub(super) fn set_muted(row: &ChatRow, room: Room, target: &Target, to: UserLevel) {
    let change = Change::Person {
        user_id: target.user_id.clone(),
        to,
    };
    crate::moderation::change_power(row, room, &target.name, change, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::menu_case::rules;

    const BOB: &str = "@bob:example.org";

    fn labels(offer: Offer) -> Vec<Vec<String>> {
        let menu = rules::sections(&model(offer));
        assert!(
            rules::faults(&menu).is_empty(),
            "{:?}",
            rules::faults(&menu)
        );
        rules::plain_labels(&menu)
    }

    fn power(bob: i64) -> Snapshot {
        Snapshot::with_levels(&[("@me:example.org", 50), (BOB, bob)], "@me:example.org")
    }

    #[test]
    fn member_below_you_gets_moderation() {
        let offer = Offer::of(true, false, Some(&power(0)), BOB, Some(Membership::Join));
        assert_eq!(
            labels(offer),
            [
                vec!["View Profile", "Mention"],
                vec!["Mute in Room", "Remove from Room…", "Ban…"]
            ]
        );
        let offer = Offer::of(true, false, Some(&power(-1)), BOB, Some(Membership::Join));
        assert_eq!(labels(offer)[1][0], "Unmute in Room");
    }

    #[test]
    fn equal_level_gets_no_moderation() {
        for level in [50, 100] {
            let offer = Offer::of(
                true,
                false,
                Some(&power(level)),
                BOB,
                Some(Membership::Join),
            );
            assert_eq!(labels(offer), [vec!["View Profile", "Mention"]], "{level}");
        }
    }

    #[test]
    fn own_name_is_spared() {
        let offer = Offer::of(
            true,
            false,
            Some(&power(0)),
            "@me:example.org",
            Some(Membership::Join),
        );
        assert_eq!(labels(offer), [vec!["View Profile", "Mention"]]);
    }

    #[test]
    fn earlier_room_hides_powers() {
        let offer = Offer::of(true, true, Some(&power(0)), BOB, Some(Membership::Join));
        assert_eq!(labels(offer), [vec!["View Profile", "Mention"]]);
        let offer = Offer::of(false, false, Some(&power(0)), BOB, Some(Membership::Join));
        assert_eq!(labels(offer), [vec!["View Profile"]], "left room");
    }

    #[test]
    fn menu_follows_membership() {
        let offer = |membership| labels(Offer::of(true, false, Some(&power(0)), BOB, membership));
        assert_eq!(offer(Some(Membership::Leave))[1], ["Mute in Room", "Ban…"]);
        assert_eq!(offer(Some(Membership::Ban))[1], ["Mute in Room"]);
        assert_eq!(offer(Some(Membership::Invite))[1].len(), 3);
        assert_eq!(offer(None)[1].len(), 3, "not loaded");
    }

    #[test]
    fn name_and_picture_take_right_click() {
        skip_without_gtk!();
        let row = ChatRow::default();
        let imp = row.imp();
        for widget in [
            imp.sender_label.upcast_ref::<gtk::Widget>(),
            imp.gutter_nick.upcast_ref(),
            imp.avatar.upcast_ref(),
        ] {
            let clicks = widget
                .observe_controllers()
                .iter::<glib::Object>()
                .flatten()
                .filter_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
                .filter(|click| click.button() == gtk::gdk::BUTTON_SECONDARY)
                .count();
            assert_eq!(clicks, 1, "{}", widget.widget_name());
            let presses = widget
                .observe_controllers()
                .iter::<glib::Object>()
                .flatten()
                .filter(glib::Object::is::<gtk::GestureLongPress>)
                .count();
            assert_eq!(presses, 1, "one long press");
        }
    }

    #[test]
    fn menu_key_stops_at_name() {
        use gtk::gdk::{Key, ModifierType};
        use gtk::glib::translate::IntoGlib;
        skip_without_gtk!();
        let row = ChatRow::default();
        let imp = row.imp();
        for widget in [
            imp.sender_label.upcast_ref::<gtk::Widget>(),
            imp.gutter_nick.upcast_ref(),
            imp.avatar.upcast_ref(),
        ] {
            let takes = |key: Key, state: ModifierType| {
                widget
                    .observe_controllers()
                    .iter::<glib::Object>()
                    .flatten()
                    .filter_map(|found| found.downcast::<gtk::EventControllerKey>().ok())
                    .any(|keys| {
                        keys.emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &state])
                    })
            };
            assert!(takes(Key::Menu, ModifierType::empty()));
            assert!(takes(Key::F10, ModifierType::SHIFT_MASK));
            assert!(!takes(Key::F10, ModifierType::empty()));
        }
    }
}
