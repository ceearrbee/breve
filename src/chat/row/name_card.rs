//! Card opened by clicking a sender name or avatar (Enter or Space when focused).
//! Shift+click inserts a mention instead.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use super::actions::power::{moderation_power, Power};
use super::sender_menu::set_muted;
use super::ChatRow;
use crate::domain::name_card::{buttons, card_lines, Lines};
use crate::domain::profile_header::pill_name;
use crate::matrix::power::UserLevel;
use crate::moderation::Target;

pub(super) const CARD_CLASS: &str = "name-card";

impl ChatRow {
    /// A rebind shows another event, so a card of the old sender must close.
    pub(super) fn close_name_card(&self) {
        let mut child = self.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if widget.has_css_class(CARD_CLASS) {
                if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
                    popover.popdown();
                }
            }
        }
    }

    /// Names take focus and open the card on Enter or Space.
    pub(super) fn setup_name_click(&self) {
        let imp = self.imp();
        // IRC style hides the name label and shows the nick in the gutter.
        for label in [&*imp.sender_label, &*imp.gutter_nick] {
            self.setup_name_label(label);
        }
    }

    fn setup_name_label(&self, label: &gtk::Label) {
        label.set_focusable(true);
        label.set_cursor_from_name(Some("pointer"));
        label.set_accessible_role(gtk::AccessibleRole::Button);
        label.update_property(
            &[gtk::accessible::Property::Description(&gettextrs::gettext(
                "Show name card",
            ))],
        );
        let click = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_PRIMARY)
            .build();
        click.connect_released(glib::clone!(
            #[weak(rename_to = row)]
            self,
            #[weak]
            label,
            move |gesture, presses, _, _| {
                if presses != 1 {
                    return;
                }
                let shift = gesture
                    .current_event_state()
                    .contains(gtk::gdk::ModifierType::SHIFT_MASK);
                gesture.set_state(gtk::EventSequenceState::Claimed);
                row.name_clicked(shift, label.upcast_ref());
            }
        ));
        label.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            #[weak]
            label,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, keyval, _, state| {
                if !crate::support::widgets::activates_the_control(keyval) {
                    return glib::Propagation::Proceed;
                }
                let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
                row.name_clicked(shift, label.upcast_ref());
                glib::Propagation::Stop
            }
        ));
        label.add_controller(keys);
    }

    fn sender(&self) -> Option<(Room, OwnedUserId)> {
        let imp = self.imp();
        let room = imp.room.borrow().clone()?;
        let item = imp.bound_item.borrow().clone()?;
        let user_id = OwnedUserId::try_from(item.sender_id().as_str()).ok()?;
        Some((room, user_id))
    }

    pub(super) fn open_name_card(&self, anchor: &gtk::Widget) {
        self.name_clicked(false, anchor);
    }

    fn name_clicked(&self, shift: bool, anchor: &gtk::Widget) {
        let Some((room, user_id)) = self.sender() else {
            return;
        };
        if shift {
            mention(room, user_id, None);
        } else {
            self.show_card(room, user_id, anchor);
        }
    }

    fn show_card(&self, room: Room, user_id: OwnedUserId, anchor: &gtk::Widget) {
        let card = Card::new(self.imp().avatar.custom_image().as_ref());
        let popover = gtk::Popover::builder()
            .child(&card.root)
            .css_classes([CARD_CLASS])
            .build();
        popover.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Name card",
        ))]);
        popover.set_parent(self);
        if let Some(bounds) = anchor.compute_bounds(self) {
            #[expect(clippy::cast_possible_truncation)]
            let rect = gtk::gdk::Rectangle::new(
                bounds.x() as i32,
                bounds.y() as i32,
                bounds.width() as i32,
                bounds.height() as i32,
            );
            popover.set_pointing_to(Some(&rect));
        }
        crate::support::widgets::unparent_when_closed(&popover);
        card.setup_buttons(&popover, &room, &user_id);
        if !self.is_earlier() {
            self.offer_mute(&card, &popover, &room, &user_id);
        }
        card.load(room, user_id);
        popover.popup();
    }
}

impl ChatRow {
    // The button shows once the power read says the user can change this person's level.
    fn offer_mute(&self, card: &Card, popover: &gtk::Popover, room: &Room, user_id: &OwnedUserId) {
        let (room, user_id) = (room.clone(), user_id.clone());
        let known = card.public_name.clone();
        let popover = popover.downgrade();
        crate::support::widgets::when_ready(
            &card.mute,
            moderation_power(&room),
            weak!(self as row, move |button: &gtk::Button, power: Power| {
                let muted = power.and_then(|power| power.mute_of(user_id.as_str()));
                let Some(muted) = muted.filter(|_| room.state() == matrix_sdk::RoomState::Joined)
                else {
                    return;
                };
                let (label, to) = mute_choice(muted);
                button.set_label(&label);
                button.set_visible(true);
                button.connect_clicked(weak!(row, move |_| {
                    if let Some(popover) = popover.upgrade() {
                        popover.popdown();
                    }
                    let target = Target {
                        user_id: user_id.clone(),
                        name: known
                            .borrow()
                            .clone()
                            .unwrap_or_else(|| user_id.to_string()),
                    };
                    set_muted(&row, room.clone(), &target, to);
                }));
            }),
        );
    }
}

