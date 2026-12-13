use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use gtk::prelude::*;
use matrix_sdk::Room;

use crate::matrix::invite_risk::{Asked, Snapshot, Stored};
use crate::support::session_scope::{LocalScoped, LocalScopedKey};
use crate::support::ttl::{Lookup, SharedCache};

const FRESH_FOR: Duration = Duration::from_mins(10);
// Kept short: a ban list bot adds rules during a spam wave.
const SCAN_FRESH_FOR: Duration = Duration::from_mins(1);
const MISS_FOR: Duration = Duration::from_mins(1);

type Cache<V> = LocalScoped<SharedCache<String, Option<V>>>;

thread_local! {
    static SHARED_ROOMS: Cache<usize> = const { LocalScoped::new(|| SharedCache::new(FRESH_FOR).with_miss_for(MISS_FOR)) };
    // Risk computed locally, keyed by invite ID. Makes no request.
    static STORED: Cache<Stored> = const { LocalScoped::new(|| SharedCache::new(FRESH_FOR).with_miss_for(MISS_FOR)) };
    static SNAPSHOT: LocalScoped<SharedCache<(), Option<Arc<Snapshot>>>> = const { LocalScoped::new(|| SharedCache::new(SCAN_FRESH_FOR).with_miss_for(MISS_FOR)) };
    static ASKED: Cache<Asked> = const { LocalScoped::new(|| SharedCache::new(FRESH_FOR).with_miss_for(MISS_FOR)) };
    static SUSPECTS: LocalScoped<HashSet<String>> = const { LocalScoped::new(HashSet::new) };
    // A change to `SUSPECTS` reruns these filters.
    static FILTERS: std::cell::RefCell<Vec<glib::WeakRef<gtk::CustomFilter>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Rooms shared with the inviter; `None` if the homeserver can't say.
pub(crate) fn shared_rooms(invite: &Room) -> Lookup<Option<usize>> {
    let invite = invite.clone();
    SharedCache::start(
        &SHARED_ROOMS,
        invite.room_id().to_string(),
        Option::is_some,
        move || {
            let client = invite.client();
            crate::support::runtime::spawn_tokio(async move {
                let inviter = crate::matrix::inviter_id(&invite).await?;
                match crate::matrix::mutual_rooms(&client, &inviter).await {
                    crate::matrix::MutualRooms::Rooms(rooms) => Some(rooms.len()),
                    crate::matrix::MutualRooms::Unsupported
                    | crate::matrix::MutualRooms::Unknown => None,
                }
            })
            .map(Result::unwrap_or_default)
            .boxed_local()
        },
    )
}

/// Ban list rooms from the moderation settings, as IDs or aliases. Only a cache miss calls it.
pub(crate) type ListsOf = fn(&Room) -> Vec<String>;

// Store scan of the joined rooms, independent of the inviter.
fn snapshot(invite: &Room, lists: ListsOf) -> Lookup<Option<Arc<Snapshot>>> {
    let invite = invite.clone();
    SharedCache::start(&SNAPSHOT, (), Option::is_some, move || {
        let lists = lists(&invite);
        let client = invite.client();
        crate::support::runtime::spawn_tokio(async move {
            Some(Arc::new(
                crate::matrix::invite_risk::snapshot(&client, &lists).await,
            ))
        })
        .map(Result::unwrap_or_default)
        .boxed_local()
    })
}

/// Computed locally with no request. A ban or a rule moves the invite to Possible Spam.
pub(crate) fn stored(invite: &Room, lists: ListsOf) -> Lookup<Option<Stored>> {
    let invite = invite.clone();
    let id = invite.room_id().to_string();
    SharedCache::start(&STORED, id.clone(), Option::is_some, move || {
        let session = crate::support::session_scope::generation();
        let scan = snapshot(&invite, lists);
        async move {
            let scan = scan.await?;
            let stored = crate::support::runtime::spawn_tokio(async move {
                let inviter = crate::matrix::invite_risk::inviter_of(&invite).await?;
                Some(
                    crate::matrix::invite_risk::stored_risk(&invite.client(), &inviter, &scan)
                        .await,
                )
            })
            .await
            .unwrap_or_default();
            // Only a match marks the invite. A later read that misses a ban found by an
            // earlier read doesn't unmark it.
            if stored.as_ref().is_some_and(|stored| stored.risk.folds()) {
                mark_in(session, &id, true);
            }
            stored
        }
        .boxed_local()
    })
}

/// Asks the homeserver, following [`stored`], and adds the shared room count. It makes requests, so
/// only opening the invite calls it. An incomplete answer is cached only for the miss
/// time, and a later open asks again.
pub(crate) fn asked(invite: &Room, lists: ListsOf) -> Lookup<Option<Asked>> {
    let invite = invite.clone();
    let id = invite.room_id().to_string();
    SharedCache::start(&ASKED, id.clone(), complete, move || {
        let session = crate::support::session_scope::generation();
        let stored = stored(&invite, lists);
        let shared = shared_rooms(&invite);
        async move {
            let stored = stored.await?;
            let shared = shared.await;
            let looks = stored.risk_with(shared).looks;
            let mut asked = crate::support::runtime::spawn_tokio(async move {
                let inviter = crate::matrix::invite_risk::inviter_of(&invite).await?;
                Some(
                    crate::matrix::invite_risk::asked_risk(&invite.client(), &inviter, &stored)
                        .await,
                )
            })
            .await
            .unwrap_or_default()?;
            asked.risk.looks = looks;
            if asked.risk.folds() {
                mark_in(session, &id, true);
            }
            Some(asked)
        }
        .boxed_local()
    })
}

// True when every room and list answered.
#[expect(
    clippy::ref_option,
    reason = "the keep test of `SharedCache` takes `&V`"
)]
fn complete(asked: &Option<Asked>) -> bool {
    asked.as_ref().is_some_and(|asked| asked.unanswered == 0)
}

