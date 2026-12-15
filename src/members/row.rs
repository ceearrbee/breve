//! One member-list row: avatar, name, power-level badge and actions menu. It stands for an
//! identity with one account, or for one account of a grouped identity.

use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use super::MembersView;
use crate::domain::space_color::{sender_color_index, SENDER_COLOR_CLASSES};
use crate::models::{IdentityObject, MemberObject};

mod menu;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/member_row.ui")]
    pub struct MemberRow {
        #[template_child]
        pub check: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub account_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub status_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub role_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub call_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub service_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub menu_button: TemplateChild<gtk::MenuButton>,
        pub list_item: glib::WeakRef<gtk::ListItem>,
        pub bindings: RefCell<Vec<glib::Binding>>,
        pub member: RefCell<Option<MemberObject>>,
        pub room: RefCell<Option<Room>>,
        pub reload: RefCell<Option<std::rc::Rc<dyn Fn()>>>,
        pub actions: std::cell::OnceCell<gtk::gio::SimpleActionGroup>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MemberRow {
        const NAME: &'static str = "MemberRow";
        type Type = super::MemberRow;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MemberRow {
        fn constructed(&self) {
            self.parent_constructed();
            self.avatar
                .set_size(crate::appearance::metrics().avatar_member);
            // The ⋮ button takes its own press.
            let click = gtk::GestureClick::new();
            click.connect_released(weak!(self as row, move |click, _, _, _| row
                .obj()
                .pressed(click.current_event_state())));
            self.obj().add_controller(click);

            self.obj().set_cursor_from_name(Some("pointer"));
            super::menu::install_actions(&self.obj());
        }
    }
    impl WidgetImpl for MemberRow {}
    impl BinImpl for MemberRow {}

    impl std::fmt::Debug for MemberRow {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("MemberRow").finish_non_exhaustive()
        }
    }
}

