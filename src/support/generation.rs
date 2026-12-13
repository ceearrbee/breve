//! Stamps for async work: bump on start, compare when the result returns.

use std::cell::Cell;

#[derive(Debug, Default)]
pub(crate) struct Generation(Cell<u64>);

impl Generation {
    pub(crate) const fn new() -> Self {
        Self(Cell::new(0))
    }

    /// Starts new work and returns its stamp. Work with an older stamp is stale.
    pub(crate) fn bump(&self) -> u64 {
        let next = self.0.get().wrapping_add(1);
        self.0.set(next);
        next
    }

    pub(crate) fn current(&self) -> u64 {
        self.0.get()
    }

    pub(crate) fn is_current(&self, stamp: u64) -> bool {
        self.0.get() == stamp
    }
}

/// A [`Generation`] that any thread can bump, for a static that a worker reads.
#[derive(Debug, Default)]
pub(crate) struct SharedGeneration(std::sync::atomic::AtomicU64);

impl SharedGeneration {
    pub(crate) const fn new() -> Self {
        Self(std::sync::atomic::AtomicU64::new(0))
    }

    pub(crate) fn bump(&self) -> u64 {
        self.0
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            .wrapping_add(1)
    }

    pub(crate) fn current(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn is_current(&self, stamp: u64) -> bool {
        self.current() == stamp
    }
}

thread_local! {
    // Stamp of the latest open the user asked for (hit, row, jump, link, notification, switcher
    // pick or join click). Tabs and the application share it.
    static OPENS: Generation = Generation::default();
}

/// Starts an open that moves the room view and returns its stamp. Older opens become stale.
pub(crate) fn start_open() -> u64 {
    OPENS.with(Generation::bump)
}

pub(crate) fn is_latest_open(stamp: u64) -> bool {
    OPENS.with(|opens| opens.is_current(stamp))
}

/// Stamp of the latest open. Work that an open starts without a click of its own (a walk)
/// takes it, and a later open retires it.
pub(crate) fn latest_open() -> u64 {
    OPENS.with(Generation::current)
}

thread_local! {
    static OPEN_SELECTS: Cell<u32> = const { Cell::new(0) };
}

/// Runs `select`, a tab selection made by an open. A switch inside it retires no stamp.
pub(crate) fn select_for_open<T>(select: impl FnOnce() -> T) -> T {
    let _hold = hold_selects();
    select()
}

/// While held, a tab switch starts no stamp. A tab move that GTK finishes after the call
/// (such as a drop) keeps the hold until the next idle.
#[must_use = "the hold ends when it drops"]
pub(crate) struct SelectHold(());

impl Drop for SelectHold {
    fn drop(&mut self) {
        OPEN_SELECTS.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

pub(crate) fn hold_selects() -> SelectHold {
    OPEN_SELECTS.with(|depth| depth.set(depth.get() + 1));
    SelectHold(())
}

/// A tab strip's selection changed. A user switch to a tab (click, key or close) starts a new
/// stamp. A switch inside [`select_for_open`] or a [`SelectHold`], or to no tab, starts none.
/// Returns whether one started.
pub(crate) fn tab_switched(selected: bool) -> bool {
    if !selected || OPEN_SELECTS.with(Cell::get) > 0 {
        return false;
    }
    start_open();
    true
}

/// A drag to another strip selects a tab in the strip it leaves mid-transfer. That isn't a user
/// switch.
pub(crate) fn switch_counts(selected: bool, transferring: bool) -> bool {
    selected && !transferring
}

#[cfg(test)]
mod tests {
    use super::{Generation, SharedGeneration};

    #[test]
    fn shared_bump_retires_older_stamp() {
        static SHARED: SharedGeneration = SharedGeneration::new();
        let first = SHARED.bump();
        assert!(SHARED.is_current(first));
        let second = std::thread::spawn(|| SHARED.bump())
            .join()
            .expect("the thread");
        assert!(!SHARED.is_current(first));
        assert!(SHARED.is_current(second));
        assert_eq!(SHARED.current(), second);
    }

    #[test]
    fn bump_retires_older_stamps() {
        let generation = Generation::default();
        let first = generation.bump();
        assert!(generation.is_current(first));
        let second = generation.bump();
        assert!(!generation.is_current(first));
        assert!(generation.is_current(second));
        assert_eq!(generation.current(), second);
    }

    #[test]
    fn each_open_shares_one_stamp() {
        let of_a_tab = super::start_open();
        assert!(super::is_latest_open(of_a_tab));
        let of_the_application = super::start_open();
        assert!(!super::is_latest_open(of_a_tab));
        assert!(super::is_latest_open(of_the_application));
    }

    #[test]
    fn latest_stamp_is_last_open() {
        let stamp = super::start_open();
        assert_eq!(super::latest_open(), stamp);
        assert!(super::is_latest_open(super::latest_open()));
    }

    #[test]
    fn nested_switch_starts_no_open() {
        let before = super::start_open();
        assert!(super::tab_switched(true));
        assert!(!super::is_latest_open(before));

        let open = super::start_open();
        let started = super::select_for_open(|| {
            super::select_for_open(|| super::tab_switched(true)) || super::tab_switched(true)
        });
        assert!(!started, "nested select starts none");
        assert!(super::is_latest_open(open));
        assert!(super::tab_switched(true), "depth back to 0");
        assert!(!super::is_latest_open(open));
    }

    #[test]
    fn hold_defers_tab_switch() {
        let open = super::start_open();
        let hold = super::hold_selects();
        assert!(!super::tab_switched(true));
        assert!(super::is_latest_open(open));
        drop(hold);
        assert!(super::tab_switched(true), "hold released");
        assert!(!super::is_latest_open(open));
    }

    #[test]
    fn no_tab_switch_leaves_open_current() {
        let open = super::start_open();
        assert!(!super::tab_switched(false));
        assert!(super::is_latest_open(open));
    }

    #[test]
    fn transfer_selection_not_open() {
        assert!(super::switch_counts(true, false));
        assert!(!super::switch_counts(true, true), "drag keeps the open");
        assert!(!super::switch_counts(false, false));
        assert!(!super::switch_counts(false, true));
        let open = super::start_open();
        assert!(!super::tab_switched(super::switch_counts(true, true)));
        assert!(super::is_latest_open(open));
    }
}
