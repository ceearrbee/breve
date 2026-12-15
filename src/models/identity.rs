use gtk::gio;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::member::{display_name_or_id, MemberObject};
use crate::identity::Identity;
use crate::matrix::power::Role;
use crate::matrix::MemberInfo;

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;
    use glib::Properties;

    #[derive(Default, Properties)]
    #[properties(wrapper_type = super::IdentityObject)]
    pub struct IdentityObject {
        /// The anchor account's user ID, which every surface that colors a user hashes.
        #[property(get, set)]
        pub key: RefCell<String>,
        #[property(get, set)]
        pub display_name: RefCell<String>,
        #[property(get, set)]
        pub power_level: Cell<i64>,
        #[property(get, set)]
        pub muted: Cell<bool>,
        #[property(get, set)]
        pub default_level: Cell<i64>,
        #[property(get, set)]
        pub power_role: RefCell<String>,
        /// Number of accounts for this user. A count of one is an ordinary row.
        #[property(get, set)]
        pub account_count: Cell<u32>,
        pub accounts: RefCell<Vec<MemberObject>>,
        pub(crate) source: RefCell<Option<super::Source>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for IdentityObject {
        const NAME: &'static str = "IdentityObject";
        type Type = super::IdentityObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for IdentityObject {}

    impl std::fmt::Debug for IdentityObject {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("IdentityObject").finish_non_exhaustive()
        }
    }
}

/// Grouping result, an account snapshot and each name after nicknames. Equal sources make equal
/// rows.
#[derive(Debug, PartialEq)]
pub(crate) struct Source {
    identity: Identity,
    name: String,
    infos: Vec<MemberInfo>,
    account_names: Vec<String>,
}

impl Source {
    pub(crate) fn new(
        identity: &Identity,
        members: &std::collections::HashMap<String, MemberInfo>,
    ) -> Self {
        let infos: Vec<MemberInfo> = identity
            .accounts
            .iter()
            .filter_map(|user_id| members.get(user_id).cloned())
            .collect();
        let account_names = infos
            .iter()
            .map(|info| display_name_or_id(info.display_name.as_deref(), info.user_id.as_str()))
            .collect();
        Self {
            identity: identity.clone(),
            name: display_name_or_id(identity.display_name.as_deref(), identity.key.as_str()),
            infos,
            account_names,
        }
    }

    pub(crate) fn key(&self) -> &str {
        self.identity.key.as_str()
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn account_line(&self) -> String {
        let accounts: Vec<(String, String)> = self
            .account_names
            .iter()
            .cloned()
            .zip(self.infos.iter().map(|info| info.user_id.to_string()))
            .collect();
        crate::identity::account_line(&accounts)
    }

    /// Highest level for accounts linked by hand, lowest for a group formed by name.
    pub(crate) fn power_level(&self) -> i64 {
        self.identity.power_level
    }

    pub(crate) fn role(&self) -> crate::matrix::power::Role {
        let infos = &self.infos;
        crate::matrix::power::Role::from_facts(
            self.power_level(),
            infos.first().map_or(0, |info| info.default_level),
            !infos.is_empty() && infos.iter().all(|info| info.muted),
        )
    }

    pub(crate) fn since_ms(&self) -> Option<u64> {
        self.infos.iter().filter_map(|info| info.since_ms).max()
    }
}

glib::wrapper! {
    pub struct IdentityObject(ObjectSubclass<imp::IdentityObject>);
}

impl IdentityObject {
    /// Skips an account missing from the snapshot. An old link can't make an empty row.
    #[cfg(test)]
    pub(crate) fn from_identity(
        identity: &Identity,
        members: &std::collections::HashMap<String, MemberInfo>,
    ) -> Self {
        Self::from_source(Source::new(identity, members))
    }

    pub(crate) fn from_source(source: Source) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_key(source.identity.key.as_str());
        obj.set_display_name(source.name.as_str());
        obj.set_power_level(source.identity.power_level);
        let infos = &source.infos;
        obj.set_muted(!infos.is_empty() && infos.iter().all(|info| info.muted));
        obj.set_default_level(infos.first().map_or(0, |info| info.default_level));
        obj.set_power_role(crate::domain::roles::badge(obj.role()));

        let accounts: Vec<MemberObject> = infos.iter().map(MemberObject::from_info).collect();
        obj.set_account_count(u32::try_from(accounts.len()).unwrap_or(u32::MAX));
        obj.imp().accounts.replace(accounts);
        obj.imp().source.replace(Some(source));
        obj
    }

    pub(crate) fn built_from(&self, source: &Source) -> bool {
        self.imp().source.borrow().as_ref() == Some(source)
    }

    /// Role from [`Self::power_level`]. The user counts as muted only if every account is muted.
    pub(crate) fn role(&self) -> Role {
        Role::from_facts(self.power_level(), self.default_level(), self.muted())
    }

    pub(crate) fn primary(&self) -> Option<MemberObject> {
        let key = self.key();
        let accounts = self.imp().accounts.borrow();
        accounts
            .iter()
            .find(|account| account.user_id() == key)
            .or_else(|| accounts.first())
            .cloned()
    }

    pub(crate) fn accounts(&self) -> Vec<MemberObject> {
        self.imp().accounts.borrow().clone()
    }

    pub(crate) fn mark_room_call(&self, in_call: &std::collections::HashSet<String>) {
        for account in self.imp().accounts.borrow().iter() {
            account.mark_room_call(in_call.contains(&account.user_id()));
        }
    }

    pub(crate) fn contains_account(&self, user_id: &str) -> bool {
        self.imp()
            .accounts
            .borrow()
            .iter()
            .any(|account| account.user_id() == user_id)
    }

    pub(crate) fn account_line(&self) -> String {
        self.imp()
            .source
            .borrow()
            .as_ref()
            .map(Source::account_line)
            .unwrap_or_default()
    }

    pub(crate) fn has_multiple_accounts(&self) -> bool {
        self.account_count() > 1
    }

    /// `None` for a single account. The tree row shows no expander arrow.
    pub(crate) fn child_model(&self) -> Option<gio::ListModel> {
        if !self.has_multiple_accounts() {
            return None;
        }
        let store = gio::ListStore::new::<MemberObject>();
        for account in self.imp().accounts.borrow().iter() {
            store.append(account);
        }
        Some(store.upcast())
    }

    /// Whether `needle` matches this person or one of their accounts. A search finds a grouped
    /// account.
    pub(crate) fn matches(&self, needle: &str) -> bool {
        if crate::support::casefold::contains(&self.display_name(), needle) {
            return true;
        }
        self.imp()
            .accounts
            .borrow()
            .iter()
            .any(|account| crate::support::casefold::contains(&account.user_id(), needle))
    }
}