glib::wrapper! {
    pub struct MemberRow(ObjectSubclass<imp::MemberRow>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MemberRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl MemberRow {
    /// At the root of the list. An identity with more than one account shows the count.
    pub(crate) fn bind_member_identity(
        &self,
        person: &IdentityObject,
        room: Option<Room>,
        view: &MembersView,
    ) {
        let Some(primary) = person.primary() else {
            return;
        };
        let own = room
            .as_ref()
            .is_some_and(|room| person.contains_account(room.own_user_id().as_str()));
        let grouped = person.has_multiple_accounts();
        self.bind_member(&primary, room, view, false, grouped.then_some(person));
        self.imp()
            .name_label
            .add_css_class(name_class(&person.key(), own));
        let count = self.imp().count_label.clone();
        count.set_visible(grouped);
        if grouped {
            count.set_label(&person.account_count().to_string());
            count.set_tooltip_text(Some(&accounts_tooltip(person.account_count())));
        }
        let line = person.account_line();
        self.imp().account_label.set_label(&line);
        self.imp().account_label.set_visible(!line.is_empty());
    }

    /// Under the identity's row: the account's name, then the user ID, which tells accounts apart.
    pub(crate) fn bind_account(
        &self,
        account: &MemberObject,
        room: Option<Room>,
        view: &MembersView,
    ) {
        self.bind_member(account, room, view, true, None);
        self.imp().count_label.set_visible(false);
        self.imp().account_label.set_label(&account.user_id());
        self.imp().account_label.set_visible(true);
    }

    fn bind_member(
        &self,
        member: &MemberObject,
        room: Option<Room>,
        view: &MembersView,
        is_account: bool,
        person: Option<&IdentityObject>,
    ) {
        let imp = self.imp();
        imp.member.replace(Some(member.clone()));
        imp.room.replace(room.clone());
        imp.reload
            .replace(Some(std::rc::Rc::new(weak!(view, move || view.reload()))));

        let mut bindings = imp.bindings.borrow_mut();
        bindings.push(
            member
                .bind_property("display-name", &*imp.avatar, "text")
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("avatar", &*imp.avatar, "custom-image")
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("display-name", &*imp.name_label, "label")
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("call-line", &*imp.call_label, "label")
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("call-line", &*imp.call_label, "visible")
                .transform_to(|_, line: String| Some((!line.is_empty()).to_value()))
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("status", &*imp.status_label, "label")
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("status", &*imp.status_label, "visible")
                .transform_to(|_, status: String| Some((!status.is_empty()).to_value()))
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("is-service", &*imp.service_label, "visible")
                .sync_create()
                .build(),
        );
        bindings.push(
            member
                .bind_property("power-role", &*imp.role_label, "label")
                .sync_create()
                .build(),
        );
        let sections = crate::settings::MEMBER_LIST_SECTIONS.get();
        bindings.push(
            member
                .bind_property("power-role", &*imp.role_label, "visible")
                .transform_to(move |_, role: String| {
                    Some(is_showing_role(&role, sections).to_value())
                })
                .sync_create()
                .build(),
        );
        drop(bindings);

        let can_verify = room
            .as_ref()
            .is_some_and(|room| room.own_user_id().as_str() != member.user_id());
        self.build_actions_menu(member, can_verify, person, is_account);

        if let Some(room) = room {
            member.fetch_avatar(room);
        }
    }

    fn build_actions_menu(
        &self,
        member: &MemberObject,
        can_verify: bool,
        person: Option<&IdentityObject>,
        is_account: bool,
    ) {
        let imp = self.imp();
        let grouping = if crate::identity::store::is_kept_apart(&member.user_id()) {
            menu::Grouping::KeptApart
        } else if is_account {
            menu::Grouping::Account
        } else {
            menu::Grouping::Person {
                grouped: person.is_some(),
            }
        };
        // Power belongs to one account, so a row for a grouped user offers none.
        let powers = person.is_none();
        let facts = menu::MemberMenuFacts {
            can_verify,
            can_change_power: powers && member.can_change_power(),
            can_kick: powers && member.can_kick(),
            can_ban: powers && member.can_ban(),
            can_unban: powers && member.can_unban(),
            grouping,
            default_level: member.default_level(),
            own_level: member.own_level(),
            muted: member.muted(),
            other: imp
                .room
                .borrow()
                .as_ref()
                .is_some_and(|room| room.own_user_id().as_str() != member.user_id()),
            bot: powers && self.bot_is_on(),
            selectable: powers && super::select::selectable(member),
        };
        self.mark_power(member.power_level());
        self.mark_muted(facts.muted);
        // The bot setting can change while the row is visible, so it is read at each open.
        let row = self.downgrade();
        rebuild_on_open(&imp.menu_button, move || {
            let bot = row.upgrade().is_some_and(|row| powers && row.bot_is_on());
            menu::member_menu(menu::MemberMenuFacts { bot, ..facts })
        });
        // Name each row's member, or a screen reader reads a list of identical buttons.
        let name = member.display_name();
        imp.menu_button
            .update_property(&[gtk::accessible::Property::Label(
                &gettextrs::gettext("Member menu for {name}")
                    .replace("{name}", crate::support::chars::prefix(&name, 80)),
            )]);
        imp.menu_button.set_visible(true);
        if facts.can_kick || facts.can_ban || facts.can_unban {
            crate::onboarding::tips::maybe_show_on_map(
                crate::onboarding::state::TipId::ModeratorPowers,
                imp.menu_button.upcast_ref(),
            );
        }
    }

    fn copy_user_id(&self) {
        let member = self.imp().member.borrow().clone();
        if let Some(member) = member {
            self.clipboard().set_text(&member.user_id());
        }
    }

    fn link_bound_account(&self) {
        let user_id = self
            .imp()
            .member
            .borrow()
            .as_ref()
            .map(MemberObject::user_id);
        if let Some(user_id) = user_id {
            self.link_another_account(&user_id);
        }
    }

    fn set_bound_kept_apart(&self, apart: bool) {
        let user_id = self
            .imp()
            .member
            .borrow()
            .as_ref()
            .map(MemberObject::user_id);
        let Some(user_id) = user_id else {
            return;
        };
        if apart {
            crate::identity::store::unlink(&user_id);
        }
        crate::identity::store::set_kept_apart(&user_id, apart);
    }

    pub(super) fn set_list_item(&self, item: &gtk::ListItem) {
        self.imp().list_item.set(Some(item));
    }

    pub(super) fn open_menu(&self) {
        self.imp().menu_button.popup();
    }

    fn list_row(&self) -> Option<gtk::TreeListRow> {
        self.parent()
            .and_downcast::<gtk::TreeExpander>()?
            .list_row()
    }

    /// `None` for a grouped person.
    pub(super) fn account(&self) -> Option<MemberObject> {
        super::select::account_of(&self.list_row()?.item()?)
    }

    pub(super) fn show_check(&self, visible: bool, active: bool) {
        self.imp().check.set_visible(visible);
        self.imp().check.set_active(active);
        // The list item has the keyboard focus, so a screen reader reads the pick from it.
        if let Some(item) = self.imp().list_item.upgrade() {
            let words = (visible && active).then(|| gettextrs::gettext("Selected"));
            item.set_accessible_description(&words.unwrap_or_default());
        }
    }

    fn view(&self) -> Option<MembersView> {
        self.ancestor(MembersView::static_type())
            .and_downcast::<MembersView>()
    }

    /// A click, or Return or Space. It opens the profile, or picks the person in a selection.
    pub(super) fn pressed(&self, state: gtk::gdk::ModifierType) {
        let account = self.account();
        let took = self
            .view()
            .is_some_and(|view| view.row_pressed(account.as_ref(), state));
        if !took {
            self.view_profile();
        } else if let Some(group) = self.list_row().filter(gtk::TreeListRow::is_expandable) {
            group.set_expanded(!group.is_expanded());
        }
    }

    fn select(&self) {
        if let (Some(view), Some(account)) = (self.view(), self.account()) {
            view.start_selection(Some(&account));
        }
    }

    pub(crate) fn view_profile(&self) {
        let imp = self.imp();
        let (Some(room), Some(member)) = (imp.room.borrow().clone(), imp.member.borrow().clone())
        else {
            return;
        };
        crate::new_conversation::present_profile(
            self,
            &room.client(),
            &member.user_id(),
            Some(room),
        );
    }

    fn invite_elsewhere(&self) {
        let imp = self.imp();
        let (Some(room), Some(member)) = (imp.room.borrow().clone(), imp.member.borrow().clone())
        else {
            return;
        };
        crate::new_conversation::present_invite_to_room(self, room.client(), member.user_id());
    }

    fn verify(&self) {
        let imp = self.imp();
        let (Some(room), Some(member)) = (imp.room.borrow().clone(), imp.member.borrow().clone())
        else {
            return;
        };
        let Ok(user_id) = OwnedUserId::try_from(member.user_id()) else {
            return;
        };
        let client = room.client();
        let row = self.downgrade();
        let asked = user_id.clone();
        crate::dialogs::verification::confirm_user_verification(
            self,
            &room.client(),
            &asked,
            move || {
                if let Some(row) = row.upgrade() {
                    row.verify_now(client.clone(), user_id.clone());
                }
            },
        );
    }

    fn verify_now(&self, client: matrix_sdk::Client, user_id: OwnedUserId) {
        let person = client.user_id() != Some(&*user_id);
        let parent = self
            .root()
            .and_downcast::<gtk::Window>()
            .map(|parent| parent.downgrade());
        let row = self.downgrade();
        let generation = crate::matrix::current_session_generation();
        glib::spawn_future_local(async move {
            match crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::start_user_verification(client, user_id).await
            })
            .await
            {
                // A verification of an ended session has no one to show it to.
                Ok(_) if !crate::matrix::session_is(generation) => {}
                Ok((updates, control)) => {
                    let parent = parent.and_then(|parent| parent.upgrade());
                    let dialog = crate::dialogs::verification::VerificationDialog::default();
                    dialog.set_other_user(person);
                    dialog.start(updates, control);
                    dialog.present(parent.as_ref());
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to start user verification");
                    if let Some(row) = row.upgrade() {
                        crate::support::widgets::toast_near(
                            &row,
                            &gettextrs::gettext("The verification didn't start. Try again."),
                        );
                    }
                }
            }
        });
    }

    fn moderation_context(&self) -> Option<(Room, crate::moderation::Target, bool)> {
        let imp = self.imp();
        let (room, member) = (imp.room.borrow().clone()?, imp.member.borrow().clone()?);
        let user_id = OwnedUserId::try_from(member.user_id()).ok()?;
        let target = crate::moderation::Target {
            user_id,
            name: member.display_name(),
        };
        Some((room, target, member.can_redact_others()))
    }

    fn moderate(&self, action: crate::moderation::Action) {
        let Some((room, target, can_redact)) = self.moderation_context() else {
            return;
        };
        let reload = self.reload_hook();
        crate::moderation::moderate(self, room, action, target, "", can_redact, reload);
    }

    pub(super) fn bot_offers(&self, action: crate::moderation::bot::BotAction) -> bool {
        self.imp()
            .room
            .borrow()
            .as_ref()
            .is_some_and(|room| crate::moderation::bot::offers(room.room_id().as_str(), action))
    }

    // Whether the room's bot accepts commands or has a ban list room.
    fn bot_is_on(&self) -> bool {
        use crate::moderation::bot::BotAction;
        self.bot_offers(BotAction::Ban) || self.bot_offers(BotAction::Kick) || self.has_ban_list()
    }

    pub(super) fn has_ban_list(&self) -> bool {
        self.imp()
            .room
            .borrow()
            .as_ref()
            .is_some_and(|room| crate::moderation::bot::list::has_list(room.room_id().as_str()))
    }

    pub(super) fn add_to_ban_list(&self) {
        let Some((room, target, _)) = self.moderation_context() else {
            return;
        };
        crate::moderation::bot::list::add(self, &room, target);
    }

    /// The bot path checks the bot room and asks first.
    pub(super) fn bot_command(&self, action: crate::moderation::bot::BotAction) {
        let Some((room, target, _)) = self.moderation_context() else {
            return;
        };
        crate::moderation::bot::begin(self, &room, target, action);
    }

    // The answer goes to the member bound when the user asked, even if the list reloads and
    // binds the row to someone else while the dialog is open.
    fn ask_level(&self) {
        let Some(ask) = self.level_ask() else {
            return;
        };
        let row = self.downgrade();
        let (name, current) = (ask.target.name.clone(), ask.current);
        crate::moderation::ask_level(self, &name, current, move |level| {
            if let Some(row) = row.upgrade() {
                ask.send(&row, crate::matrix::power::UserLevel::Exact(level));
            }
        });
    }

    pub(super) fn change_level(&self, to: crate::matrix::power::UserLevel) {
        if let Some(ask) = self.level_ask() {
            ask.send(self, to);
        }
    }

    pub(super) fn level_ask(&self) -> Option<LevelAsk> {
        let level = self.imp().member.borrow().as_ref()?.power_level();
        let (room, target, _) = self.moderation_context()?;
        Some(LevelAsk {
            room,
            target,
            current: level,
            reload: std::rc::Rc::new(self.reload_hook()),
        })
    }

    // Take it before the request starts. A recycled row has no hook after `unbind`.
    fn reload_hook(&self) -> impl Fn() + 'static {
        let reload = self.imp().reload.borrow().clone();
        move || {
            if let Some(reload) = reload.as_ref() {
                reload();
            }
        }
    }

    pub(crate) fn unbind(&self) {
        let imp = self.imp();
        // An open menu acts on the member it opened for, so it closes here and can't act on the
        // next one.
        imp.menu_button.popdown();
        for binding in imp.bindings.take() {
            binding.unbind();
        }
        // A row is recycled between an identity and an account. Reset every state that a bind set
        // by hand, or it carries over to the next row.
        imp.count_label.set_visible(false);
        imp.account_label.set_visible(false);
        imp.name_label.remove_css_class("dimmed");
        for class in SENDER_COLOR_CLASSES.iter().chain(&["own"]) {
            imp.name_label.remove_css_class(class);
        }
        imp.member.replace(None);
        imp.room.replace(None);
        imp.reload.replace(None);
    }

    fn link_another_account(&self, anchor: &str) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        crate::identity::picker::present(self, room, anchor);
    }
}

