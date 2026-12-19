//! Send Later in the composer: the arrow beside Send and Send's context menu offer the choices,
//! and a status-bar button lists what the homeserver has scheduled. Encrypted rooms get none.
//! Requests live in `crate::matrix::scheduled`.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatView;
use crate::domain::schedule::{delay, Later};
use crate::matrix::scheduled::{Refusal, Scheduled};
use crate::models::RoomObject;

const SEND_LATER_KEYS: [&str; 2] = ["Menu", "<Shift>F10"];

impl ChatView {
    pub(super) fn setup_send_later(&self) {
        let send = self.imp().send_button.get();
        let keys = gtk::ShortcutController::new();
        for key in SEND_LATER_KEYS {
            keys.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(key),
                Some(gtk::CallbackAction::new(glib::clone!(
                    #[weak(rename_to = view)]
                    self,
                    #[upgrade_or]
                    glib::Propagation::Proceed,
                    move |_, _| {
                        view.show_send_later();
                        glib::Propagation::Stop
                    }
                ))),
            ));
        }
        send.add_controller(keys);
        let click = gtk::GestureClick::builder().button(3).build();
        click.connect_pressed(weak!(self as view, move |_, _, _, _| view.show_send_later()));
        send.add_controller(click);
        let later = self.imp().send_later_button.get();
        later.connect_clicked(weak!(self as view, move |_| view.show_send_later()));
        // A blank message has nothing to schedule.
        send.bind_property("sensitive", &later, "sensitive")
            .sync_create()
            .build();
        // A long press claims its press, so the release sends nothing.
        crate::support::platform::on_long_press(
            &send,
            weak!(self as view, move |_, _| view.show_send_later()),
        );
        let held = gtk::MenuButton::builder()
            .visible(false)
            .valign(gtk::Align::Center)
            .css_classes(["flat", "caption"])
            .build();
        if let Some(status) = self.imp().typing_bar.parent().and_then(|bar| bar.parent()) {
            if let Some(status) = status.downcast_ref::<gtk::Box>() {
                status.append(&held);
            }
        }
        self.imp().composer.scheduled_button.replace(Some(held));
    }

    fn sdk_room(&self) -> Option<matrix_sdk::Room> {
        self.imp().room.borrow().as_ref().and_then(RoomObject::room)
    }

    fn show_send_later(&self) {
        let Some(room) = self.sdk_room() else {
            return;
        };
        let popover = gtk::Popover::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let heading = gtk::Label::builder()
            .label(gettextrs::gettext("Send Later"))
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        column.append(&heading);
        match crate::matrix::scheduled::refusal(&room) {
            Some(refusal) => column.append(
                &gtk::Label::builder()
                    .label(refusal_words(refusal))
                    .wrap(true)
                    .max_width_chars(32)
                    .xalign(0.0)
                    .css_classes(["dimmed"])
                    .build(),
            ),
            None => {
                for choice in Later::ALL {
                    let button = gtk::Button::builder()
                        .label(choice.label())
                        .css_classes(["flat"])
                        .build();
                    button.connect_clicked(glib::clone!(
                        #[weak(rename_to = view)]
                        self,
                        #[weak]
                        popover,
                        move |_| {
                            popover.popdown();
                            view.send_later(choice);
                        }
                    ));
                    column.append(&button);
                }
            }
        }
        popover.set_child(Some(&column));
        popover.set_parent(&self.imp().send_button.get());
        crate::support::widgets::unparent_when_closed(&popover);
        popover.popup();
    }

    fn send_later(&self, choice: Later) {
        let text = self.composer_text();
        if text.trim().is_empty() {
            return;
        }
        if self.imp().composer.in_context() {
            self.toast(&gettextrs::gettext(
                "Send Later works for new messages only. Cancel the reply or the edit first",
            ));
            return;
        }
        if self.imp().thread_root.borrow().is_some() {
            self.toast(&gettextrs::gettext(
                "Scheduled messages can only be sent to the main conversation, not a thread",
            ));
            return;
        }
        let Some(room) = self.sdk_room() else {
            return;
        };
        let now = glib::DateTime::now_local().ok();
        let Some(wait) = now.map(|now| delay(choice, &now)) else {
            return;
        };
        self.set_composer_text("");
        let room_id = room.room_id().to_string();
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let body = text.clone();
            let sent = crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::scheduled::send_later(&room, body, wait).await
            })
            .await
            .map_err(|failure| (failure, text));
            let view = weak.upgrade();
            match (sent, view) {
                (Ok(()), Some(view)) => view.refresh_scheduled(),
                (Ok(()), None) => {}
                // The view closed during the request, so the draft keeps the text.
                (Err((_, text)), None) => keep_unscheduled(&room_id, &text),
                (Err((failure, text)), Some(view)) => {
                    let words = if view.take_back_unscheduled(&room_id, &text) {
                        gettextrs::gettext("Breve couldn't schedule the message")
                    } else {
                        gettextrs::gettext(
                            "Breve couldn't schedule the message. Its text is saved as a draft in the conversation",
                        )
                    };
                    view.toast(&failure.after(&words));
                }
            }
        });
    }

    /// Restores the text of a failed Send Later ahead of anything typed since: in this composer if
    /// it shows the main conversation of `room_id`, else in that room's draft.
    pub(super) fn take_back_unscheduled(&self, room_id: &str, text: &str) -> bool {
        let is_showing_room = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .is_some_and(|room| room.room_id() == room_id);
        if !is_showing_room || self.imp().thread_root.borrow().is_some() {
            keep_unscheduled(room_id, text);
            return false;
        }
        // Ending the edit restores the earlier text, which must contain the words.
        if self.imp().composer.is_editing() {
            keep_unscheduled(room_id, text);
            self.show_saved_draft(&super::drafts::key(room_id, None));
            return false;
        }
        let typed = self.composer_text();
        if typed.is_empty() {
            self.set_composer_text(text);
        } else {
            self.set_composer_text(&format!("{text}\n{typed}"));
        }
        true
    }

    /// The previous room's count hides at once. `open` and `open_thread` hide the arrow.
    pub(super) fn refresh_scheduled(&self) {
        if let Some(button) = self.imp().composer.scheduled_button.borrow().as_ref() {
            button.set_visible(false);
        }
        let Some(room) = self.sdk_room() else {
            return;
        };
        let room_id = room.room_id().to_owned();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::scheduled::list(&room).await },
            move |view, held| {
                let same = view
                    .sdk_room()
                    .is_some_and(|open| open.room_id() == room_id);
                if !same {
                    return;
                }
                // The list notes a homeserver without delayed events, so the arrow waits for it.
                let thread = view.imp().thread_root.borrow().is_some();
                let refusal = view
                    .sdk_room()
                    .as_ref()
                    .and_then(crate::matrix::scheduled::refusal);
                view.imp()
                    .send_later_button
                    .set_visible(offers_later(refusal, thread));
                match held {
                    Ok(held) => view.show_scheduled(held),
                    Err(failure) => tracing::info!(%failure, "failed to read scheduled messages"),
                }
            },
        );
    }

    fn show_scheduled(&self, held: Vec<Scheduled>) {
        let Some(button) = self.imp().composer.scheduled_button.borrow().clone() else {
            return;
        };
        // Send Later sends to the conversation, and a thread shows no count.
        let main = self.imp().thread_root.borrow().is_none();
        button.set_visible(main && !held.is_empty());
        if !button.is_visible() {
            return;
        }
        let count = u32::try_from(held.len()).unwrap_or(u32::MAX);
        button.set_label(
            &gettextrs::ngettext("{n} scheduled", "{n} scheduled", count)
                .replace("{n}", &held.len().to_string()),
        );
        let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        for message in held {
            column.append(&self.scheduled_row(&message));
        }
        let popover = gtk::Popover::builder().child(&column).build();
        button.set_popover(Some(&popover));
    }

    fn scheduled_row(&self, message: &Scheduled) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let when = crate::support::time::format_full(message.due_ms);
        let words = gtk::Label::builder()
            .label(format!("{when} · {}", message.text))
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(36)
            .hexpand(true)
            .xalign(0.0)
            .build();
        row.append(&words);
        for (label, send_now) in [
            (gettextrs::gettext("Send Now"), true),
            (gettextrs::gettext("Cancel"), false),
        ] {
            let button = gtk::Button::builder()
                .label(label)
                .css_classes(["flat"])
                .build();
            let delay_id = message.delay_id.clone();
            button.connect_clicked(weak!(self as view, move |button| view.act_on_scheduled(
                button,
                delay_id.clone(),
                send_now
            )));
            row.append(&button);
        }
        row
    }

    fn act_on_scheduled(&self, button: &gtk::Button, delay_id: String, send_now: bool) {
        let Some(room) = self.sdk_room() else {
            return;
        };
        button.set_sensitive(false);
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::scheduled::act(&room.client(), delay_id, send_now).await },
            |view, done| {
                if let Ok(Err(failure)) = done {
                    view.toast(&failure.after(&gettextrs::gettext(
                        "Breve couldn't change the scheduled message",
                    )));
                }
                view.refresh_scheduled();
            },
        );
    }
}

