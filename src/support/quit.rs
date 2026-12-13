//! Work that a quit waits for. The main loop stops at quit, then runs on briefly
//! so futures started by a close or an edit can finish.

use std::cell::Cell;
use std::marker::PhantomData;
use std::time::Duration;

thread_local! {
    static HELD: Cell<usize> = const { Cell::new(0) };
}

/// Makes a quit wait while it lives. GTK thread only.
#[must_use]
pub(crate) struct Hold(PhantomData<*const ()>);

pub(crate) fn hold() -> Hold {
    HELD.with(|held| held.set(held.get() + 1));
    Hold(PhantomData)
}

impl Drop for Hold {
    fn drop(&mut self) {
        HELD.with(|held| held.set(held.get().saturating_sub(1)));
    }
}

pub(crate) fn held() -> usize {
    HELD.with(Cell::get)
}

// Upper bound on passes over ready sources, so a busy loop can't hold the quit.
const READY_PASSES: usize = 64;

/// Runs `ctx` at quit: first the ready sources (such as saves a close queues on idle),
/// then until no hold lives or `limit` elapses. Returns the holds still alive.
pub(crate) fn drain(ctx: &glib::MainContext, limit: Duration) -> usize {
    for _ in 0..READY_PASSES {
        if !ctx.iteration(false) {
            break;
        }
    }
    let deadline = std::time::Instant::now() + limit;
    while held() > 0 && std::time::Instant::now() < deadline {
        if !ctx.iteration(false) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    held()
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use super::{drain, held, hold};

    #[test]
    fn hold_counts_until_it_drops() {
        let before = held();
        let first = hold();
        let second = hold();
        assert_eq!(held(), before + 2);
        drop(first);
        drop(second);
        assert_eq!(held(), before);
    }

    #[test]
    fn quit_runs_future_awaiting_runtime() {
        let ctx = glib::MainContext::default();
        let _owner = ctx.acquire().expect("own the main context");
        let done = Rc::new(Cell::new(false));
        let hold = hold();
        glib::spawn_future_local({
            let done = Rc::clone(&done);
            async move {
                crate::test_support::on_runtime(async {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                })
                .await;
                done.set(true);
                drop(hold);
            }
        });
        assert_eq!(drain(&ctx, Duration::from_secs(5)), 0);
        assert!(done.get(), "write ran before quit");
    }

    #[test]
    fn quit_runs_ready_sources() {
        let ctx = glib::MainContext::default();
        let _owner = ctx.acquire().expect("own the main context");
        let ran = Rc::new(Cell::new(false));
        glib::idle_add_local_once({
            let ran = Rc::clone(&ran);
            move || ran.set(true)
        });
        drain(&ctx, Duration::ZERO);
        assert!(ran.get(), "saves queued on idle");
    }

    #[test]
    fn quit_stops_waiting_at_limit() {
        let ctx = glib::MainContext::default();
        let _owner = ctx.acquire().expect("own the main context");
        let _stuck = hold();
        let start = Instant::now();
        assert_eq!(drain(&ctx, Duration::from_millis(50)), 1);
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    use std::cell::Cell;
}
