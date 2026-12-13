//! One running lookup per key, shared by every caller for a while. GTK thread only. Each cache is a
//! [`LocalScoped`] store and drops its lookups at the end of a session.

use std::collections::HashMap;
use std::hash::Hash;
use std::thread::LocalKey;
use std::time::{Duration, Instant};

use futures_util::future::{FutureExt, LocalBoxFuture, Shared};

use crate::support::session_scope::{LocalScoped, LocalScopedKey};

pub(crate) type Lookup<V> = Shared<LocalBoxFuture<'static, V>>;

pub(crate) struct SharedCache<K, V: Clone> {
    fresh_for: Duration,
    // How long an answer that isn't kept is still served. `None` drops it at once.
    miss_for: Option<Duration>,
    // When each lookup started, how long it stays, and the lookup itself.
    entries: HashMap<K, (Instant, Duration, Lookup<V>)>,
}

impl<K: Hash + Eq + Clone + 'static, V: Clone + 'static> SharedCache<K, V> {
    pub(crate) fn new(fresh_for: Duration) -> Self {
        Self {
            fresh_for,
            miss_for: None,
            entries: HashMap::new(),
        }
    }

    /// Keeps an unkept answer for `miss_for`. A flood of callers after a failure then doesn't
    /// ask again at once.
    pub(crate) fn with_miss_for(mut self, miss_for: Duration) -> Self {
        self.miss_for = Some(miss_for);
        self
    }

    /// The lookup of `key`: a fresh one that runs or ran, else the future of `start`.
    /// An answer for which `keep` is false leaves the cache.
    pub(crate) fn start(
        cell: &'static LocalKey<LocalScoped<Self>>,
        key: K,
        keep: fn(&V) -> bool,
        start: impl FnOnce() -> LocalBoxFuture<'static, V>,
    ) -> Lookup<V> {
        cell.with_borrow_mut(|cache| {
            let fresh_for = cache.fresh_for;
            cache
                .entries
                .retain(|_, (at, life, _)| at.elapsed() < *life);
            if let Some((_, _, lookup)) = cache.entries.get(&key) {
                return lookup.clone();
            }
            let born = Instant::now();
            let own_key = key.clone();
            let running = start();
            let lookup = async move {
                let value = running.await;
                if !keep(&value) {
                    cell.with_borrow_mut(|cache| cache.settle_miss(&own_key, born));
                }
                value
            }
            .boxed_local()
            .shared();
            cache.entries.insert(key, (born, fresh_for, lookup.clone()));
            lookup
        })
    }

    pub(crate) fn forget(&mut self, key: &K) {
        self.entries.remove(key);
    }

