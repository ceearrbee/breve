//! Serializes power level changes per room.
//! A change writes the whole event back, and two at once would lose the first write.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{Mutex, OwnedMutexGuard};

thread_local! {
    static LOCKS: RefCell<HashMap<String, Arc<Mutex<()>>>> = RefCell::default();
}

/// Held while a room's power levels change. Dropping it starts the next change in request order.
pub(super) struct Turn {
    guard: Option<OwnedMutexGuard<()>>,
    room_id: String,
}

pub(super) async fn turn(room_id: &str) -> Turn {
    let lock = LOCKS.with(|locks| {
        locks
            .borrow_mut()
            .entry(room_id.to_owned())
            .or_default()
            .clone()
    });
    Turn {
        guard: Some(lock.lock_owned().await),
        room_id: room_id.to_owned(),
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        drop(self.guard.take());
        // The map holds the last handle where no change waits.
        LOCKS.with(|locks| {
            let mut locks = locks.borrow_mut();
            if locks
                .get(&self.room_id)
                .is_some_and(|lock| Arc::strong_count(lock) == 1)
            {
                locks.remove(&self.room_id);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    fn rooms_in_line() -> usize {
        LOCKS.with(|locks| locks.borrow().len())
    }

    #[test]
    fn room_serializes_changes() {
        let first = turn("!a:example.org").now_or_never().expect("a free room");
        assert!(
            turn("!a:example.org").now_or_never().is_none(),
            "the second change waits"
        );
        assert!(
            turn("!b:example.org").now_or_never().is_some(),
            "own line per room"
        );
        drop(first);
        let second = turn("!a:example.org").now_or_never();
        assert!(second.is_some(), "room free again");
    }

    #[test]
    fn power_changes_run_in_order() {
        let context = glib::MainContext::new();
        let order = std::rc::Rc::new(RefCell::new(Vec::new()));
        context.block_on(async {
            let first = turn("!a:example.org").await;
            let waiting: Vec<_> = (1..=3)
                .map(|number| {
                    let order = order.clone();
                    context.spawn_local(async move {
                        let _turn = turn("!a:example.org").await;
                        order.borrow_mut().push(number);
                    })
                })
                .collect();
            glib::timeout_future(std::time::Duration::from_millis(20)).await;
            assert!(order.borrow().is_empty(), "all wait");
            drop(first);
            for task in waiting {
                task.await.expect("a change ran");
            }
        });
        assert_eq!(*order.borrow(), [1, 2, 3]);
    }

    #[test]
    fn idle_room_leaves_no_queue_entry() {
        let held = turn("!c:example.org").now_or_never().expect("a free room");
        assert_eq!(rooms_in_line(), 1);
        drop(held);
        assert_eq!(rooms_in_line(), 0);
    }
}
