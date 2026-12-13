use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio};
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use super::avatar;
use super::identity::Source;
use super::IdentityObject;
use crate::domain::member_sections::MemberOrder;
use crate::matrix::power::Role;
use crate::matrix::MemberInfo;

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;
    use glib::Properties;

    #[derive(Default, Properties)]
    #[properties(wrapper_type = super::MemberObject)]
    pub struct MemberObject {
        /// Requests made, at most [`super::AVATAR_ATTEMPTS`].
        pub avatar_attempts: Cell<u8>,
        /// Set while an avatar fetch runs. A second bind starts no other.
        pub avatar_in_flight: Cell<bool>,
        #[property(get, set)]
        pub user_id: RefCell<String>,
        #[property(get, set)]
        pub display_name: RefCell<String>,
        #[property(get, set)]
        pub power_level: Cell<i64>,
        #[property(get, set)]
        pub muted: Cell<bool>,
        #[property(get, set)]
        pub default_level: Cell<i64>,
        /// The signed-in user's power level, the highest level they can give.
        #[property(get, set)]
        pub own_level: Cell<i64>,
        /// Badge text "Owner", "Admin", "Moderator" or "Muted", or empty for no badge.
        #[property(get, set)]
        pub power_role: RefCell<String>,
        #[property(get, set)]
        pub can_kick: Cell<bool>,
        #[property(get, set)]
        pub can_ban: Cell<bool>,
        #[property(get, set)]
        pub can_unban: Cell<bool>,
        #[property(get, set)]
        pub can_change_power: Cell<bool>,
        #[property(get, set)]
        pub can_redact_others: Cell<bool>,
        /// From the user's global profile.
        #[property(get, set)]
        pub in_a_call: Cell<bool>,
        #[property(get, set)]
        pub in_room_call: Cell<bool>,
        #[property(get, set)]
        pub call_line: RefCell<String>,
        #[property(get, set)]
        pub status: RefCell<String>,
        /// Whether a bridge declared this account as one it manages.
        #[property(get, set)]
        pub is_service: Cell<bool>,
        /// `None` falls back to initials.
        #[property(get, set, nullable)]
        pub avatar: RefCell<Option<gdk::Paintable>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MemberObject {
        const NAME: &'static str = "MemberObject";
        type Type = super::MemberObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for MemberObject {}

    impl std::fmt::Debug for MemberObject {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("MemberObject").finish_non_exhaustive()
        }
    }
}

glib::wrapper! {
    pub struct MemberObject(ObjectSubclass<imp::MemberObject>);
}

// A "no avatar" answer and a failure look the same. A second bind tries once more.
const AVATAR_ATTEMPTS: u8 = 2;

impl MemberObject {
    pub(super) fn from_info(info: &MemberInfo) -> Self {
        let obj: Self = glib::Object::new();
        let user_id = info.user_id.as_str();
        obj.set_user_id(user_id);
        obj.set_display_name(display_name_marked(
            info.display_name.as_deref(),
            info.name_ambiguous,
            user_id,
        ));
        // The link cache holds the name the timeline shows. A user ID isn't a name,
        // so `remember_user` skips it.
        let shown = crate::matrix::name_or_id_marked(
            info.display_name.as_deref(),
            info.name_ambiguous,
            user_id,
        );
        crate::matrix::remember_user(&info.user_id, &shown);
        obj.set_power_level(info.power_level);
        obj.set_muted(info.muted);
        obj.set_default_level(info.default_level);
        obj.set_own_level(info.own_level);
        obj.set_power_role(crate::domain::roles::badge(obj.role()));
        obj.set_can_kick(info.can_kick);
        obj.set_can_ban(info.can_ban);
        obj.set_can_unban(info.can_unban);
        obj.set_can_change_power(info.can_change_power);
        obj.set_can_redact_others(info.can_redact_others);
        obj.set_in_a_call(info.in_a_call);
        obj.set_in_room_call(info.in_room_call);
        obj.set_call_line(crate::domain::call_notice::member_line(
            info.in_a_call,
            info.in_room_call,
        ));
        obj.set_status(info.status.as_str());
        obj.set_is_service(info.is_service);
        obj
    }

