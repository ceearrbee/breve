//! Selection in the member list: several people for one kick, ban or mute.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk::ModifierType;
use matrix_sdk::ruma::OwnedUserId;

use super::row::MemberRow;
use super::MembersView;
use crate::models::{IdentityObject, MemberObject};
use crate::moderation::{Action, Target};

#[derive(Debug, Default)]
pub(crate) struct Selection {
    on: Cell<bool>,
    // User IDs, which survive a reload.
    picked: RefCell<BTreeSet<String>>,
    // Where a Shift range starts: the last person picked or dropped.
    anchor: RefCell<Option<String>>,
    // The newest load has someone the user can remove, ban or mute.
    offered: Cell<bool>,
    // Kicks or bans are on their way, so the action buttons wait. The flag stops the rest.
    running: RefCell<Option<Arc<AtomicBool>>>,
}

/// A grouped person has no single account, and the user ID under a name is what a ban acts on.
pub(super) fn account_of(item: &glib::Object) -> Option<MemberObject> {
    if let Some(person) = item.downcast_ref::<IdentityObject>() {
        return (!person.has_multiple_accounts())
            .then(|| person.primary())
            .flatten();
    }
    item.downcast_ref::<MemberObject>().cloned()
}

/// False for the user's own account, over which they have none of these powers, and for a banned
/// person, whom no button takes.
pub(super) fn selectable(member: &MemberObject) -> bool {
    member.can_kick() || member.can_ban() || can_mute(member) || can_unmute(member)
}

fn can_mute(member: &MemberObject) -> bool {
    member.can_change_power() && !member.can_unban() && !member.muted()
}

fn can_unmute(member: &MemberObject) -> bool {
    member.can_change_power() && !member.can_unban() && member.muted()
}

fn targets(people: &[MemberObject], takes: impl Fn(&MemberObject) -> bool) -> Vec<Target> {
    people
        .iter()
        .filter(|member| takes(member))
        .filter_map(|member| {
            Some(Target {
                user_id: OwnedUserId::try_from(member.user_id()).ok()?,
                name: member.display_name(),
            })
        })
        .collect()
}