pub(crate) fn is_suspect(room_id: &str) -> bool {
    SUSPECTS.with_borrow(|suspects| suspects.contains(room_id))
}

#[cfg(test)]
pub(crate) fn mark(room_id: &str, suspect: bool) {
    mark_in(
        crate::support::session_scope::generation(),
        room_id,
        suspect,
    );
}

// A lookup that finishes after its session (`generation`) ended marks nothing in the next one.
// A change reruns each split filter.
fn mark_in(generation: u64, room_id: &str, suspect: bool) {
    let changed = SUSPECTS.with_borrow_mut_in(generation, |suspects| {
        if suspect {
            suspects.insert(room_id.to_owned())
        } else {
            suspects.remove(room_id)
        }
    });
    if changed == Some(true) {
        refilter();
    }
}

pub(crate) fn split_filter(suspect: bool) -> gtk::CustomFilter {
    let filter = gtk::CustomFilter::new(move |item| {
        item.downcast_ref::<crate::models::RoomObject>()
            .is_some_and(|room| is_suspect(&room.room_id()) == suspect)
    });
    FILTERS.with(|filters| {
        let mut filters = filters.borrow_mut();
        filters.retain(|weak| weak.upgrade().is_some());
        filters.push(filter.downgrade());
    });
    filter
}

fn refilter() {
    let live: Vec<gtk::CustomFilter> = FILTERS.with(|filters| {
        filters
            .borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    });
    for filter in live {
        filter.changed(gtk::FilterChange::Different);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_rooms_once_per_invite() {
        let asked = std::rc::Rc::new(std::cell::Cell::new(0));
        let lookup = |asked: &std::rc::Rc<std::cell::Cell<u32>>| {
            let asked = asked.clone();
            SharedCache::start(
                &SHARED_ROOMS,
                "!invite:example.org".to_owned(),
                Option::is_some,
                move || {
                    asked.set(asked.get() + 1);
                    async { Some(2) }.boxed_local()
                },
            )
        };
        let block = |lookup| glib::MainContext::default().block_on(lookup);
        assert_eq!(block(lookup(&asked)), Some(2));
        assert_eq!(block(lookup(&asked)), Some(2));
        assert_eq!(asked.get(), 1);
        crate::support::session_scope::end();
        assert_eq!(block(lookup(&asked)), Some(2));
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn suspect_moves_between_two_halves() {
        skip_without_gtk!();
        let store = gtk::gio::ListStore::new::<crate::models::RoomObject>();
        for id in ["!plain:example.org", "!spam-in-test:example.org"] {
            let room: crate::models::RoomObject = glib::Object::new();
            room.set_room_id(id);
            store.append(&room);
        }
        let plain = gtk::FilterListModel::new(Some(store.clone()), Some(split_filter(false)));
        let spam = gtk::FilterListModel::new(Some(store), Some(split_filter(true)));
        assert_eq!((plain.n_items(), spam.n_items()), (2, 0));
        mark("!spam-in-test:example.org", true);
        assert_eq!((plain.n_items(), spam.n_items()), (1, 1));
        mark("!spam-in-test:example.org", false);
        assert_eq!((plain.n_items(), spam.n_items()), (2, 0));
        mark("!spam-in-test:example.org", true);
        crate::support::session_scope::end();
        assert!(!is_suspect("!spam-in-test:example.org"));
    }

    #[test]
    fn only_complete_answers_are_cached() {
        assert!(!complete(&None));
        assert!(complete(&Some(Asked::default())));
        let partial = Asked {
            unanswered: 2,
            ..Asked::default()
        };
        assert!(!complete(&Some(partial)));
    }

    #[test]
    fn late_old_session_marks_nothing() {
        let old = crate::support::session_scope::generation();
        crate::support::session_scope::end();
        mark_in(old, "!late-spam:example.org", true);
        assert!(!is_suspect("!late-spam:example.org"));
    }
}