/// A level change for the member the row held when asked. A recycled row holds another later.
pub(super) struct LevelAsk {
    room: Room,
    target: crate::moderation::Target,
    pub(super) current: i64,
    reload: std::rc::Rc<dyn Fn()>,
}

impl LevelAsk {
    pub(super) fn change(
        &self,
        to: crate::matrix::power::UserLevel,
    ) -> crate::matrix::power::Change {
        crate::matrix::power::Change::Person {
            user_id: self.target.user_id.clone(),
            to,
        }
    }

    fn send(&self, parent: &impl IsA<gtk::Widget>, to: crate::matrix::power::UserLevel) {
        let reload = self.reload.clone();
        crate::moderation::change_power(
            parent,
            self.room.clone(),
            &self.target.name,
            self.change(to),
            move |done| {
                if done.is_some() {
                    reload();
                }
            },
        );
    }
}

/// Palette color class of the key (the timeline's palette), or `own` for the user.
pub(super) fn name_class(key: &str, own: bool) -> &'static str {
    if own {
        "own"
    } else {
        SENDER_COLOR_CLASSES[sender_color_index(key)]
    }
}

fn accounts_tooltip(count: u32) -> String {
    gettextrs::gettext("This person has {count} accounts").replace("{count}", &count.to_string())
}