    pub(crate) fn mark_room_call(&self, in_room_call: bool) {
        if self.in_room_call() == in_room_call {
            return;
        }
        self.set_in_room_call(in_room_call);
        self.set_call_line(crate::domain::call_notice::member_line(
            self.in_a_call(),
            in_room_call,
        ));
    }

    pub(crate) fn role(&self) -> Role {
        Role::from_facts(self.power_level(), self.default_level(), self.muted())
    }

    /// Fetches this member's avatar once into `avatar`. State lives on the item, which lets a late
    /// download reach the right row. Only visible rows bind.
    pub(crate) fn fetch_avatar(&self, room: Room) {
        let attempts = self.imp().avatar_attempts.get();
        if self.avatar().is_some()
            || attempts >= AVATAR_ATTEMPTS
            || self.imp().avatar_in_flight.get()
        {
            return;
        }
        let Ok(user_id) = OwnedUserId::try_from(self.user_id()) else {
            return;
        };
        let _ = avatar::spend_attempt(&self.imp().avatar_attempts);
        self.imp().avatar_in_flight.set(true);
        let obj = self.clone();
        glib::spawn_future_local(async move {
            // A panic in the fetch also clears the flag. A later bind tries again.
            let bytes = crate::support::runtime::spawn_tokio(async move {
                avatar::member_avatar(&room, &user_id).await
            })
            .await
            .unwrap_or_default();
            if let Some(bytes) = bytes {
                if let Some(paintable) = avatar::decode_avatar(bytes).await {
                    obj.set_avatar(Some(paintable));
                }
            }
            // Cleared after the decode. A bind during a slow decode doesn't start a
            // second download.
            obj.imp().avatar_in_flight.set(false);
        });
    }
}

/// Nickname, then homeserver name, then user ID. The nickname also sorts the list. Extends
/// [`crate::matrix::name_or_id`], and every widget that names a user calls this.
pub(crate) fn display_name_or_id(display_name: Option<&str>, user_id: &str) -> String {
    let fallback = crate::matrix::name_or_id(display_name, user_id);
    crate::contacts::display_name(user_id, &fallback)
}

// `display_name_or_id` with the user ID added after a name another member also has.
fn display_name_marked(display_name: Option<&str>, ambiguous: bool, user_id: &str) -> String {
    let fallback = crate::matrix::name_or_id_marked(display_name, ambiguous, user_id);
    crate::contacts::display_name(user_id, &fallback)
}

#[cfg(test)]
pub(crate) fn build_member_list(store: &gio::ListStore, members: Vec<MemberInfo>) {
    let (identities, by_id) = identities_of(members);
    let mut sources: Vec<Source> = identities
        .iter()
        .map(|identity| Source::new(identity, &by_id))
        .collect();
    sort_sources(&mut sources, MemberOrder::Role);
    let mut held = identities_by_key(store);
    let people: Vec<IdentityObject> = sources
        .into_iter()
        .map(|source| identity_for_source(&mut held, source))
        .collect();
    super::reduce::splice_changed(store, &people);
}

// Members per slice of `build_member_list_sliced`. Each is two objects, and 50 000 in one pass
// blocked the GTK thread for a second.
const SLICE: usize = 1000;

/// Fills `store` in `order`. Only this sets member order. A second sorter would split
/// sections. Works in [`SLICE`] slices between main-loop turns and stops unchanged once `current`
/// says a newer load won.
pub(crate) async fn build_member_list_sliced(
    store: &gio::ListStore,
    members: Vec<MemberInfo>,
    order: MemberOrder,
    current: impl Fn() -> bool,
) {
    let pause = || async {
        glib::timeout_future(std::time::Duration::ZERO).await;
        current()
    };
    let (identities, by_id) = identities_of(members);
    if !pause().await {
        return;
    }
    let mut sources = Vec::with_capacity(identities.len());
    for slice in identities.chunks(SLICE) {
        sources.extend(slice.iter().map(|identity| Source::new(identity, &by_id)));
        if !pause().await {
            return;
        }
    }
    drop(by_id);
    sort_sources(&mut sources, order);
    if !pause().await {
        return;
    }
    let mut held = identities_by_key(store);
    let mut people = Vec::with_capacity(sources.len());
    let mut sources = sources.into_iter().peekable();
    while sources.peek().is_some() {
        people.extend(
            sources
                .by_ref()
                .take(SLICE)
                .map(|source| identity_for_source(&mut held, source)),
        );
        if sources.peek().is_some() && !pause().await {
            return;
        }
    }
    super::reduce::splice_changed(store, &people);
}