// The arrow beside Send. Right-click and the Menu key still explain a refusal.
fn offers_later(refusal: Option<Refusal>, thread: bool) -> bool {
    refusal.is_none() && !thread
}

fn keep_unscheduled(room_id: &str, text: &str) {
    let key = super::drafts::key(room_id, None);
    let draft = super::drafts::get(&key);
    if draft.is_empty() {
        super::drafts::set_and_share(&key, text);
    } else {
        super::drafts::set_and_share(&key, &format!("{text}\n{draft}"));
    }
}

fn refusal_words(refusal: Refusal) -> String {
    match refusal {
        Refusal::Encrypted => gettextrs::gettext(
            "Scheduled messages aren't available in encrypted rooms because the homeserver would store them unencrypted",
        ),
        Refusal::NotServed => gettextrs::gettext("Your homeserver can't schedule messages"),
        Refusal::NotKnown => gettextrs::gettext(
            "Still checking whether this room is encrypted. Try again in a moment",
        ),
    }
}

#[cfg(test)]
mod tests {
    use adw::subclass::prelude::*;
    use gtk::prelude::*;

    fn showing(room: &str) -> crate::chat::ChatView {
        let view = crate::chat::ChatView::default();
        view.imp().composer.save_drafts.set(true);
        let shown: crate::models::RoomObject = glib::Object::new();
        shown.set_room_id(room);
        view.imp().room.replace(Some(shown));
        view
    }

