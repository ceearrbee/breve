//! Stores that live as long as one session. A store lists itself on first use and [`end`] resets
//! every listed store to its first value. No cache survives sign-out.

use crate::support::generation::SharedGeneration;
use std::cell::{Cell, Ref, RefCell};
use std::sync::{Mutex, MutexGuard, Once, OnceLock};
use std::thread::LocalKey;

trait Reset: Sync {
    fn reset(&self);
}

trait LocalReset {
    fn reset(&'static self);
}

static SHARED: Mutex<Vec<&'static dyn Reset>> = Mutex::new(Vec::new());

static GENERATION: SharedGeneration = SharedGeneration::new();

/// Generation of the current session. A task keeps it so a late write after [`end`] is dropped.
pub(crate) fn generation() -> u64 {
    GENERATION.current()
}

thread_local! {
    static LOCAL: RefCell<Vec<&'static dyn LocalReset>> = const { RefCell::new(Vec::new()) };
}

/// Starts a new generation at session start without a reset. A task that began between two
/// sessions writes nothing into the next one.
pub(crate) fn advance() {
    GENERATION.bump();
}

/// Resets every [`Scoped`] store and every [`LocalScoped`] store of this thread to its first
/// value. Call on the GTK thread.
pub(crate) fn end() {
    // Bump before each reset. A writer that holds a store lock sees the new generation after
    // its unlock, and the reset then empties what it wrote.
    GENERATION.bump();
    // A copy keeps any store lock from waiting on the list while a reset runs.
    let shared: Vec<&'static dyn Reset> = crate::support::locks::lock(&SHARED).clone();
    for store in shared {
        store.reset();
    }
    let local: Vec<&'static dyn LocalReset> = LOCAL.with(|list| list.borrow().clone());
    for store in local {
        store.reset();
    }
}

pub(crate) struct Scoped<T: Send + 'static> {
    first: fn() -> T,
    value: OnceLock<Mutex<T>>,
    listed: Once,
}

impl<T: Send + 'static> Scoped<T> {
    /// Holds `first()` at first use and after each [`end`].
    pub(crate) const fn new(first: fn() -> T) -> Self {
        Self {
            first,
            value: OnceLock::new(),
            listed: Once::new(),
        }
    }

    /// Locks the value, which a panic of another holder doesn't poison.
    pub(crate) fn lock(&'static self) -> MutexGuard<'static, T> {
        self.listed
            .call_once(|| crate::support::locks::lock(&SHARED).push(self));
        crate::support::locks::lock(self.value.get_or_init(|| Mutex::new((self.first)())))
    }

    /// Locks the value for a write by the session of `generation`; `None` once it has ended.
    pub(crate) fn lock_in(&'static self, generation: u64) -> Option<MutexGuard<'static, T>> {
        let guard = self.lock();
        // Checked under the lock: a reset waits for this guard.
        (self::generation() == generation).then_some(guard)
    }
}

impl<T: Send + 'static> Reset for Scoped<T> {
    fn reset(&self) {
        let Some(value) = self.value.get() else {
            return;
        };
        let fresh = (self.first)();
        // The old value drops after the unlock, and its drop takes no lock of ours.
        let old = std::mem::replace(&mut *crate::support::locks::lock(value), fresh);
        drop(old);
    }
}

/// A store of one session on one thread. Declare it in `thread_local!` and read it
/// through [`LocalScopedKey`].
pub(crate) struct LocalScoped<T: 'static> {
    first: fn() -> T,
    value: RefCell<Option<T>>,
    listed: Cell<bool>,
}

impl<T: 'static> LocalScoped<T> {
    /// Holds `first()` at first use and after each [`end`].
    pub(crate) const fn new(first: fn() -> T) -> Self {
        Self {
            first,
            value: RefCell::new(None),
            listed: Cell::new(false),
        }
    }
}

/// Reads of a [`LocalScoped`] store. A read adds the store to the thread's list, and no read skips
/// it. Reads can nest, but a write inside a read, or a read inside a write, panics on the
/// `RefCell` borrow.
pub(crate) trait LocalScopedKey<T: 'static> {
    fn with_borrow<R>(&'static self, f: impl FnOnce(&T) -> R) -> R;
    fn with_borrow_mut<R>(&'static self, f: impl FnOnce(&mut T) -> R) -> R;
    /// Runs `f` on the value for a write by the session of `generation`. After that
    /// session has ended, it returns `None` and doesn't call `f`.
    fn with_borrow_mut_in<R>(
        &'static self,
        generation: u64,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        (self::generation() == generation).then(|| self.with_borrow_mut(f))
    }
}

impl<T: 'static> LocalScopedKey<T> for LocalKey<LocalScoped<T>> {
    #[expect(clippy::expect_used, reason = "build invariant")]
    fn with_borrow<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        self.with(|store| {
            list(self, store);
            if store.value.borrow().is_none() {
                store.value.replace(Some((store.first)()));
            }
            let value = Ref::map(store.value.borrow(), |value| {
                value.as_ref().expect("filled above")
            });
            f(&value)
        })
    }

    fn with_borrow_mut<R>(&'static self, f: impl FnOnce(&mut T) -> R) -> R {
        self.with(|store| {
            list(self, store);
            let mut value = store.value.borrow_mut();
            f(value.get_or_insert_with(store.first))
        })
    }
}

