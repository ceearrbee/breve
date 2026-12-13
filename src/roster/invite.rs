//! The pending-invite row (`InviteRow`) shown in the roster's invites section.

use std::cell::RefCell;

use super::*;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/invite_row.ui")]
    pub struct InviteRow {
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub inviter_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub stranger_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub risk_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub join_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub decline_button: TemplateChild<adw::SplitButton>,
        #[template_child]
        pub block_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub profile_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub knock_mark: TemplateChild<gtk::Label>,
        #[template_child]
        pub words_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub actions_box: TemplateChild<gtk::Box>,
        pub room: RefCell<Option<RoomObject>>,
        pub bindings: glib::BindingGroup,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for InviteRow {
        const NAME: &'static str = "InviteRow";
        type Type = super::InviteRow;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for InviteRow {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.avatar
                .set_size(crate::appearance::metrics().avatar_invite);
            for (property, target, target_property) in [
                (
                    "display-name",
                    self.avatar.upcast_ref::<glib::Object>(),
                    "text",
                ),
                ("display-name", self.name_label.upcast_ref(), "label"),
                ("avatar", self.avatar.upcast_ref(), "custom-image"),
            ] {
                self.bindings
                    .bind(property, target, target_property)
                    .sync_create()
                    .build();
            }
            self.join_button
                .connect_clicked(weak!(obj, move |_| obj.join()));
            self.decline_button
                .connect_clicked(weak!(obj, move |_| obj.confirm_decline(false)));
            self.profile_button
                .connect_clicked(weak!(obj, move |_| obj.view_profile()));
            self.block_button.connect_clicked(weak!(obj, move |button| {
                if let Some(popover) = button
                    .ancestor(gtk::Popover::static_type())
                    .and_downcast::<gtk::Popover>()
                {
                    popover.popdown();
                }
                obj.confirm_decline(true);
            }));
        }
    }
    impl WidgetImpl for InviteRow {}
    impl BinImpl for InviteRow {}
}