fn identities_of(
    members: Vec<MemberInfo>,
) -> (
    Vec<crate::identity::Identity>,
    std::collections::HashMap<String, MemberInfo>,
) {
    let accounts: Vec<crate::identity::Account> = members
        .iter()
        .map(|info| crate::identity::Account {
            user_id: info.user_id.to_string(),
            display_name: info.display_name.clone(),
            power_level: info.power_level,
        })
        .collect();
    let by_id = members
        .into_iter()
        .map(|info| (info.user_id.to_string(), info))
        .collect();
    (crate::identity::index::identities_for(&accounts), by_id)
}

// Sorts within each section: the section leads the key, so each heading gets its rows together.
// Keys are cached per member. Folding two names on each of the n log n
// comparisons was slow in a big room.
fn sort_sources(sources: &mut [Source], order: MemberOrder) {
    use std::cmp::Reverse;
    let section = |source: &Source| crate::domain::member_sections::member_bucket(source.role());
    match order {
        MemberOrder::Role => sources.sort_by_cached_key(|source| {
            (
                Reverse(source.power_level()),
                crate::support::casefold::key(source.name()),
            )
        }),
        MemberOrder::Name => sources.sort_by_cached_key(|source| {
            (
                section(source),
                crate::support::casefold::key(source.name()),
            )
        }),
        // A member with no known time goes last in the section.
        MemberOrder::Newest => sources.sort_by_cached_key(|source| {
            (
                section(source),
                Reverse(source.since_ms()),
                crate::support::casefold::key(source.name()),
            )
        }),
    }
}

fn identities_by_key(store: &gio::ListStore) -> std::collections::HashMap<String, IdentityObject> {
    crate::support::list_model::items::<IdentityObject>(store)
        .map(|person| (person.key(), person))
        .collect()
}