    // Settles the entry of `key` made at `born` after an unkept answer. It stays for the miss
    // time, else it goes. A newer lookup of the same key may have replaced it after it expired.
    fn settle_miss(&mut self, key: &K, born: Instant) {
        let miss_for = self.miss_for;
        let Some((_, life, _)) = self.entries.get_mut(key).filter(|(at, _, _)| *at == born) else {
            return;
        };
        match miss_for {
            // The miss time counts from the answer, not from the start.
            Some(miss_for) => *life = born.elapsed().saturating_add(miss_for),
            None => {
                self.entries.remove(key);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    #[cfg(test)]
    pub(crate) fn put(&mut self, key: K, lookup: Lookup<V>) {
        self.entries
            .insert(key, (Instant::now(), self.fresh_for, lookup));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use futures_util::future::FutureExt;

    use super::SharedCache;
    use crate::support::session_scope::{LocalScoped, LocalScopedKey};

    thread_local! {
        static CACHE: LocalScoped<SharedCache<u32, Option<u32>>> =
            const { LocalScoped::new(|| SharedCache::new(Duration::from_secs(30))) };
        static STALE: LocalScoped<SharedCache<u32, Option<u32>>> =
            const { LocalScoped::new(|| SharedCache::new(Duration::ZERO)) };
        static MISSES: LocalScoped<SharedCache<u32, Option<u32>>> = const {
            LocalScoped::new(|| {
                SharedCache::new(Duration::from_secs(30)).with_miss_for(Duration::from_millis(400))
            })
        };
        static STARTS: Cell<u32> = const { Cell::new(0) };
    }

    fn lookup(
        cell: &'static std::thread::LocalKey<LocalScoped<SharedCache<u32, Option<u32>>>>,
        key: u32,
        answer: Option<u32>,
    ) -> super::Lookup<Option<u32>> {
        SharedCache::start(cell, key, Option::is_some, move || {
            STARTS.with(|starts| starts.set(starts.get() + 1));
            async move { answer }.boxed_local()
        })
    }

    #[test]
    fn one_key_runs_one_lookup() {
        let first = lookup(&CACHE, 1, Some(7));
        let second = lookup(&CACHE, 1, Some(8));
        assert!(first.ptr_eq(&second));
        assert_eq!(glib::MainContext::default().block_on(first), Some(7));
        assert!(CACHE.with_borrow(|cache| cache.contains(&1)));
        assert!(!lookup(&CACHE, 2, Some(1)).ptr_eq(&second));
    }

    #[test]
    fn answer_not_kept_goes() {
        let before = STARTS.with(Cell::get);
        assert_eq!(
            glib::MainContext::default().block_on(lookup(&CACHE, 3, None)),
            None
        );
        assert!(!CACHE.with_borrow(|cache| cache.contains(&3)));
        drop(lookup(&CACHE, 3, None));
        assert_eq!(STARTS.with(Cell::get), before + 2);
    }

    #[test]
    fn old_miss_leaves_newer_entry() {
        let old = lookup(&CACHE, 4, None);
        let newer = lookup(&CACHE, 5, Some(1));
        CACHE.with_borrow_mut(|cache| cache.put(4, newer));
        assert_eq!(glib::MainContext::default().block_on(old), None);
        assert!(CACHE.with_borrow(|cache| cache.contains(&4)));
    }

    #[test]
    fn old_lookup_is_not_shared() {
        let first = lookup(&STALE, 1, Some(1));
        std::thread::sleep(Duration::from_millis(2));
        assert!(!first.ptr_eq(&lookup(&STALE, 1, Some(1))));
    }

    #[test]
    fn forget_drops_lookup() {
        drop(lookup(&CACHE, 6, Some(1)));
        CACHE.with_borrow_mut(|cache| cache.forget(&6));
        assert!(!CACHE.with_borrow(|cache| cache.contains(&6)));
    }

    #[test]
    fn miss_not_refetched_within_ttl() {
        let before = STARTS.with(Cell::get);
        let block = |lookup| glib::MainContext::default().block_on(lookup);
        assert_eq!(block(lookup(&MISSES, 7, None)), None);
        assert_eq!(block(lookup(&MISSES, 7, Some(1))), None, "miss is cached");
        assert_eq!(STARTS.with(Cell::get), before + 1);
        std::thread::sleep(Duration::from_millis(450));
        assert_eq!(
            block(lookup(&MISSES, 7, Some(1))),
            Some(1),
            "then it asks again"
        );
    }

    // A lookup in flight that misses after the session ends must not reach a lookup
    // of the next session.
    #[test]
    fn session_end_drops_lookups() {
        let old = lookup(&MISSES, 8, None);
        crate::support::session_scope::end();
        assert!(!MISSES.with_borrow(|cache| cache.contains(&8)));
        let newer = lookup(&MISSES, 8, Some(2));
        assert_eq!(glib::MainContext::default().block_on(old), None);
        assert!(
            MISSES.with_borrow(|cache| cache.contains(&8)),
            "the new lookup stays"
        );
        assert_eq!(glib::MainContext::default().block_on(newer), Some(2));
    }
}