glib::wrapper! {
    pub struct InviteRow(ObjectSubclass<imp::InviteRow>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for InviteRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

thread_local! {
    // Invites with a join or decline in flight, so a row rebound to one keeps its buttons off.
    static RESPONDING: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::default();
}

// Marks an invite answered until dropped. The key includes the session. The same invite on the
// next account is not held.
struct Responding(String);

fn responding_key(room_id: &str) -> String {
    format!("{} {room_id}", crate::matrix::current_session_generation())
}

impl Responding {
    fn start(room_id: &str) -> Self {
        RESPONDING.with_borrow_mut(|set| set.insert(responding_key(room_id)));
        Self(responding_key(room_id))
    }
}

impl Drop for Responding {
    fn drop(&mut self) {
        RESPONDING.with_borrow_mut(|set| set.remove(&self.0));
    }
}

fn responding(room_id: &str) -> bool {
    let key = responding_key(room_id);
    RESPONDING.with_borrow(|set| set.contains(&key))
}

impl InviteRow {
    pub(crate) fn bind(&self, room: &RoomObject) {
        let imp = self.imp();
        imp.room.replace(Some(room.clone()));
        let free = !responding(&room.room_id());
        imp.join_button.set_sensitive(free);
        imp.decline_button.set_sensitive(free);
        imp.inviter_label.set_visible(false);
        imp.stranger_label.set_visible(false);
        imp.risk_button.set_visible(false);

        // Show who invited us (resolved on the SDK runtime).
        if let Some(sdk_room) = room.room() {
            let bound = room.room_id();
            crate::support::widgets::on_tokio_ok(
                self,
                async move { crate::matrix::inviter_name(&sdk_room).await },
                move |row, inviter| {
                    // A recycled row may hold another invite by now.
                    if !row.is_bound_to_room(&bound) {
                        return;
                    }
                    if let Some(inviter) = inviter {
                        let label = &row.imp().inviter_label;
                        label.set_label(
                            &gettextrs::gettext("Invited by {user}").replace("{user}", &inviter),
                        );
                        label.set_visible(true);
                    }
                    row.check_stranger();
                },
            );
        }

        imp.bindings.set_source(Some(room));
    }

    fn is_bound_to_room(&self, room_id: &str) -> bool {
        self.imp()
            .room
            .borrow()
            .as_ref()
            .is_some_and(|bound| bound.room_id() == room_id)
    }

    // Shows the stranger line when the inviter shares no room with you, and the warning when a
    // ban or rule about the inviter is known locally. A homeserver that can't say shows nothing.
    fn check_stranger(&self) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let Some(sdk_room) = room.room() else {
            return;
        };
        // Rows rebind on every scroll and sort. One answer serves the rebinds for a while. A wave
        // of invites asks the homeserver once per invite.
        let lookup = crate::models::invite_risk::shared_rooms(&sdk_room);
        let risk =
            crate::models::invite_risk::stored(&sdk_room, crate::shell::invite_risk::list_rooms);
        glib::spawn_future_local(weak!(self as row, async move {
            let shared = lookup.await;
            // The row may hold another invite by now.
            if row.is_bound_to_room(&room.room_id()) {
                row.imp().stranger_label.set_visible(is_stranger(shared));
            }
            let stored = risk.await;
            if let Some(stored) = stored.filter(|_| row.is_bound_to_room(&room.room_id())) {
                crate::shell::invite_risk::show(&row.imp().risk_button, &stored.risk_with(shared));
            }
        }));
    }

    // Acts on the invite that was clicked, even if the row has been recycled to another.
    fn confirm_decline(&self, block: bool) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        if !block {
            if let Some(sdk_room) = room.room() {
                return self.ask_decline(&room, &sdk_room);
            }
        }
        let (heading, body, verb) =
            crate::shell::invite_risk::decline_words(&room.display_name(), block);
        crate::support::widgets::confirm(
            self,
            &heading,
            &body,
            &verb,
            // Strong ref so a confirmed decline runs even if the list dropped the row.
            // The dialog holds the row only while it is open.
            glib::clone!(
                #[strong(rename_to = row)]
                self,
                #[strong]
                room,
                move || {
                    if block {
                        row.decline_and_block(&room);
                    } else {
                        row.respond(&room, false);
                    }
                }
            ),
        );
    }

    // A ban or rule naming the inviter makes the dialog say so and offer Decline and Block first.
    fn ask_decline(&self, room: &RoomObject, sdk_room: &matrix_sdk::Room) {
        // No second dialog, and no join, while this one loads or shows.
        self.set_busy(room, true);
        let words = crate::shell::invite_risk::DeclinePrompt::for_room(&room.display_name());
        crate::shell::invite_risk::decline_dialog(
            self,
            sdk_room,
            words,
            // Strong ref for the reason given at `confirm_decline`.
            glib::clone!(
                #[strong(rename_to = row)]
                self,
                #[strong]
                room,
                move |choice| match choice {
                    Some(true) => row.decline_and_block(&room),
                    Some(false) => row.respond(&room, false),
                    None => row.set_busy(&room, false),
                }
            ),
        );
    }

    // Blocks the inviter, then declines. A failed block still declines and says so.
    // One task runs both requests. Neither depends on this row, which can be recycled.
    fn decline_and_block(&self, invite: &RoomObject) {
        let Some(room) = invite.room() else {
            return;
        };
        self.set_busy(invite, true);
        let bound = invite.room_id();
        // Held by the answer on the GTK thread. A rebound row keeps its buttons off.
        let marked = Responding::start(&bound);
        crate::support::widgets::on_tokio(
            self,
            async move {
                let blocked = match crate::matrix::inviter_id(&room).await {
                    Some(inviter) => {
                        crate::matrix::set_ignored(&room.client(), inviter.as_str(), true).await
                    }
                    None => false,
                };
                (blocked, crate::matrix::leave_room(&room).await)
            },
            move |row, outcome| {
                drop(marked);
                let Ok((blocked, declined)) = outcome else {
                    row.response_failed(&bound, false);
                    return;
                };
                if !blocked {
                    row.toast_message(&gettextrs::gettext(
                        "Breve couldn't block the person who invited you",
                    ));
                }
                match declined {
                    Ok(()) => crate::models::refilter_dropped_invites(),
                    Err(error) => {
                        tracing::warn!(%error, "invitation decline failed");
                        row.response_failed(&bound, false);
                    }
                }
            },
        );
    }

    // Does nothing when the row has been rebound to another invite.
    fn set_busy(&self, invite: &RoomObject, busy: bool) {
        if !self.is_bound_to_room(&invite.room_id()) {
            return;
        }
        self.imp().join_button.set_sensitive(!busy);
        self.imp().decline_button.set_sensitive(!busy);
    }

    // Falls back to the active window when the list dropped the row.
    fn toast_message(&self, message: &str) {
        if self.root().is_some() {
            crate::support::widgets::toast_near(self, message);
        } else {
            crate::support::widgets::toast_in_active_window(message);
        }
    }

    pub(crate) fn unbind(&self) {
        self.imp().room.replace(None);
        self.imp().bindings.set_source(None::<&glib::Object>);
    }

    fn view_profile(&self) {
        let Some(room) = self
            .imp()
            .room
            .borrow()
            .clone()
            .and_then(|room| room.room())
        else {
            return;
        };
        glib::spawn_future_local(weak!(self as row, async move {
            let sdk = room.clone();
            let inviter = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::inviter_id(&sdk).await
            })
            .await
            .unwrap_or_default();
            if let Some(inviter) = inviter {
                crate::new_conversation::present_profile(
                    &row,
                    &room.client(),
                    inviter.as_str(),
                    Some(room),
                );
            }
        }));
    }

    // Sync then moves the room out of this section, and the join opens it.
    fn join(&self) {
        let room = self.imp().room.borrow().clone();
        let Some(room) = room else {
            return;
        };
        let Some(sdk_room) = room.room() else {
            return;
        };
        // Every join path shows this sheet first, and the buttons wait for it.
        self.set_busy(&room, true);
        let went = std::rc::Rc::new(std::cell::Cell::new(false));
        let marked = went.clone();
        let sheet = crate::dialogs::join_sheet::present_for_invite(
            self,
            &sdk_room,
            glib::clone!(
                #[weak(rename_to = row)]
                self,
                #[weak]
                room,
                move |choices| {
                    marked.set(true);
                    row.respond_with_choices(&room, true, Some(choices));
                }
            ),
        );
        let Some(sheet) = sheet else {
            self.set_busy(&room, false);
            return;
        };
        sheet.connect_closed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            #[weak]
            room,
            move |_| {
                if !went.get() {
                    row.set_busy(&room, false);
                }
            }
        ));
    }

    fn respond(&self, invite: &RoomObject, accept: bool) {
        self.respond_with_choices(invite, accept, None);
    }

    fn respond_with_choices(
        &self,
        invite: &RoomObject,
        accept: bool,
        choices: Option<crate::dialogs::join_sheet::Choices>,
    ) {
        let Some(room) = invite.room() else {
            return;
        };
        self.set_busy(invite, true);
        let reply = crate::shell::invite::Reply::of_click(accept);
        let bound = invite.room_id();
        let row = self.downgrade();
        let marked = Responding::start(&bound);
        let session = crate::matrix::current_session_generation();
        glib::spawn_future_local(async move {
            let result = crate::shell::invite::respond(room.clone(), reply).await;
            drop(marked);
            // The next account's list knows nothing of this answer.
            if !crate::matrix::session_is(session) {
                return;
            }
            if result.is_err() {
                match row.upgrade() {
                    Some(row) => row.response_failed(&bound, accept),
                    None => crate::support::widgets::toast_in_active_window(
                        &crate::shell::invite::failure(accept),
                    ),
                }
                return;
            }
            if let Some(choices) = choices {
                crate::dialogs::join_sheet::apply_after_join(room, &choices);
            }
        });
    }

    // Re-enables the buttons after a refused join or decline, and toasts so the failure doesn't
    // look like a lost click.
    fn response_failed(&self, room_id: &str, accept: bool) {
        if self.is_bound_to_room(room_id) {
            self.imp().join_button.set_sensitive(true);
            self.imp().decline_button.set_sensitive(true);
        }
        self.toast_message(&crate::shell::invite::failure(accept));
    }

    /// Hides all but the avatar, and the name becomes a tooltip.
    pub(crate) fn collapse_to_avatar(&self, avatars: bool) {
        let imp = self.imp();
        for part in [
            imp.knock_mark.upcast_ref::<gtk::Widget>(),
            imp.words_box.upcast_ref(),
            imp.actions_box.upcast_ref(),
        ] {
            part.set_visible(!avatars);
        }
        let name = imp.name_label.label();
        imp.avatar
            .set_tooltip_text(avatars.then_some(name.as_str()));
    }
}

