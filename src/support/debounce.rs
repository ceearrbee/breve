//! Coalesces bursts of calls into one deferred run on the main loop. One sync tick can fire
//! `items_changed` once per room, and an O(rooms) handler must not run per diff.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

/// Wraps `f` so a burst of calls runs it once, `ms` milliseconds after the first
/// call. A call after the run schedules a new one. Main context only.
pub(crate) fn coalesce(ms: u64, f: impl Fn() + 'static) -> impl Fn() + 'static {
    let pending = Rc::new(Cell::new(false));
    let f = Rc::new(f);
    move || {
        if pending.replace(true) {
            return;
        }
        let pending = Rc::clone(&pending);
        let f = Rc::clone(&f);
        glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            pending.set(false);
            f();
        });
    }
}

/// Runs `f` `ms` ms after the last call of a burst. Drags need it: `Gtk.Paned` reports
/// every motion event, and the quiet after them is the release. Main context only.
pub(crate) fn settle(ms: u64, f: impl Fn() + 'static) -> impl Fn() + 'static {
    let generation = Rc::new(crate::support::generation::Generation::default());
    let f = Rc::new(f);
    move || {
        let current = generation.bump();
        let generation = Rc::clone(&generation);
        let f = Rc::clone(&f);
        glib::timeout_add_local_once(Duration::from_millis(ms), move || {
            // A later call already put the run off again.
            if generation.is_current(current) {
                f();
            }
        });
    }
}

thread_local! {
    static KEPT: RefCell<Vec<Weak<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
}

fn keep(run: &Rc<dyn Fn()>) {
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        kept.retain(|run| run.strong_count() > 0);
        kept.push(Rc::downgrade(run));
    });
}

fn kept<T: Fn() + 'static>(
    f: impl Fn() + 'static,
    timer: impl FnOnce(Box<dyn Fn()>) -> T + 'static,
) -> impl Fn() + 'static {
    let waiting = Rc::new(Cell::new(false));
    let run: Rc<dyn Fn()> = {
        let waiting = Rc::clone(&waiting);
        Rc::new(move || {
            if waiting.replace(false) {
                f();
            }
        })
    };
    keep(&run);
    let debounced = timer(Box::new({
        let run = Rc::clone(&run);
        move || run()
    }));
    move || {
        waiting.set(true);
        debounced();
    }
}

/// [`settle`] for a save. [`flush_kept`] runs a pending save at quit, and the timer then
/// does nothing.
pub(crate) fn settle_kept(ms: u64, f: impl Fn() + 'static) -> impl Fn() + 'static {
    kept(f, move |run| settle(ms, run))
}

/// [`coalesce`] for a save, like [`settle_kept`].
pub(crate) fn coalesce_kept(ms: u64, f: impl Fn() + 'static) -> impl Fn() + 'static {
    kept(f, move |run| coalesce(ms, run))
}

/// Runs each pending kept save at quit, when the main loop stops and its timer
/// never fires.
pub(crate) fn flush_kept() {
    let runs: Vec<Rc<dyn Fn()>> =
        KEPT.with(|kept| kept.borrow().iter().filter_map(Weak::upgrade).collect());
    for run in runs {
        run();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump_until(ctx: &glib::MainContext, done: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "main loop timed out");
            ctx.iteration(true);
        }
    }

    #[test]
    fn burst_runs_once() {
        let ctx = glib::MainContext::default();
        let _guard = ctx.acquire().expect("own the main context");
        let runs = Rc::new(Cell::new(0u32));
        let counted = {
            let runs = Rc::clone(&runs);
            coalesce(10, move || runs.set(runs.get() + 1))
        };
        for _ in 0..25 {
            counted();
        }
        pump_until(&ctx, || runs.get() > 0);
        assert_eq!(runs.get(), 1);
    }

    #[test]
    fn settle_waits_for_quiet() {
        let ctx = glib::MainContext::default();
        let _guard = ctx.acquire().expect("own the main context");
        let runs = Rc::new(Cell::new(0u32));
        let counted = {
            let runs = Rc::clone(&runs);
            settle(10, move || runs.set(runs.get() + 1))
        };
        for _ in 0..25 {
            counted();
        }
        assert_eq!(runs.get(), 0, "ran during burst");
        pump_until(&ctx, || runs.get() > 0);
        assert_eq!(runs.get(), 1);
        counted();
        pump_until(&ctx, || runs.get() == 2);
    }

    #[test]
    fn call_after_run_schedules_again() {
        let ctx = glib::MainContext::default();
        let _guard = ctx.acquire().expect("own the main context");
        let runs = Rc::new(Cell::new(0u32));
        let counted = {
            let runs = Rc::clone(&runs);
            coalesce(10, move || runs.set(runs.get() + 1))
        };
        counted();
        pump_until(&ctx, || runs.get() == 1);
        counted();
        counted();
        pump_until(&ctx, || runs.get() == 2);
        assert_eq!(runs.get(), 2);
    }

    #[test]
    fn kept_save_runs_at_quit() {
        let ctx = glib::MainContext::default();
        let _guard = ctx.acquire().expect("own the main context");
        let runs = Rc::new(Cell::new(0u32));
        let save = {
            let runs = Rc::clone(&runs);
            settle_kept(60_000, move || runs.set(runs.get() + 1))
        };
        save();
        save();
        flush_kept();
        assert_eq!(runs.get(), 1, "quit flushes pending");
        flush_kept();
        assert_eq!(runs.get(), 1, "second flush empty");
    }

    #[test]
    fn idle_save_skips_quit_run() {
        let ctx = glib::MainContext::default();
        let _guard = ctx.acquire().expect("own the main context");
        let runs = Rc::new(Cell::new(0u32));
        let _save = {
            let runs = Rc::clone(&runs);
            coalesce_kept(60_000, move || runs.set(runs.get() + 1))
        };
        flush_kept();
        assert_eq!(runs.get(), 0);
    }

    #[test]
    fn flushed_save_not_rerun() {
        let ctx = glib::MainContext::default();
        let _guard = ctx.acquire().expect("own the main context");
        let runs = Rc::new(Cell::new(0u32));
        let settled = {
            let runs = Rc::clone(&runs);
            settle_kept(10, move || runs.set(runs.get() + 1))
        };
        let coalesced = {
            let runs = Rc::clone(&runs);
            coalesce_kept(10, move || runs.set(runs.get() + 10))
        };
        settled();
        coalesced();
        flush_kept();
        assert_eq!(runs.get(), 11);
        let ticks = Rc::new(Cell::new(false));
        glib::timeout_add_local_once(Duration::from_millis(60), {
            let ticks = Rc::clone(&ticks);
            move || ticks.set(true)
        });
        pump_until(&ctx, || ticks.get());
        assert_eq!(runs.get(), 11);
    }
}
