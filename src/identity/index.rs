//! Per-room table of identity key and mark per account. Lookups are synchronous and work with the
//! member list closed.

use matrix_sdk::Room;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use super::{group_accounts, Account, Identity};
use crate::matrix::MemberInfo;

#[derive(Default)]
struct RoomIndex {
    key_of: HashMap<String, String>,
    // Unique in the room (see [`super::room_marks`]).
    mark_of: HashMap<String, String>,
}

thread_local! {
    static ROOMS: RefCell<HashMap<String, RoomIndex>> = RefCell::new(HashMap::new());
    // Rooms with a member load in flight, so two openers make one request.
    static LOADING: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    // Bumped when an answer changes, and drawing caches key on it.
    static GENERATION: crate::support::generation::Generation = const { crate::support::generation::Generation::new() };
    // Sign-out count, so a member load that began before a sign-out is dropped.
    static ACCOUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn is_loading(room_id: &str) -> bool {
    LOADING.with(|loading| loading.borrow().contains(room_id))
}

fn account() -> u64 {
    ACCOUNT.with(std::cell::Cell::get)
}

pub(crate) fn generation() -> u64 {
    GENERATION.with(crate::support::generation::Generation::current)
}

fn bump() {
    GENERATION.with(crate::support::generation::Generation::bump);
}

/// Returns the key that surfaces color and group by, and the account's mark. An unknown account
/// gives its bare ID and no mark. Called once per timeline row, so it builds no list.
pub(crate) fn resolve(room_id: &str, user_id: &str) -> (String, String) {
    ROOMS.with(|rooms| {
        let rooms = rooms.borrow();
        let held = rooms
            .get(room_id)
            .and_then(|index| Some((index, index.key_of.get(user_id)?)));
        let Some((index, key)) = held else {
            return (user_id.to_owned(), String::new());
        };
        let mark = index.mark_of.get(user_id).cloned().unwrap_or_default();
        (key.clone(), mark)
    })
}

/// Fills the index from a member snapshot the caller already holds, and notifies windows. Skipped
/// when nothing can group.
pub(crate) fn adopt_members(room_id: &str, members: &[MemberInfo]) {
    if super::store::is_inert() {
        return;
    }
    let accounts: Vec<Account> = members
        .iter()
        .map(|member| Account {
            user_id: member.user_id.to_string(),
            display_name: member.display_name.clone(),
            power_level: member.power_level,
        })
        .collect();
    adopt(room_id, &accounts);
}

fn adopt(room_id: &str, accounts: &[Account]) {
    let index = index_of(identities_for(accounts));
    // Only emit on a change: the member list reloads on this signal and calls back here.
    let moved = ROOMS.with(|rooms| {
        let mut rooms = rooms.borrow_mut();
        let moved = rooms
            .get(room_id)
            .is_none_or(|held| held.key_of != index.key_of);
        rooms.insert(room_id.to_owned(), index);
        moved
    });
    if moved {
        bump();
        crate::application::emit(crate::application::Signal::Identities);
    }
}

fn index_of(identities: Vec<Identity>) -> RoomIndex {
    let mut index = RoomIndex::default();
    let mut groups = Vec::with_capacity(identities.len());
    for identity in identities {
        for user_id in &identity.accounts {
            index.key_of.insert(user_id.clone(), identity.key.clone());
        }
        groups.push(identity.accounts);
    }
    index.mark_of = super::room_marks(&groups);
    index
}

pub(crate) fn identities_for(accounts: &[Account]) -> Vec<Identity> {
    group_accounts(
        accounts,
        &super::store::manual_groups(),
        &super::store::kept_apart(),
        crate::settings::GROUP_ACCOUNTS_BY_NAME.get(),
    )
}

/// Loads the room's members on the first call, unless nothing can group. Failure keeps bare IDs.
pub(crate) fn ensure_room(room: &Room) {
    if super::store::is_inert() {
        return;
    }
    let room_id = room.room_id().to_string();
    let held = ROOMS.with(|rooms| rooms.borrow().contains_key(&room_id));
    if held {
        return;
    }
    let fresh = LOADING.with(|loading| loading.borrow_mut().insert(room_id.clone()));
    if !fresh {
        return;
    }

    let sdk_room = room.clone();
    let started = account();
    glib::spawn_future_local(async move {
        let members = crate::support::runtime::spawn_tokio_try(async move {
            crate::matrix::load_members(&sdk_room, crate::matrix::MembersShown::Joined).await
        })
        .await;
        if account() != started {
            return;
        }
        LOADING.with(|loading| loading.borrow_mut().remove(&room_id));
        match members {
            Ok(members) => adopt_members(&room_id, &members),
            // Retried on the next read. The error holds no user data.
            Err(error) => tracing::debug!(%error, "failed to load room members"),
        }
    });
}

/// Drops every room's answer. Call it when a link, a keep-apart choice or the rule changes.
pub(crate) fn invalidate() {
    ROOMS.with(|rooms| rooms.borrow_mut().clear());
    bump();
    crate::application::emit(crate::application::Signal::Identities);
}

/// Sign-out. The next account must not see this one's identities.
pub(crate) fn forget_all() {
    ACCOUNT.with(|account| account.set(account.get().wrapping_add(1)));
    ROOMS.with(|rooms| rooms.borrow_mut().clear());
    LOADING.with(|loading| loading.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(user_id: &str, display_name: Option<&str>) -> Account {
        Account {
            user_id: user_id.to_owned(),
            display_name: display_name.map(ToOwned::to_owned),
            power_level: 0,
        }
    }

    // Fills a room without an application, which `adopt_members` needs for its signal.
    fn fill(room_id: &str, accounts: &[Account]) {
        let index = index_of(group_accounts(accounts, &[], &[], true));
        ROOMS.with(|rooms| rooms.borrow_mut().insert(room_id.to_owned(), index));
    }

    #[test]
    fn empty_room_names_accounts_alone() {
        assert_eq!(
            resolve("!room:example.org", "@alice:example.org"),
            ("@alice:example.org".to_owned(), String::new())
        );
    }

    #[test]
    fn filled_room_resolves_each_account() {
        let room = "!room:example.org";
        fill(
            room,
            &[
                acc("@alice:matrix.org", Some("Alice")),
                acc("@alice:example.org", Some("Alice")),
            ],
        );

        let (key, mark) = resolve(room, "@alice:matrix.org");
        assert_eq!(key, "@alice:example.org");
        assert_eq!(mark, "matrix.org", "the server tells the two apart");
        assert_eq!(resolve(room, "@alice:example.org").0, "@alice:example.org");

        assert_eq!(
            resolve(room, "@bob:example.org"),
            ("@bob:example.org".to_owned(), String::new())
        );

        ROOMS.with(|rooms| rooms.borrow_mut().remove(room));
    }

    #[test]
    fn single_account_has_no_mark() {
        let room = "!room:example.org";
        fill(
            room,
            &[
                acc("@alice:example.org", Some("Alice")),
                acc("@bob:example.org", Some("Bob")),
            ],
        );
        assert_eq!(
            resolve(room, "@alice:example.org"),
            ("@alice:example.org".to_owned(), String::new())
        );
        ROOMS.with(|rooms| rooms.borrow_mut().remove(room));
    }

    #[test]
    fn forgetting_drops_every_room() {
        fill(
            "!room:example.org",
            &[acc("@alice:example.org", Some("Alice"))],
        );
        forget_all();
        assert_eq!(
            resolve("!room:example.org", "@alice:example.org").0,
            "@alice:example.org"
        );
    }

    #[test]
    fn failed_load_retries_next_read() {
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        crate::identity::store::go_live();
        let (server, room) = crate::test_support::mock_room_on_worker();
        let mount = Mock::given(method("GET"))
                .and(path_regex(r"/rooms/.*/members"))
                // A refusal the SDK doesn't retry with backoff.
                .respond_with(ResponseTemplate::new(403).set_body_json(
                    serde_json::json!({"errcode": "M_FORBIDDEN", "error": "no"}),
                ));
        // Keep the server alive for the whole test, as dropping it stops it.
        let _server = crate::support::runtime::block_on_worker(async move {
            mount.mount(server.server()).await;
            server
        });
        let id = room.room_id().as_str().to_owned();
        ensure_room(&room);
        assert!(is_loading(&id));
        assert!(
            crate::test_support::pump_until(|| !is_loading(&id)),
            "the load ended"
        );
        assert!(ROOMS.with(|rooms| !rooms.borrow().contains_key(&id)));
        ensure_room(&room);
        assert!(is_loading(&id), "the next read asks again");
    }
}