// Reuses the existing object if the source is unchanged. Its row, avatar and call marks stay.
fn identity_for_source(
    held: &mut std::collections::HashMap<String, IdentityObject>,
    source: Source,
) -> IdentityObject {
    match held.remove(source.key()) {
        Some(person) if person.built_from(&source) => person,
        _ => IdentityObject::from_source(source),
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_user_id, OwnedUserId};

    use super::*;

    #[test]
    fn member_avatar_fetches_serialize() {
        skip_without_gtk!();
        let (_runtime, _server, room) = crate::test_support::mock_room();
        let member = MemberObject::from_info(&info(owned_user_id!("@alice:example.org"), None, 0));
        member.fetch_avatar(room.clone());
        member.fetch_avatar(room.clone());
        assert!(member.imp().avatar_in_flight.get());
        assert_eq!(member.imp().avatar_attempts.get(), 1);
        assert!(crate::test_support::pump_until(|| !member
            .imp()
            .avatar_in_flight
            .get()));
        for _ in 0..3 {
            member.fetch_avatar(room.clone());
            crate::test_support::pump_until(|| !member.imp().avatar_in_flight.get());
        }
        assert_eq!(member.imp().avatar_attempts.get(), AVATAR_ATTEMPTS);
        assert!(member.avatar().is_none());
    }

    fn info(user: OwnedUserId, name: Option<&str>, power: i64) -> MemberInfo {
        MemberInfo {
            user_id: user,
            display_name: name.map(ToOwned::to_owned),
            name_ambiguous: false,
            avatar_url: None,
            power_level: power,
            muted: power < 0,
            default_level: 0,
            own_level: 100,
            can_kick: false,
            can_ban: false,
            can_unban: false,
            can_change_power: false,
            can_redact_others: false,
            is_service: false,
            in_a_call: false,
            in_room_call: false,
            status: String::new(),
            since_ms: None,
        }
    }

    #[test]
    fn member_name_cached_for_mentions() {
        let mut member = info(
            owned_user_id!("@evil-chip:example.org"),
            Some("Ali\u{200B}ce"),
            0,
        );
        member.name_ambiguous = true;
        MemberObject::from_info(&member);
        assert_eq!(
            crate::matrix::user_display_name("@evil-chip:example.org").as_deref(),
            Some("Alice (@evil-chip:example.org)")
        );
    }

    #[test]
    fn ambiguous_name_adds_user_id() {
        let mut member = info(owned_user_id!("@alice:example.org"), Some("Alice"), 0);
        assert_eq!(MemberObject::from_info(&member).display_name(), "Alice");
        member.name_ambiguous = true;
        assert_eq!(
            MemberObject::from_info(&member).display_name(),
            "Alice (@alice:example.org)"
        );
    }

    #[test]
    fn member_object_exposes_status() {
        let mut member = info(owned_user_id!("@alice:example.org"), Some("Alice"), 0);
        member.status = "🎧 Listening".to_owned();
        assert_eq!(MemberObject::from_info(&member).status(), "🎧 Listening");
        let quiet = info(owned_user_id!("@bob:example.org"), Some("Bob"), 0);
        assert_eq!(MemberObject::from_info(&quiet).status(), "");
    }

    #[test]
    fn display_name_falls_back() {
        assert_eq!(
            display_name_or_id(Some("Alice"), "@alice:example.org"),
            "Alice"
        );
        assert_eq!(
            display_name_or_id(None, "@alice:example.org"),
            "@alice:example.org"
        );
        assert_eq!(
            display_name_or_id(Some(""), "@alice:example.org"),
            "@alice:example.org"
        );
    }

    #[test]
    fn nickname_replaces_member_name() {
        assert!(crate::contacts::set_card(
            "@alice:example.org",
            "Alice",
            "",
            None
        ));
        assert_eq!(
            display_name_or_id(Some("Alexandra"), "@alice:example.org"),
            "Alice"
        );
        assert_eq!(display_name_or_id(Some("Bob"), "@bob:example.org"), "Bob");
        assert_eq!(display_name_or_id(None, "@alice:example.org"), "Alice");
    }

    #[test]
    fn list_sorts_by_power_name() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(
            &store,
            vec![
                info(owned_user_id!("@zoe:example.org"), Some("Zoe"), 0),
                info(owned_user_id!("@admin:example.org"), Some("Admin"), 100),
                info(owned_user_id!("@amy:example.org"), Some("Amy"), 0),
                info(owned_user_id!("@mod:example.org"), Some("Mod"), 50),
            ],
        );

        let names: Vec<String> = (0..store.n_items())
            .map(|i| {
                store
                    .item(i)
                    .and_downcast::<IdentityObject>()
                    .unwrap()
                    .display_name()
            })
            .collect();
        // Admin (100), Mod (50), then the two zero-power members alphabetically.
        assert_eq!(names, ["Admin", "Mod", "Amy", "Zoe"]);
    }

    #[test]
    fn accounts_stay_separate_until_linked() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(
            &store,
            vec![
                info(owned_user_id!("@alice:example.org"), Some("Alice"), 0),
                info(owned_user_id!("@bob:other.org"), Some("Alice"), 0),
            ],
        );
        assert_eq!(store.n_items(), 2);
        for i in 0..store.n_items() {
            let person = store.item(i).and_downcast::<IdentityObject>().unwrap();
            assert_eq!(person.account_count(), 1);
            assert!(person.child_model().is_none());
        }
    }

    #[test]
    fn list_replaces_on_build() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(
            &store,
            vec![info(owned_user_id!("@alice:example.org"), Some("Alice"), 0)],
        );
        build_member_list(
            &store,
            vec![
                info(owned_user_id!("@bob:example.org"), Some("B"), 0),
                info(owned_user_id!("@carol:example.org"), Some("C"), 0),
            ],
        );
        assert_eq!(store.n_items(), 2);
    }

    fn people(store: &gio::ListStore) -> Vec<IdentityObject> {
        crate::support::list_model::items::<IdentityObject>(store).collect()
    }

    // Each change to `store` while `f` runs, as `(position, removed, added)`.
    fn changes(store: &gio::ListStore, f: impl FnOnce()) -> Vec<(u32, u32, u32)> {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = seen.clone();
        let handler = store.connect_items_changed(move |_, at, removed, added| {
            log.borrow_mut().push((at, removed, added));
        });
        f();
        store.disconnect(handler);
        seen.take()
    }

    fn three() -> Vec<MemberInfo> {
        vec![
            info(owned_user_id!("@alice:example.org"), Some("Alice"), 0),
            info(owned_user_id!("@bob:example.org"), Some("Bo"), 0),
            info(owned_user_id!("@carol:example.org"), Some("Cy"), 0),
        ]
    }

    #[test]
    fn unchanged_reload_emits_no_changes() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(&store, three());
        let before = people(&store);
        assert!(changes(&store, || build_member_list(&store, three())).is_empty());
        assert_eq!(people(&store), before);
    }

    #[test]
    fn changed_member_replaces_row() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(&store, three());
        let before = people(&store);
        let mut next = three();
        next[1].status = "Away".to_owned();
        assert_eq!(
            changes(&store, || build_member_list(&store, next)),
            [(1, 1, 1)]
        );
        let after = people(&store);
        assert_eq!(after[0], before[0]);
        assert_ne!(after[1], before[1]);
        assert_eq!(after[2], before[2]);
    }

    #[test]
    fn new_picture_replaces_row() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(&store, three());
        let before = people(&store);
        let mut next = three();
        next[0].avatar_url = Some("mxc://localhost/new".to_owned());
        build_member_list(&store, next);
        assert_ne!(people(&store)[0], before[0]);
    }

    #[test]
    fn joiner_is_one_insertion() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(&store, three());
        let mut next = three();
        next.push(info(owned_user_id!("@bb:example.org"), Some("Bob"), 0));
        assert_eq!(
            changes(&store, || build_member_list(&store, next)),
            [(2, 0, 1)]
        );
        assert_eq!(store.n_items(), 4);
    }

    #[test]
    fn badge_only_for_elevated_members() {
        let admin = MemberObject::from_info(&info(
            owned_user_id!("@alice:example.org"),
            Some("Alice"),
            100,
        ));
        assert_eq!(admin.power_role(), "Admin");

        let plain =
            MemberObject::from_info(&info(owned_user_id!("@bob:example.org"), Some("B"), 0));
        assert_eq!(plain.power_role(), "");
    }

    #[test]
    fn muted_and_owner_have_badge() {
        let muted = MemberObject::from_info(&info(owned_user_id!("@m:example.org"), Some("M"), -1));
        assert_eq!(muted.power_role(), "Muted");
        assert_eq!(muted.role(), Role::Muted);
        let owner =
            MemberObject::from_info(&info(owned_user_id!("@o:example.org"), Some("O"), i64::MAX));
        assert_eq!(owner.power_role(), "Owner");
    }

    #[test]
    fn nonzero_default_has_no_badge() {
        let mut member = info(owned_user_id!("@d:example.org"), Some("D"), 10);
        member.default_level = 10;
        let object = MemberObject::from_info(&member);
        assert_eq!(object.role(), Role::Member);
        assert_eq!(object.power_role(), "");
    }

    fn names_of(store: &gio::ListStore) -> Vec<String> {
        crate::support::list_model::items::<IdentityObject>(store)
            .map(|person| person.display_name())
            .collect()
    }

    fn many(count: usize) -> Vec<MemberInfo> {
        (0..count)
            .map(|n| {
                let user = OwnedUserId::try_from(format!("@m{n}:localhost")).expect("an id");
                info(
                    user,
                    Some(&format!("M {n:05}")),
                    if n % 7 == 0 { 50 } else { 0 },
                )
            })
            .collect()
    }

    #[test]
    fn newest_first_orders_by_time() {
        let at = |user: &str, name: &str, power: i64, since: Option<u64>| MemberInfo {
            since_ms: since,
            ..info(
                OwnedUserId::try_from(user).expect("an id"),
                Some(name),
                power,
            )
        };
        let store = gio::ListStore::new::<IdentityObject>();
        let members = vec![
            at("@alice:example.org", "Alice", 0, Some(10)),
            at("@bob:example.org", "Bob", 0, Some(30)),
            at("@carol:example.org", "Cy", 0, None),
            at("@d:example.org", "Dee", 100, Some(5)),
        ];
        glib::MainContext::default().block_on(build_member_list_sliced(
            &store,
            members.clone(),
            MemberOrder::Newest,
            || true,
        ));
        assert_eq!(names_of(&store), ["Dee", "Bob", "Alice", "Cy"]);
        glib::MainContext::default().block_on(build_member_list_sliced(
            &store,
            members,
            MemberOrder::Name,
            || true,
        ));
        assert_eq!(names_of(&store), ["Dee", "Alice", "Bob", "Cy"]);
    }

    #[test]
    fn sliced_build_gives_same_list() {
        let whole = gio::ListStore::new::<IdentityObject>();
        build_member_list(&whole, many(2500));
        let sliced = gio::ListStore::new::<IdentityObject>();
        glib::MainContext::default().block_on(build_member_list_sliced(
            &sliced,
            many(2500),
            MemberOrder::Role,
            || true,
        ));
        assert_eq!(names_of(&sliced), names_of(&whole));
    }

    #[test]
    fn stale_sliced_build_leaves_store() {
        let store = gio::ListStore::new::<IdentityObject>();
        build_member_list(&store, many(3));
        let before = names_of(&store);
        glib::MainContext::default().block_on(build_member_list_sliced(
            &store,
            many(2500),
            MemberOrder::Role,
            || false,
        ));
        assert_eq!(names_of(&store), before);
    }

    // Timing probe for building the member list of a large room on the GTK thread. Run it with
    // `cargo nextest run --run-ignored only -E 'test(/fifty_thousand/)' --no-capture`, adding
    // `--release` for a true figure.
    #[test]
    #[ignore = "timing probe"]
    fn fifty_thousand_members_measured() {
        let members: Vec<MemberInfo> = (0..50_000)
            .map(|n| {
                let user = OwnedUserId::try_from(format!("@u{n}:localhost")).expect("an id");
                info(
                    user,
                    Some(&format!("Person {n}")),
                    if n % 97 == 0 { 50 } else { 0 },
                )
            })
            .collect();
        let accounts: Vec<crate::identity::Account> = members
            .iter()
            .map(|info| crate::identity::Account {
                user_id: info.user_id.to_string(),
                display_name: info.display_name.clone(),
                power_level: info.power_level,
            })
            .collect();
        let index = std::time::Instant::now();
        let identities = crate::identity::index::identities_for(&accounts);
        eprintln!("50k members: identities_for {:?}", index.elapsed());
        drop(identities);
        let store = gio::ListStore::new::<IdentityObject>();
        let first = std::time::Instant::now();
        build_member_list(&store, members.clone());
        let first = first.elapsed();
        let again = std::time::Instant::now();
        build_member_list(&store, members);
        let again = again.elapsed();
        eprintln!("50k members: first build {first:?}, reload with no change {again:?}");
        let sliced = gio::ListStore::new::<IdentityObject>();
        let fresh: Vec<MemberInfo> = (0..50_000)
            .map(|n| {
                let user = OwnedUserId::try_from(format!("@u{n}:localhost")).expect("an id");
                info(user, Some(&format!("Person {n}")), 0)
            })
            .collect();
        let longest = std::cell::Cell::new(std::time::Duration::ZERO);
        let mark = std::cell::Cell::new(std::time::Instant::now());
        glib::MainContext::default().block_on(build_member_list_sliced(
            &sliced,
            fresh,
            MemberOrder::Role,
            || {
                longest.set(longest.get().max(mark.get().elapsed()));
                mark.set(std::time::Instant::now());
                true
            },
        ));
        let last = mark.get().elapsed();
        eprintln!(
            "50k members: longest slice {:?}, last slice and splice {last:?}",
            longest.get()
        );
        assert_eq!(store.n_items(), 50_000);
    }
}