fn rebuild_on_open(button: &gtk::MenuButton, build: impl Fn() -> gtk::gio::Menu + 'static) {
    button.set_menu_model(Some(&build()));
    button.set_create_popup_func(move |button| {
        button.set_menu_model(Some(&build()));
    });
}

// Shows only where no section heading names the role.
fn is_showing_role(role: &str, sections: bool) -> bool {
    !role.is_empty() && !sections
}

#[cfg(test)]
impl MemberRow {
    pub(super) fn check(&self) -> gtk::CheckButton {
        self.imp().check.get()
    }

    pub(super) fn item_description(&self) -> glib::GString {
        let item = self.imp().list_item.upgrade().expect("a list item");
        item.accessible_description()
    }

    pub(super) fn menu_is_open(&self) -> bool {
        self.imp().menu_button.is_active()
    }
}

#[cfg(test)]
mod role_tests {
    #[test]
    fn section_heading_names_role_once() {
        assert!(!super::is_showing_role("Moderator", true));
        assert!(super::is_showing_role("Moderator", false));
        assert!(!super::is_showing_role("", false));
    }

    #[test]
    fn menu_rebuilt_at_each_open() {
        use gtk::prelude::*;
        skip_without_gtk!();
        let made = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = made.clone();
        let button = gtk::MenuButton::new();
        super::rebuild_on_open(&button, move || {
            count.set(count.get() + 1);
            let menu = gtk::gio::Menu::new();
            menu.append(Some(&count.get().to_string()), None);
            menu
        });
        assert_eq!(made.get(), 1, "one model made");
        let window = gtk::Window::new();
        window.set_child(Some(&button));
        window.present();
        crate::test_support::pump();
        button.popup();
        crate::test_support::pump();
        button.popdown();
        button.popup();
        crate::test_support::pump();
        assert!(made.get() >= 3, "re-read on open");
        button.popdown();
        window.close();
    }
}

#[cfg(test)]
mod tests {
    use adw::subclass::prelude::*;
    use gtk::prelude::*;

    #[test]
    fn unbind_closes_menu() {
        skip_without_gtk!();
        let row: super::MemberRow = glib::Object::new();
        let window = gtk::Window::new();
        window.set_child(Some(&row));
        window.present();
        crate::test_support::pump();
        let button = row.imp().menu_button.get();
        button.set_popover(Some(&gtk::Popover::new()));
        button.popup();
        crate::test_support::pump();
        assert!(button.is_active());
        row.unbind();
        crate::test_support::pump();
        assert!(!button.is_active());
        window.destroy();
    }
}