fn mute_choice(muted: bool) -> (String, UserLevel) {
    if muted {
        (gettextrs::gettext("_Unmute in Room"), UserLevel::Unmute)
    } else {
        (gettextrs::gettext("M_ute in Room"), UserLevel::Mute)
    }
}

// Reads the room profile from the store with no request, and lazy loading can leave the member out.
// `known` is the name the card showed, which may be the account name if the room has no member
// event.
pub(super) fn mention(room: Room, user_id: OwnedUserId, known: Option<String>) {
    glib::spawn_future_local(async move {
        if let Some(name) = known {
            if let Some(app) = crate::application::instance() {
                app.mention_in_room(&room, &name, user_id.as_str());
            }
            return;
        }
        let member = {
            let (room, user_id) = (room.clone(), user_id.clone());
            crate::support::runtime::spawn_tokio(async move {
                crate::matrix::member_profile(&room, &user_id, false).await
            })
            .await
            .unwrap_or_default()
        };
        let name = pill_name(
            member
                .as_ref()
                .map(|member| (member.membership, &member.profile)),
            user_id.as_str(),
        );
        if let Some(app) = crate::application::instance() {
            app.mention_in_room(&room, &name, user_id.as_str());
        }
    });
}

struct Card {
    root: gtk::Box,
    avatar: adw::Avatar,
    name: gtk::Label,
    id: gtk::Label,
    copy: gtk::Button,
    role: gtk::Label,
    status: gtk::Label,
    time: gtk::Label,
    message: gtk::Button,
    mention: gtk::Button,
    profile: gtk::Button,
    mute: gtk::Button,
    // Public name, set once the reads end. It is never a nickname.
    public_name: std::rc::Rc<std::cell::RefCell<Option<String>>>,
}

fn detail_label() -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .visible(false)
        .wrap(true)
        .lines(2)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(28)
        .css_classes(["caption", "dimmed"])
        .build()
}

impl Card {
    fn new(picture: Option<&gtk::gdk::Paintable>) -> Self {
        let avatar = adw::Avatar::new(48, None, true);
        avatar.set_custom_image(picture);
        let name = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(28)
            .css_classes(["heading"])
            .build();
        let id = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .max_width_chars(24)
            .selectable(true)
            .css_classes(["caption", "dimmed"])
            .build();
        let copy_label = gettextrs::gettext("Copy User ID");
        let copy = gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .tooltip_text(&copy_label)
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        copy.update_property(&[gtk::accessible::Property::Label(&copy_label)]);
        let id_row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        id_row.append(&id);
        id_row.append(&copy);
        let (role, status, time) = (detail_label(), detail_label(), detail_label());
        let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
        words.set_valign(gtk::Align::Center);
        for line in [
            name.upcast_ref::<gtk::Widget>(),
            id_row.upcast_ref(),
            role.upcast_ref(),
            status.upcast_ref(),
            time.upcast_ref(),
        ] {
            words.append(line);
        }
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        top.append(&avatar);
        top.append(&words);
        let message = gtk::Button::with_mnemonic(&gettextrs::gettext("_Message"));
        let mention = gtk::Button::with_mnemonic(&gettextrs::gettext("M_ention"));
        let profile = gtk::Button::with_mnemonic(&gettextrs::gettext("View _Profile"));
        let mute = gtk::Button::builder()
            .use_underline(true)
            .visible(false)
            .build();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.set_homogeneous(true);
        row.append(&message);
        row.append(&mention);
        row.append(&profile);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.set_margin_top(6);
        root.set_margin_bottom(6);
        root.set_margin_start(6);
        root.set_margin_end(6);
        root.append(&top);
        root.append(&row);
        root.append(&mute);
        Self {
            root,
            avatar,
            name,
            id,
            copy,
            role,
            status,
            time,
            message,
            mention,
            profile,
            mute,
            public_name: std::rc::Rc::default(),
        }
    }