    #[test]
    fn later_arrow_only_where_it_works() {
        use super::{offers_later, Refusal};
        assert!(offers_later(None, false));
        assert!(!offers_later(None, true), "a thread");
        for refusal in [Refusal::Encrypted, Refusal::NotKnown, Refusal::NotServed] {
            assert!(!offers_later(Some(refusal), false), "{refusal:?}");
        }
    }

    #[test]
    fn send_button_binds_later_keys() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        let controllers = view.imp().send_button.observe_controllers();
        let mut triggers = Vec::new();
        for at in 0..controllers.n_items() {
            let Some(keys) = controllers
                .item(at)
                .and_downcast::<gtk::ShortcutController>()
            else {
                continue;
            };
            for index in 0..keys.n_items() {
                let shortcut = keys.item(index).and_downcast::<gtk::Shortcut>();
                if let Some(trigger) = shortcut.and_then(|shortcut| shortcut.trigger()) {
                    triggers.push(trigger.to_str().to_string());
                }
            }
        }
        for key in super::SEND_LATER_KEYS {
            let wanted = gtk::ShortcutTrigger::parse_string(key)
                .expect("a key")
                .to_str();
            assert!(triggers.contains(&wanted.to_string()), "{key} is not bound");
        }
    }

    #[test]
    fn thread_shows_no_scheduled_count() {
        skip_without_gtk!();
        let view = showing("!e:example.org");
        view.imp()
            .composer
            .scheduled_button
            .replace(Some(gtk::MenuButton::new()));
        view.imp()
            .thread_root
            .replace(Some("$root:example.org".try_into().unwrap()));
        view.show_scheduled(vec![crate::matrix::scheduled::Scheduled {
            delay_id: "d".to_owned(),
            room_id: "!e:example.org".try_into().unwrap(),
            due_ms: 0,
            text: "t".to_owned(),
        }]);
        let button = view
            .imp()
            .composer
            .scheduled_button
            .borrow()
            .clone()
            .unwrap();
        assert!(!gtk::prelude::WidgetExt::is_visible(&button));
    }

    #[test]
    fn unscheduled_words_return_to_composer() {
        skip_without_gtk!();
        let view = showing("!a:example.org");
        view.set_composer_text("typed since");
        view.take_back_unscheduled("!a:example.org", "later words");
        assert_eq!(view.composer_text(), "later words\ntyped since");
    }

    #[test]
    fn unscheduled_words_wait_for_edit() {
        skip_without_gtk!();
        let view = showing("!f:example.org");
        view.set_composer_text("before");
        view.imp().composer.editing.replace(Some(
            matrix_sdk_ui::timeline::TimelineEventItemId::EventId(
                "$edited:example.org".try_into().unwrap(),
            ),
        ));
        view.imp().composer.pre_edit.replace("before".to_owned());
        view.set_composer_text("the edit");
        view.take_back_unscheduled("!f:example.org", "later words");
        assert_eq!(view.composer_text(), "the edit");
        view.end_edit();
        assert_eq!(view.composer_text(), "later words\nbefore");
    }

    #[test]
    fn unscheduled_words_skip_thread() {
        skip_without_gtk!();
        let view = showing("!b:example.org");
        view.imp()
            .thread_root
            .replace(Some("$root:example.org".try_into().unwrap()));
        view.take_back_unscheduled("!b:example.org", "for the room");
        assert_eq!(view.composer_text(), "");
        assert_eq!(crate::chat::drafts::get("!b:example.org"), "for the room");
    }

    #[test]
    fn unscheduled_words_prepend_to_draft() {
        skip_without_gtk!();
        crate::chat::drafts::set("!c:example.org", "older");
        let view = showing("!other:example.org");
        view.take_back_unscheduled("!c:example.org", "later words");
        assert_eq!(
            crate::chat::drafts::get("!c:example.org"),
            "later words\nolder"
        );
        super::keep_unscheduled("!d:example.org", "no view");
        assert_eq!(crate::chat::drafts::get("!d:example.org"), "no view");
    }

    // Another view of the room mirrors the draft only on `DraftChanged`. Without it, a later key
    // there saves its older text over the unscheduled words.
    #[test]
    fn unscheduled_words_notify_views() {
        skip_without_gtk!();
        let (_app, _owner, heard) = crate::chat::tests::count_draft_changes();
        super::keep_unscheduled("!e:example.org", "kept");
        assert_eq!(heard.get(), 1);
        crate::chat::drafts::set("!e:example.org", "");
    }

    #[test]
    fn each_refusal_has_its_own_words() {
        use crate::matrix::scheduled::Refusal;
        assert_ne!(
            super::refusal_words(Refusal::Encrypted),
            super::refusal_words(Refusal::NotServed)
        );
        assert!(super::refusal_words(Refusal::Encrypted).contains("unencrypted"));
        assert_ne!(
            super::refusal_words(Refusal::NotKnown),
            super::refusal_words(Refusal::Encrypted)
        );
    }
}