impl MembersView {
    pub(super) fn setup_selection(&self) {
        let imp = self.imp();
        imp.select_button
            .connect_clicked(weak!(self as view, move |_| {
                view.start_selection(None);
                // The button hides with the keyboard focus on it.
                view.imp().members_list.grab_focus();
            }));
        imp.select_cancel
            .connect_clicked(weak!(self as view, move |_| view.cancel()));
        imp.select_remove
            .connect_clicked(weak!(self as view, move |_| {
                view.moderate_selected(Action::Kick);
            }));
        imp.select_ban
            .connect_clicked(weak!(self as view, move |_| {
                view.moderate_selected(Action::Ban);
            }));
        imp.select_mute
            .connect_clicked(weak!(self as view, move |_| view.mute_selected()));
        imp.select_unmute
            .connect_clicked(weak!(self as view, move |_| view.unmute_selected()));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(weak!(
            self as view,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key != gtk::gdk::Key::Escape || !view.is_selecting() {
                    return glib::Propagation::Proceed;
                }
                view.cancel();
                glib::Propagation::Stop
            }
        ));
        self.add_controller(keys);
        self.show_selection();
    }

    pub(super) fn is_selecting(&self) -> bool {
        self.imp().selection.on.get()
    }

    pub(super) fn start_selection(&self, first: Option<&MemberObject>) {
        self.imp().selection.on.set(true);
        if let Some(user_id) = first.map(MemberObject::user_id) {
            let selection = &self.imp().selection;
            selection.picked.borrow_mut().insert(user_id.clone());
            selection.anchor.replace(Some(user_id));
        }
        self.show_selection();
    }

    // Ends the selection, or a running kick or ban after the current person.
    fn cancel(&self) {
        let running = &self.imp().selection.running;
        if let Some(stop) = &*running.borrow() {
            stop.store(true, Ordering::Relaxed);
        }
        if running.borrow().is_some() {
            self.show_selection();
        } else {
            self.end_selection();
        }
    }

    // Does nothing while a kick or ban runs, so Stop stays in reach.
    pub(super) fn end_selection(&self) {
        let imp = self.imp();
        if imp.selection.running.borrow().is_some() {
            return;
        }
        let focus = self.root().and_then(|root| root.focus());
        // Nothing has the focus after the focused button turns insensitive.
        let in_bar =
            self.is_selecting() && focus.is_none_or(|widget| widget.is_ancestor(&*imp.select_bar));
        imp.selection.on.set(false);
        imp.selection.picked.take();
        imp.selection.anchor.take();
        self.show_selection();
        if in_bar && !imp.select_button.grab_focus() {
            imp.members_list.grab_focus();
        }
    }

    /// A press on the row of `member`. Returns false where it opens the profile, as without a
    /// selection. `None` is a grouped person.
    pub(super) fn row_pressed(&self, member: Option<&MemberObject>, state: ModifierType) -> bool {
        let extend = state.contains(ModifierType::SHIFT_MASK);
        let add = state.contains(ModifierType::CONTROL_MASK);
        let member = member.filter(|member| selectable(member));
        if !self.is_selecting() && (member.is_none() || !(extend || add)) {
            return false;
        }
        let Some(member) = member else {
            return true;
        };
        self.imp().selection.on.set(true);
        if !(extend && self.pick_range(member)) {
            self.toggle(member);
        }
        self.show_selection();
        true
    }

    fn toggle(&self, member: &MemberObject) {
        let selection = &self.imp().selection;
        let user_id = member.user_id();
        let mut picked = selection.picked.borrow_mut();
        if !picked.remove(&user_id) {
            picked.insert(user_id.clone());
        }
        selection.anchor.replace(Some(user_id));
    }

    // Picks every account from the anchor to `member`, in the order on screen. Returns false where
    // the anchor isn't on screen.
    fn pick_range(&self, member: &MemberObject) -> bool {
        let selection = &self.imp().selection;
        let Some(anchor) = selection.anchor.borrow().clone() else {
            return false;
        };
        let Some(model) = self.imp().members_list.model() else {
            return false;
        };
        let shown: Vec<Option<MemberObject>> = model
            .iter::<glib::Object>()
            .flatten()
            .map(|row| {
                let item = row.downcast_ref::<gtk::TreeListRow>()?.item()?;
                account_of(&item)
            })
            .collect();
        let at = |user_id: &str| {
            shown.iter().position(|member| {
                member
                    .as_ref()
                    .is_some_and(|member| member.user_id() == user_id)
            })
        };
        let (Some(from), Some(to)) = (at(&anchor), at(&member.user_id())) else {
            return false;
        };
        let range = from.min(to)..=from.max(to);
        selection.picked.borrow_mut().extend(
            shown[range]
                .iter()
                .flatten()
                .filter(|member| selectable(member))
                .map(MemberObject::user_id),
        );
        true
    }

    // Reads the store, so a person that the search hides stays in the count and in the action.
    fn accounts(&self) -> Vec<MemberObject> {
        self.imp()
            .store
            .get()
            .into_iter()
            .flat_map(|store| store.iter::<IdentityObject>().flatten())
            .flat_map(|person| person.accounts())
            .collect()
    }

    fn selected(&self) -> Vec<MemberObject> {
        let picked = self.imp().selection.picked.borrow();
        self.accounts()
            .into_iter()
            .filter(|member| picked.contains(&member.user_id()))
            .collect()
    }

    /// After a load: drops the people who left or whom the user has no power over now.
    pub(super) fn refresh_selection(&self) {
        let accounts = self.accounts();
        let here: BTreeSet<String> = accounts
            .iter()
            .filter(|member| selectable(member))
            .map(MemberObject::user_id)
            .collect();
        let selection = &self.imp().selection;
        selection
            .picked
            .borrow_mut()
            .retain(|user_id| here.contains(user_id));
        selection.offered.set(!here.is_empty());
        if here.is_empty() && self.is_selecting() {
            self.end_selection();
        } else {
            self.show_selection();
        }
    }

    fn show_selection(&self) {
        let imp = self.imp();
        let on = self.is_selecting();
        let people = self.selected();
        imp.select_button
            .set_visible(!on && imp.selection.offered.get());
        imp.select_bar.set_visible(on);
        let idle = imp.selection.running.borrow().is_none();
        let stopping = imp
            .selection
            .running
            .borrow()
            .as_ref()
            .is_some_and(|stop| stop.load(Ordering::Relaxed));
        imp.select_count.set_label(&if idle {
            gettextrs::gettext("{count} selected").replace("{count}", &people.len().to_string())
        } else if stopping {
            gettextrs::gettext("Stopping…")
        } else {
            gettextrs::gettext("Working…")
        });
        imp.select_cancel.set_label(&if idle {
            gettextrs::gettext("Cancel")
        } else {
            gettextrs::gettext("Stop")
        });
        for (button, label, takes) in [
            (
                &imp.select_remove,
                gettextrs::gettext("Remove ({count})…"),
                MemberObject::can_kick as fn(&MemberObject) -> bool,
            ),
            (
                &imp.select_ban,
                gettextrs::gettext("Ban ({count})…"),
                MemberObject::can_ban,
            ),
            (
                &imp.select_mute,
                gettextrs::gettext("Mute in Room ({count})…"),
                can_mute,
            ),
            (
                &imp.select_unmute,
                gettextrs::gettext("Unmute in Room ({count})"),
                can_unmute,
            ),
        ] {
            let count = people.iter().filter(|member| takes(member)).count();
            button.set_label(&label.replace("{count}", &count.to_string()));
            let usable = idle && count > 0;
            // An insensitive button drops the focus, and Esc needs it in this view.
            if !usable && button.is_focus() {
                imp.select_cancel.grab_focus();
            }
            button.set_sensitive(usable);
        }
        let mut child = imp.members_list.first_child();
        while let Some(widget) = child {
            if let Some(row) = crate::support::widgets::descendant::<MemberRow>(&widget) {
                self.mark_row(&row);
            }
            child = widget.next_sibling();
        }
    }

    /// Sets the check mark of `row`, also after a recycled row binds another person.
    pub(super) fn mark_row(&self, row: &MemberRow) {
        let account = row.account().filter(selectable);
        let picked = account.as_ref().is_some_and(|member| {
            self.imp()
                .selection
                .picked
                .borrow()
                .contains(&member.user_id())
        });
        row.show_check(self.is_selecting() && account.is_some(), picked);
    }

    // The room and the powers at the press. Another room can open while the request runs.
    fn moderate_selected(&self, action: Action) {
        let people = self.selected();
        let can_redact = people.iter().any(MemberObject::can_redact_others);
        let targets = targets(&people, |member| match action {
            Action::Ban => member.can_ban(),
            _ => member.can_kick(),
        });
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let room_id = room.room_id().to_owned();
        crate::moderation::moderate_group(
            self,
            room,
            action,
            targets,
            can_redact,
            weak!(
                self as view,
                #[upgrade_or]
                None,
                move || view.begin()
            ),
            weak!(self as view, move |done: &[OwnedUserId]| {
                view.finish(&room_id, done);
            }),
        );
    }

    fn mute_selected(&self) {
        let people = self.selected();
        let muted = targets(&people, can_mute);
        let demoted: Vec<String> = people
            .iter()
            .filter(|member| can_mute(member) && member.power_level() > member.default_level())
            .map(MemberObject::display_name)
            .collect();
        if let Some(room) = self.imp().room.borrow().clone() {
            let after = self.after_mute(&room, &muted);
            crate::moderation::mute_group(self, room, &muted, &demoted, after);
        }
    }

    fn unmute_selected(&self) {
        let people = targets(&self.selected(), can_unmute);
        if let Some(room) = self.imp().room.borrow().clone() {
            let after = self.after_mute(&room, &people);
            crate::moderation::unmute_group(self, room, &people, after);
        }
    }

    fn after_mute(&self, room: &matrix_sdk::Room, people: &[Target]) -> impl Fn(bool) + 'static {
        let room_id = room.room_id().to_owned();
        let ids: Vec<OwnedUserId> = people.iter().map(|person| person.user_id.clone()).collect();
        weak!(self as view, move |done: bool| {
            if done {
                view.drop_done(&room_id, &ids);
            }
        })
    }

    // `None` while another kick or ban runs.
    fn begin(&self) -> Option<Arc<AtomicBool>> {
        if self.imp().selection.running.borrow().is_some() {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        // A reload behind the dialog can end the selection, or make the pressed button insensitive
        // so that the dialog can't give it the focus back.
        self.imp().selection.on.set(true);
        self.set_running(Some(stop.clone()));
        self.imp().select_cancel.grab_focus();
        Some(stop)
    }

    fn finish(&self, room_id: &matrix_sdk::ruma::RoomId, done: &[OwnedUserId]) {
        self.set_running(None);
        self.drop_done(room_id, done);
        // The list can have nobody left to pick from since the run began.
        if !self.imp().selection.offered.get() {
            self.end_selection();
        }
    }

    fn set_running(&self, running: Option<Arc<AtomicBool>>) {
        self.imp().selection.running.replace(running);
        self.show_selection();
    }

    // The people it failed for stay selected.
    fn drop_done(&self, room_id: &matrix_sdk::ruma::RoomId, done: &[OwnedUserId]) {
        if done.is_empty() || !self.is_showing_room(room_id) {
            return;
        }
        let left = {
            let mut picked = self.imp().selection.picked.borrow_mut();
            for user_id in done {
                picked.remove(user_id.as_str());
            }
            picked.len()
        };
        if left == 0 {
            self.end_selection();
        } else {
            self.show_selection();
        }
        self.reload();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::pump;

    const NONE: ModifierType = ModifierType::empty();

    fn info(user_id: &str, power: i64) -> crate::matrix::MemberInfo {
        let below = power < 100;
        crate::matrix::MemberInfo {
            user_id: OwnedUserId::try_from(user_id).expect("a user id"),
            display_name: Some(user_id[1..2].to_owned()),
            name_ambiguous: false,
            avatar_url: None,
            power_level: power,
            muted: power < 0,
            default_level: 0,
            own_level: 100,
            can_kick: below,
            can_ban: below,
            can_unban: false,
            can_change_power: below,
            can_redact_others: true,
            is_service: false,
            in_a_call: false,
            in_room_call: false,
            status: String::new(),
            since_ms: None,
        }
    }

    fn person(accounts: &[(&str, i64)]) -> IdentityObject {
        let infos: Vec<_> = accounts
            .iter()
            .map(|(user_id, power)| info(user_id, *power))
            .collect();
        let same: Vec<_> = infos
            .iter()
            .map(|info| crate::identity::Account {
                user_id: info.user_id.to_string(),
                display_name: Some("Same".to_owned()),
                power_level: info.power_level,
            })
            .collect();
        let identity = crate::identity::group_accounts(&same, &[], &[], true).remove(0);
        let by_id = infos
            .into_iter()
            .map(|info| (info.user_id.to_string(), info))
            .collect();
        IdentityObject::from_identity(&identity, &by_id)
    }

    // The user's own account `@me`, Alice, a person with two accounts, and Carol, who is muted.
    fn view() -> MembersView {
        let view = MembersView::default();
        for accounts in [
            &[("@me:example.org", 100)][..],
            &[("@alice:example.org", 50)],
            &[("@bob:example.org", 0), ("@other:example.org", 0)],
            &[("@carol:example.org", -1)],
        ] {
            view.imp()
                .store
                .get()
                .expect("a store")
                .append(&person(accounts));
        }
        view.refresh_selection();
        view
    }

    fn member(view: &MembersView, user_id: &str) -> MemberObject {
        view.accounts()
            .into_iter()
            .find(|member| member.user_id() == user_id)
            .expect("a member")
    }

    fn press(view: &MembersView, user_id: &str, state: ModifierType) -> bool {
        view.row_pressed(Some(&member(view, user_id)), state)
    }

    fn picked(view: &MembersView) -> Vec<String> {
        view.imp()
            .selection
            .picked
            .borrow()
            .iter()
            .cloned()
            .collect()
    }

    fn label(button: &gtk::Button) -> (String, bool) {
        (
            button.label().unwrap_or_default().into(),
            button.is_sensitive(),
        )
    }

    #[test]
    fn plain_press_opens_profile() {
        skip_without_gtk!();
        let view = view();
        assert!(!press(&view, "@alice:example.org", NONE));
        assert!(!view.is_selecting());
    }

    #[test]
    fn ctrl_press_turns_selection_on() {
        skip_without_gtk!();
        let view = view();
        assert!(press(
            &view,
            "@alice:example.org",
            ModifierType::CONTROL_MASK
        ));
        assert!(view.is_selecting() && view.imp().select_bar.is_visible());
        assert!(press(&view, "@carol:example.org", NONE));
        assert_eq!(picked(&view), ["@alice:example.org", "@carol:example.org"]);
        assert!(press(&view, "@carol:example.org", NONE));
        assert_eq!(picked(&view), ["@alice:example.org"], "second press drops");
    }

    #[test]
    fn own_account_and_group_stay_unpicked() {
        skip_without_gtk!();
        let view = view();
        assert!(!press(&view, "@me:example.org", ModifierType::CONTROL_MASK));
        view.start_selection(None);
        assert!(press(&view, "@me:example.org", NONE), "opens no profile");
        assert!(view.row_pressed(None, NONE));
        assert!(picked(&view).is_empty());
    }

    #[test]
    fn shift_range_skips_group_row() {
        skip_without_gtk!();
        let view = view();
        let model = view.imp().members_list.model().expect("a model");
        press(&view, "@alice:example.org", ModifierType::CONTROL_MASK);
        press(&view, "@carol:example.org", ModifierType::SHIFT_MASK);
        assert_eq!(
            picked(&view),
            ["@alice:example.org", "@carol:example.org"],
            "closed group stays out"
        );
        view.end_selection();
        let group = model
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|row| row.downcast::<gtk::TreeListRow>().ok())
            .find(gtk::TreeListRow::is_expandable)
            .expect("a group");
        group.set_expanded(true);
        press(&view, "@carol:example.org", ModifierType::CONTROL_MASK);
        press(&view, "@alice:example.org", ModifierType::SHIFT_MASK);
        assert_eq!(picked(&view).len(), 4, "{:?}", picked(&view));
    }

    #[test]
    fn buttons_count_people_they_take() {
        skip_without_gtk!();
        let view = view();
        view.start_selection(None);
        let imp = view.imp();
        assert_eq!(label(&imp.select_ban), ("Ban (0)…".to_owned(), false));
        press(&view, "@alice:example.org", NONE);
        press(&view, "@carol:example.org", NONE);
        assert_eq!(imp.select_count.label(), "2 selected");
        assert_eq!(label(&imp.select_remove), ("Remove (2)…".to_owned(), true));
        assert_eq!(
            label(&imp.select_mute),
            ("Mute in Room (1)…".to_owned(), true)
        );
        assert_eq!(
            label(&imp.select_unmute),
            ("Unmute in Room (1)".to_owned(), true)
        );
    }

    #[test]
    fn search_keeps_hidden_pick() {
        skip_without_gtk!();
        let view = view();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        view.imp().search_entry.set_text("carol");
        crate::test_support::pump_for(std::time::Duration::from_millis(300));
        press(&view, "@carol:example.org", NONE);
        assert_eq!(view.imp().select_count.label(), "2 selected");
        assert_eq!(view.selected().len(), 2);
    }

    #[test]
    fn reload_keeps_who_is_left() {
        skip_without_gtk!();
        let view = view();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        press(&view, "@carol:example.org", NONE);
        let store = view.imp().store.get().expect("a store").clone();
        store.remove_all();
        store.append(&person(&[("@alice:example.org", 100)]));
        store.append(&person(&[("@carol:example.org", 0)]));
        view.refresh_selection();
        assert_eq!(
            picked(&view),
            ["@carol:example.org"],
            "Alice is an admin now, with no button that takes them"
        );
    }

    #[test]
    fn finished_mute_leaves_running_ban() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let view = view();
        assert!(view.begin().is_some());
        assert!(view.begin().is_none(), "already running");
        view.after_mute(&room, &[])(true);
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        assert!(!view.imp().select_ban.is_sensitive());
        assert_eq!(view.imp().select_count.label(), "Working…");
        view.set_running(None);
        assert_eq!(view.imp().select_count.label(), "1 selected");
    }

    #[test]
    fn stop_keeps_selection_of_rest() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let view = view();
        let room_id = room.room_id().to_owned();
        view.imp().room.replace(Some(room));
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        press(&view, "@carol:example.org", NONE);
        let cancel = view.imp().select_cancel.get();
        assert_eq!(label(&cancel), ("Cancel".to_owned(), true));
        let stop = view.begin().expect("nothing runs");
        assert_eq!(label(&cancel), ("Stop".to_owned(), true));
        cancel.emit_clicked();
        assert!(stop.load(Ordering::Relaxed));
        assert!(view.is_selecting());
        assert_eq!(view.imp().select_count.label(), "Stopping…");

        view.set_running(None);
        let done = OwnedUserId::try_from("@alice:example.org").expect("a user id");
        view.drop_done(&room_id, &[done]);
        assert_eq!(picked(&view), ["@carol:example.org"]);
        assert_eq!(label(&cancel), ("Cancel".to_owned(), true));
        cancel.emit_clicked();
        assert!(!view.is_selecting());
    }

    #[test]
    fn refused_person_stays_selected() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let view = view();
        view.imp().room.replace(Some(room.clone()));
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        press(&view, "@carol:example.org", NONE);
        let done = OwnedUserId::try_from("@alice:example.org").expect("a user id");
        view.drop_done(room.room_id(), &[done]);
        assert_eq!(picked(&view), ["@carol:example.org"]);
        assert!(view.is_selecting());
    }

    #[test]
    fn banned_people_stay_unselectable() {
        skip_without_gtk!();
        let banned = member(&view(), "@alice:example.org");
        banned.set_can_kick(false);
        banned.set_can_ban(false);
        assert!(selectable(&banned), "can still be muted");
        banned.set_can_unban(true);
        assert!(!selectable(&banned));
    }

    #[test]
    fn select_needs_someone_to_moderate() {
        skip_without_gtk!();
        let view = view();
        assert!(view.imp().select_button.is_visible());
        let store = view.imp().store.get().expect("a store").clone();
        store.remove_all();
        store.append(&person(&[("@me:example.org", 100)]));
        view.refresh_selection();
        assert!(!view.imp().select_button.is_visible());
    }

    fn shown_rows(view: &MembersView) -> Vec<MemberRow> {
        fn walk(widget: &gtk::Widget, out: &mut Vec<MemberRow>) {
            if let Some(row) = widget.downcast_ref::<MemberRow>() {
                out.push(row.clone());
                return;
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                walk(&current, out);
                child = current.next_sibling();
            }
        }
        let mut rows = Vec::new();
        walk(view.imp().members_list.upcast_ref(), &mut rows);
        rows.retain(|row| row.is_mapped() && row.account().is_some());
        rows
    }

    #[test]
    fn hidden_bar_hands_focus_on() {
        skip_without_gtk!();
        let view = view();
        view.set_phase(crate::support::list_state::Phase::Loaded);
        let window = gtk::Window::builder().child(&view).build();
        window.present();
        pump();
        let imp = view.imp();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        assert!(imp.select_ban.grab_focus());
        view.end_selection();
        assert!(imp.select_button.is_focus(), "from the bar");

        view.start_selection(None);
        gtk::prelude::GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
        view.end_selection();
        assert!(imp.select_button.is_focus(), "from nowhere");

        view.start_selection(None);
        assert!(imp.members_list.grab_focus());
        view.end_selection();
        assert!(!imp.select_button.is_focus(), "from the list");
    }

    // Esc reaches the view only from a focused widget inside it.
    #[test]
    fn running_ban_keeps_focus_on_stop() {
        skip_without_gtk!();
        let view = view();
        view.set_phase(crate::support::list_state::Phase::Loaded);
        let window = gtk::Window::builder().child(&view).build();
        window.present();
        pump();
        let imp = view.imp();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        assert!(imp.select_ban.grab_focus());
        view.begin().expect("nothing runs");
        assert!(imp.select_cancel.is_focus(), "while it runs");
        view.cancel();
        assert!(imp.select_cancel.is_focus(), "after Stop");
    }

    #[test]
    fn closing_dialog_keeps_focus_on_stop() {
        skip_without_gtk!();
        let view = view();
        view.set_phase(crate::support::list_state::Phase::Loaded);
        let window = adw::Window::builder().content(&view).build();
        window.present();
        pump();
        let imp = view.imp();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        assert!(imp.select_ban.grab_focus());
        let confirm = crate::moderation::dialog::confirm_group(
            &view,
            Action::Ban,
            &targets(&view.selected(), MemberObject::can_ban),
            crate::moderation::Rejoin::Open,
            false,
            weak!(view, move |_| assert!(view.begin().is_some())),
        );
        let action = &confirm.form.action;
        assert!(crate::test_support::pump_until(|| action.grab_focus()));
        action.emit_clicked();
        crate::test_support::pump_for(std::time::Duration::from_millis(800));
        assert!(!confirm.form.dialog.is_mapped(), "dialog gone");
        assert!(imp.select_cancel.is_focus(), "while it runs");
        window.destroy();
    }

    #[test]
    fn spent_button_hands_focus_on() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let view = view();
        view.set_phase(crate::support::list_state::Phase::Loaded);
        let window = gtk::Window::builder().child(&view).build();
        window.present();
        pump();
        let imp = view.imp();
        let room_id = room.room_id().to_owned();
        imp.room.replace(Some(room));
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        press(&view, "@carol:example.org", NONE);
        assert!(imp.select_unmute.grab_focus());
        let done = OwnedUserId::try_from("@carol:example.org").expect("a user id");
        view.drop_done(&room_id, &[done]);
        assert!(!imp.select_unmute.is_sensitive());
        assert!(imp.select_cancel.is_focus());
        window.destroy();
    }

    #[test]
    fn running_ban_keeps_stop_bar() {
        skip_without_gtk!();
        let view = view();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        let stop = view.begin().expect("nothing runs");
        view.end_selection();
        assert!(view.is_selecting() && view.imp().select_bar.is_visible());
        view.cancel();
        assert!(stop.load(Ordering::Relaxed));
        view.set_running(None);
        view.end_selection();
        assert!(!view.is_selecting() && !view.imp().select_bar.is_visible());
    }

    // As after a change of the list to banned people while every ban was refused.
    #[test]
    fn finished_run_ends_empty_selection() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let view = view();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        view.begin().expect("nothing runs");
        view.imp().store.get().expect("a store").remove_all();
        view.refresh_selection();
        assert!(view.is_selecting(), "Stop stays");
        view.finish(room.room_id(), &[]);
        assert!(!view.is_selecting());
    }

    // A reload behind the open dialog can end the selection before the user confirms.
    #[test]
    fn begin_shows_stop_after_reload() {
        skip_without_gtk!();
        let view = view();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        view.imp().store.get().expect("a store").remove_all();
        view.refresh_selection();
        assert!(!view.is_selecting());
        view.begin().expect("nothing runs");
        assert!(view.imp().select_bar.is_visible());
    }

    // A reload behind the open dialog leaves the pressed button insensitive, so nothing has the
    // focus after it closes.
    #[test]
    fn begin_takes_lost_focus() {
        skip_without_gtk!();
        let view = view();
        view.set_phase(crate::support::list_state::Phase::Loaded);
        let window = gtk::Window::builder().child(&view).build();
        window.present();
        pump();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        gtk::prelude::GtkWindowExt::set_focus(&window, gtk::Widget::NONE);
        view.begin().expect("nothing runs");
        assert!(view.imp().select_cancel.is_focus());
        window.destroy();
    }

    #[test]
    fn rows_show_check_of_own_person() {
        skip_without_gtk!();
        let view = view();
        view.set_phase(crate::support::list_state::Phase::Loaded);
        let window = gtk::Window::builder()
            .default_width(320)
            .default_height(900)
            .child(&view)
            .build();
        window.present();
        pump();
        view.start_selection(Some(&member(&view, "@alice:example.org")));
        // A new first person moves every row to another position.
        view.imp()
            .store
            .get()
            .expect("a store")
            .insert(0, &person(&[("@alice2:example.org", 0)]));
        crate::test_support::pump_for(std::time::Duration::from_millis(150));
        let rows = shown_rows(&view);
        assert!(rows.len() >= 4, "{} rows", rows.len());
        for row in rows {
            let user_id = row.account().expect("an account").user_id();
            let check = row.check();
            assert_eq!(check.is_visible(), user_id != "@me:example.org");
            assert_eq!(
                check.is_active(),
                user_id == "@alice:example.org",
                "{user_id}"
            );
            let words = row.item_description();
            assert_eq!(words == "Selected", check.is_active(), "{user_id}");
        }
        view.end_selection();
        assert!(shown_rows(&view)
            .iter()
            .all(|row| !row.check().is_visible()));
        window.destroy();
    }

    #[test]
    fn right_click_opens_row_menu() {
        skip_without_gtk!();
        let view = view();
        view.set_phase(crate::support::list_state::Phase::Loaded);
        let window = gtk::Window::builder()
            .default_width(320)
            .default_height(900)
            .child(&view)
            .build();
        window.present();
        pump();
        let row = shown_rows(&view).remove(0);
        let expander = row.parent().expect("an expander");
        let click = expander
            .observe_controllers()
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
            .find(|click| click.button() == gtk::gdk::BUTTON_SECONDARY)
            .expect("a secondary click, also over the indent");
        click.emit_by_name::<()>("pressed", &[&1i32, &4f64, &4f64]);
        pump();
        assert!(row.menu_is_open());
        window.destroy();
    }
}