fn list<T: 'static>(key: &'static LocalKey<LocalScoped<T>>, store: &LocalScoped<T>) {
    if !store.listed.replace(true) {
        LOCAL.with(|list| list.borrow_mut().push(key));
    }
}

impl<T: 'static> LocalReset for LocalKey<LocalScoped<T>> {
    fn reset(&'static self) {
        // A value that a read still holds stays, and the log says so. A panic here would
        // stop the teardown with the rest of the stores still full.
        let old = self.with(|store| {
            let Ok(mut value) = store.value.try_borrow_mut() else {
                tracing::error!("session store in use during reset");
                return None;
            };
            value.take()
        });
        drop(old);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    static NAMES: Scoped<BTreeSet<String>> = Scoped::new(BTreeSet::new);
    static UNUSED: Scoped<Vec<u8>> = Scoped::new(|| vec![7]);

    thread_local! {
        static ROOMS: LocalScoped<Vec<String>> = const { LocalScoped::new(Vec::new) };
        static START: LocalScoped<u32> = const { LocalScoped::new(|| 3) };
    }

    #[test]
    fn session_end_empties_shared() {
        NAMES.lock().insert("@alice:example.org".to_owned());
        end();
        assert!(NAMES.lock().is_empty());
    }

    #[test]
    fn unused_store_not_on_list() {
        end();
        assert!(UNUSED.value.get().is_none(), "end makes no store");
        assert_eq!(*UNUSED.lock(), [7]);
    }

    #[test]
    fn session_end_empties_thread_store() {
        ROOMS.with_borrow_mut(|rooms| rooms.push("!r:example.org".to_owned()));
        end();
        assert!(ROOMS.with_borrow(Vec::is_empty));
    }

    #[test]
    fn end_restores_initial_value() {
        START.with_borrow_mut(|start| *start = 9);
        end();
        assert_eq!(START.with_borrow(|start| *start), 3);
    }

    #[test]
    fn store_listed_once_across_uses() {
        ROOMS.with_borrow_mut(|rooms| rooms.push("!one:example.org".to_owned()));
        end();
        ROOMS.with_borrow_mut(|rooms| rooms.push("!two:example.org".to_owned()));
        end();
        assert!(ROOMS.with_borrow(Vec::is_empty));
        let listed = LOCAL.with(|list| list.borrow().len());
        assert_eq!(listed, 1, "one entry per store");
    }

    #[test]
    fn end_skips_borrowed_store() {
        ROOMS.with_borrow_mut(|rooms| {
            rooms.push("!held:example.org".to_owned());
            end();
            assert_eq!(rooms.len(), 1);
        });
    }

    #[test]
    fn late_write_leaves_shared_empty() {
        let old = generation();
        end();
        assert!(NAMES.lock_in(old).is_none(), "stale write dropped");
        NAMES
            .lock_in(generation())
            .expect("the current session writes")
            .insert("@new:example.org".to_owned());
        end();
        assert!(NAMES.lock().is_empty());
    }

    #[test]
    fn late_task_write_leaves_empty() {
        let old = generation();
        let task = std::thread::spawn(move || {
            std::thread::park();
            if let Some(mut names) = NAMES.lock_in(old) {
                names.insert("@late:example.org".to_owned());
            }
        });
        end();
        task.thread().unpark();
        task.join().expect("the task runs");
        assert!(NAMES.lock().is_empty(), "no write after end");
    }

    #[test]
    fn late_write_leaves_local_empty() {
        let old = generation();
        end();
        let wrote =
            ROOMS.with_borrow_mut_in(old, |rooms| rooms.push("!late:example.org".to_owned()));
        assert!(wrote.is_none());
        assert!(ROOMS.with_borrow(Vec::is_empty));
        let now = generation();
        assert!(ROOMS.with_borrow_mut_in(now, |rooms| rooms.len()).is_some());
    }

    #[test]
    fn gap_task_writes_nothing() {
        end();
        let gap = generation();
        advance();
        assert!(NAMES.lock_in(gap).is_none(), "next session safe");
        assert!(NAMES.lock().is_empty());
    }

    #[test]
    fn read_nests_in_store() {
        end();
        let outer = ROOMS.with_borrow(|outer| ROOMS.with_borrow(|inner| outer.len() + inner.len()));
        assert_eq!(outer, 0);
    }

    #[test]
    fn first_read_fills_first_value() {
        end();
        assert_eq!(START.with_borrow(|start| *start), 3);
    }

    #[test]
    fn other_thread_fill_emptied() {
        std::thread::spawn(|| NAMES.lock().insert("@bob:example.org".to_owned()))
            .join()
            .expect("the thread runs");
        end();
        assert!(NAMES.lock().is_empty());
    }
}