const NAME_CHARS: usize = 128;

/// Text of the invite's list item, which takes focus. The homeserver supplies the room
/// name. It is capped at `NAME_CHARS`.
pub(crate) fn invite_words(room: &str) -> String {
    gettextrs::gettext("Invite to {room}")
        .replace("{room}", crate::support::chars::prefix(room, NAME_CHARS))
}

// `None` (a homeserver that can't say) is not a stranger.
fn is_stranger(shared: Option<usize>) -> bool {
    shared == Some(0)
}

#[cfg(test)]
mod tests {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[test]
    fn invite_names_room_within_bound() {
        assert_eq!(super::invite_words("Book club"), "Invite to Book club");
        let long = "x".repeat(10_000);
        assert!(super::invite_words(&long).chars().count() < 200);
    }

    #[test]
    fn invite_collapses_to_its_avatar() {
        skip_without_gtk!();
        let row = super::InviteRow::default();
        row.imp().name_label.set_label("Book club");
        row.collapse_to_avatar(true);
        assert!(!row.imp().actions_box.get_visible());
        assert!(!row.imp().words_box.get_visible());
        assert_eq!(
            row.imp().avatar.tooltip_text().as_deref(),
            Some("Book club")
        );
        row.collapse_to_avatar(false);
        assert!(row.imp().actions_box.get_visible());
        assert_eq!(row.imp().avatar.tooltip_text(), None);
    }