    fn setup_buttons(&self, popover: &gtk::Popover, room: &Room, user_id: &OwnedUserId) {
        let shown = buttons(
            room.own_user_id() == user_id,
            room.state() == matrix_sdk::RoomState::Joined,
        );
        self.message.set_visible(shown.message);
        self.mention.set_visible(shown.mention);
        self.profile.set_visible(shown.profile);
        self.id.set_label(user_id.as_str());
        let id = user_id.to_string();
        self.copy.connect_clicked(weak!(popover, move |button| {
            button.clipboard().set_text(&id);
            let anchor = popover.parent();
            popover.popdown();
            if let Some(anchor) = anchor {
                crate::support::widgets::toast_near(
                    &anchor,
                    &gettextrs::gettext("User ID copied to the clipboard"),
                );
            }
        }));
        let (room_, user, known) = (room.clone(), user_id.clone(), self.public_name.clone());
        self.mention.connect_clicked(weak!(popover, move |_| {
            popover.popdown();
            mention(room_.clone(), user.clone(), known.borrow().clone());
        }));
        let (client, user) = (room.client(), user_id.to_string());
        self.message.connect_clicked(weak!(popover, move |_| {
            let anchor = popover.parent();
            popover.popdown();
            let stamp = crate::support::generation::start_open();
            let (client, user) = (client.clone(), user.clone());
            glib::spawn_future_local(async move {
                let opened = crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::open_or_create_dm(&client, &user)
                        .await
                        .map(|room| room.room_id().to_string())
                })
                .await;
                match opened {
                    Ok(room_id) => crate::application::open_room_when_done(&room_id, stamp),
                    Err(error) => {
                        tracing::warn!(%error, "failed to open DM from name card");
                        if let Some(anchor) = anchor {
                            crate::support::widgets::toast_near(
                                &anchor,
                                &gettextrs::gettext("The direct message couldn't be opened"),
                            );
                        }
                    }
                }
            });
        }));
        let (room_, user) = (room.clone(), user_id.to_string());
        self.profile.connect_clicked(weak!(popover, move |_| {
            let parent = popover.parent();
            popover.popdown();
            if let Some(parent) = parent {
                crate::new_conversation::present_profile(
                    &parent,
                    &room_.client(),
                    &user,
                    Some(room_.clone()),
                );
            }
        }));
    }

    // Room profile and role show at once, and account name, status and time zone follow the read.
    fn load(&self, room: Room, user_id: OwnedUserId) {
        self.name.set_label(user_id.as_str());
        let (avatar, name) = (self.avatar.downgrade(), self.name.downgrade());
        let details = [
            self.role.downgrade(),
            self.status.downgrade(),
            self.time.downgrade(),
        ];
        let public_name = self.public_name.clone();
        glib::spawn_future_local(async move {
            let show = |lines: &Lines| {
                let (Some(name), Some(avatar)) = (name.upgrade(), avatar.upgrade()) else {
                    return false;
                };
                name.set_label(&lines.name);
                avatar.set_text(Some(&lines.name));
                let texts = [&lines.role, &lines.status, &lines.time];
                for (label, text) in details.iter().zip(texts) {
                    if let (Some(label), Some(text)) = (label.upgrade(), text) {
                        label.set_label(text);
                        label.set_visible(true);
                    }
                }
                public_name.replace(Some(lines.name.clone()));
                true
            };
            let (store_room, store_user) = (room.clone(), user_id.clone());
            let member = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::member_profile(&store_room, &store_user, false).await
            })
            .await
            .unwrap_or_default();
            let none = crate::domain::profile_header::Profile::default();
            if !show(&card_lines(member.as_ref(), &none, &[], user_id.as_str())) {
                return;
            }
            let id = user_id.to_string();
            let profile = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::user_profile(&room.client(), &id).await
            })
            .await;
            let Ok(profile) = profile else {
                return;
            };
            show(&card_lines(
                member.as_ref(),
                &profile.profile,
                &profile.fields,
                user_id.as_str(),
            ));
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rebind_closes_open_card() {
        use gtk::prelude::*;
        skip_without_gtk!();
        let window = gtk::Window::new();
        let row = super::ChatRow::default();
        window.set_child(Some(&row));
        window.present();
        let card = gtk::Popover::builder()
            .css_classes([super::CARD_CLASS])
            .child(&gtk::Label::new(Some("card")))
            .build();
        card.set_parent(&row);
        card.popup();
        crate::test_support::pump();
        row.close_name_card();
        crate::test_support::pump();
        assert!(!card.is_visible(), "old card closed");
        card.unparent();
        window.destroy();
    }

    #[test]
    fn card_mute_follows_state() {
        use crate::matrix::power::UserLevel;
        assert_eq!(super::mute_choice(false).1, UserLevel::Mute);
        assert_eq!(super::mute_choice(true).1, UserLevel::Unmute);
    }

    #[test]
    fn names_and_avatar_take_focus() {
        use adw::subclass::prelude::*;
        use gtk::prelude::*;
        skip_without_gtk!();
        let row = super::ChatRow::default();
        let imp = row.imp();
        assert!(imp.sender_label.is_focusable());
        assert!(imp.gutter_nick.is_focusable());
        assert!(imp.avatar.is_focusable());
    }
}
