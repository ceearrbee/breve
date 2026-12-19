//! Call mark in the room header ("In a call · 3"). Its popover lists the users in the call with
//! avatars, and Open Call where the room has a call widget. Breve never places or joins calls.

use super::*;
use crate::domain::call_notice::{mark_description, mark_label};

const MAX_SHOWN: usize = 12;

const READ_EXPIRES: std::time::Duration = std::time::Duration::from_secs(120);

fn read_runs(started: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    started.is_some_and(|at| now.saturating_duration_since(at) < READ_EXPIRES)
}

struct CallParticipant {
    user_id: String,
    name: String,
    avatar: Option<Vec<u8>>,
}

struct CallUsers {
    shown_users: Vec<CallParticipant>,
    others: usize,
}

struct CallWidgets {
    room_id: String,
    widgets: Vec<crate::matrix::RoomWidget>,
    // Encrypted or maybe encrypted, for the consent text, and `None` without a call widget.
    encrypted: Option<bool>,
}

impl RoomTab {
    pub(super) fn setup_call_mark(&self, room: &RoomObject) {
        self.refresh_call_mark(room);
        let tab = self.downgrade();
        self.hold_badge_handler(room.connect_call_count_notify(move |room| {
            if let Some(tab) = tab.upgrade() {
                tab.refresh_call_mark(room);
            }
        }));
        self.imp()
            .call_popover
            .connect_show(weak!(self as tab, move |_| {
                tab.load_call_users();
                tab.load_call_widgets();
            }));
    }

    fn refresh_call_mark(&self, room: &RoomObject) {
        let imp = self.imp();
        let shown_users = room.call_count();
        imp.call_pill.set_visible(shown_users > 0);
        if shown_users == 0 {
            imp.call_popover.popdown();
            return;
        }
        let description = mark_description(shown_users);
        imp.call_pill_label.set_label(&mark_label(shown_users));
        imp.call_pill.set_tooltip_text(Some(&description));
        imp.call_pill
            .update_property(&[gtk::accessible::Property::Label(&description)]);
    }

    // Names are local and avatars are thumbnails, so the widget read doesn't wait on them.
    fn load_call_users(&self) {
        let Some(sdk_room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                let users = crate::matrix::call_participants(&sdk_room);
                let others = users.len().saturating_sub(MAX_SHOWN);
                let mut shown_users = Vec::new();
                for user in users.into_iter().take(MAX_SHOWN) {
                    let member = sdk_room.get_member_no_sync(&user).await.ok().flatten();
                    let name = member
                        .as_ref()
                        .and_then(|member| crate::matrix::shown_name(member.display_name()))
                        .unwrap_or_else(|| user.localpart().to_owned());
                    let avatar = crate::models::member_avatar(&sdk_room, &user).await;
                    shown_users.push(CallParticipant {
                        user_id: user.to_string(),
                        name,
                        avatar,
                    });
                }
                CallUsers {
                    shown_users,
                    others,
                }
            },
            super::RoomTab::show_call_users,
        );
    }

    // Reads the widgets when the popover opens, as sliding sync doesn't provide them. The old
    // button goes at once, as its URL and settings can be stale. Only one read runs at a time.
    fn load_call_widgets(&self) {
        let imp = self.imp();
        clear(&self.call_section());
        if read_runs(imp.call_widgets_loading.get(), std::time::Instant::now()) {
            return;
        }
        let Some(sdk_room) = imp.room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        imp.call_widgets_loading
            .set(Some(std::time::Instant::now()));
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                let widgets = crate::matrix::load_room_widgets(&sdk_room)
                    .await
                    .unwrap_or_else(|error| {
                        tracing::debug!(%error, "no widgets for call mark");
                        Vec::new()
                    });
                // Only a call widget needs the encryption state, for the consent text.
                let has_call = widgets.iter().any(crate::matrix::RoomWidget::is_call);
                let encrypted = if has_call {
                    Some(crate::matrix::encryption_of(&sdk_room).await != Some(false))
                } else {
                    None
                };
                CallWidgets {
                    room_id: sdk_room.room_id().to_string(),
                    widgets,
                    encrypted,
                }
            },
            super::RoomTab::show_call_widgets,
        );
    }

    // Stays the last child while the user list changes.
    fn call_section(&self) -> gtk::Box {
        self.imp()
            .call_section
            .get_or_init(|| gtk::Box::new(gtk::Orientation::Vertical, 6))
            .clone()
    }

    fn show_call_users(&self, view: CallUsers) {
        let CallUsers {
            shown_users,
            others,
        } = view;
        let list = &*self.imp().call_users;
        clear(list);
        let size = crate::appearance::metrics().avatar_member;
        for participant in shown_users {
            let name = crate::contacts::display_name(&participant.user_id, &participant.name);
            let avatar = adw::Avatar::new(size, Some(&name), true);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&avatar);
            line.append(
                &gtk::Label::builder()
                    .label(&name)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .max_width_chars(28)
                    .build(),
            );
            list.append(&line);
            if let Some(bytes) = participant.avatar {
                glib::spawn_future_local(async move {
                    if let Some(image) = crate::models::decode_avatar(bytes).await {
                        avatar.set_custom_image(Some(&image));
                    }
                });
            }
        }
        if others > 0 {
            list.append(&caption(&crate::support::i18n::ngettext(
                "And {n} other person",
                "And {n} other people",
                others,
            )));
        }
        list.append(&self.call_section());
    }

    fn show_call_widgets(&self, view: CallWidgets) {
        self.imp().call_widgets_loading.set(None);
        let CallWidgets {
            room_id,
            widgets,
            encrypted,
        } = view;
        let section = self.call_section();
        clear(&section);
        let button = encrypted.and_then(|encrypted| {
            crate::room_widgets::open_call_button(&widgets, &room_id, encrypted)
        });
        section.append(&caption(&call_caption(
            button.as_ref().map(gtk::Button::is_sensitive),
        )));
        if let Some(button) = button {
            section.append(&button);
        }
    }
}

// Text above Open Call. `open_call` is the button's sensitivity, or `None` without a call widget.
fn call_caption(open_call: Option<bool>) -> String {
    if open_call == Some(true) {
        gettextrs::gettext(
            "Calls aren't built in yet. Open Call launches this room's call in your browser.",
        )
    } else {
        gettextrs::gettext("Calls aren't built in yet.")
    }
}

fn clear(list: &gtk::Box) {
    crate::support::widgets::empty_box(list);
}

fn caption(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(30)
        .css_classes(["dimmed", "caption"])
        .build()
}

#[cfg(test)]
mod tests {
    use super::{call_caption, read_runs, READ_EXPIRES};
    use std::time::{Duration, Instant};

    #[test]
    fn silent_widget_read_expires() {
        let now = Instant::now();
        assert!(!read_runs(None, now));
        assert!(read_runs(Some(now), now + Duration::from_secs(5)));
        assert!(!read_runs(Some(now), now + READ_EXPIRES));
    }

    #[test]
    fn open_call_caption_when_possible() {
        assert!(call_caption(Some(true)).contains("Open Call"));
        assert!(!call_caption(Some(false)).contains("Open Call"));
        assert!(!call_caption(None).contains("Open Call"));
    }
}