    #[test]
    fn no_shared_room_marks_stranger() {
        assert!(super::is_stranger(Some(0)));
        assert!(!super::is_stranger(Some(2)));
        assert!(!super::is_stranger(None));
    }

    #[test]
    fn recycled_row_binds_new_invite() {
        skip_without_gtk!();
        let room = |id: &str| {
            glib::Object::builder::<crate::models::RoomObject>()
                .property("room-id", id)
                .build()
        };
        let row = super::InviteRow::default();
        row.bind(&room("!first:example.org"));
        assert!(row.is_bound_to_room("!first:example.org"));
        row.bind(&room("!second:example.org"));
        assert!(!row.is_bound_to_room("!first:example.org"));
        assert!(row.is_bound_to_room("!second:example.org"));
    }

    #[test]
    fn rebind_disables_buttons_while_responding() {
        skip_without_gtk!();
        let room = glib::Object::builder::<crate::models::RoomObject>()
            .property("room-id", "!busy:example.org")
            .build();
        let row = super::InviteRow::default();
        let marked = super::Responding::start("!busy:example.org");
        row.bind(&room);
        assert!(!row.imp().join_button.is_sensitive());
        assert!(!row.imp().decline_button.is_sensitive());
        drop(marked);
        row.bind(&room);
        assert!(row.imp().join_button.is_sensitive());
    }

    #[test]
    fn decline_and_block_holds_invite() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let invite = crate::models::RoomObject::new(&room);
        let row = super::InviteRow::default();
        row.bind(&invite);
        row.decline_and_block(&invite);
        assert!(super::responding(room.room_id().as_str()));
        row.bind(&invite);
        assert!(!row.imp().join_button.is_sensitive());
        assert!(!row.imp().decline_button.is_sensitive());
    }

    #[test]
    fn old_session_reply_ignored() {
        let marked = super::Responding::start("!both:example.org");
        assert!(super::responding("!both:example.org"));
        crate::matrix::retire_session_generation();
        assert!(!super::responding("!both:example.org"));
        drop(marked);
    }
}
