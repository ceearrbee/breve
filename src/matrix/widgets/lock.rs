//! Per-key write lock for widget writes, which read, patch and resend the whole event.
//! The map is global, and writes run on the tokio runtime rather than on one thread.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use tokio::sync::OwnedMutexGuard;

type Locks = HashMap<String, Arc<tokio::sync::Mutex<()>>>;

static LOCKS: LazyLock<Mutex<Locks>> = LazyLock::new(Mutex::default);

pub(super) fn room_key(room_id: &str) -> String {
    format!("room {room_id}")
}

pub(super) fn account_key(user_id: &str) -> String {
    format!("account {user_id}")
}

/// Waits until no other write of `key` runs. Drop the guard when done. Waiters proceed in FIFO
/// order.
pub(in crate::matrix) async fn hold(key: String) -> OwnedMutexGuard<()> {
    let lock = {
        let mut locks = crate::support::locks::lock(&LOCKS);
        // A lock that only the map holds has no write in flight or in line.
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        Arc::clone(locks.entry(key).or_default())
    };
    lock.lock_owned().await
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

    use super::*;

    #[test]
    fn key_takes_one_write() {
        let first = hold(room_key("!lock-a:example.org"))
            .now_or_never()
            .expect("a free key");
        assert!(
            hold(room_key("!lock-a:example.org"))
                .now_or_never()
                .is_none(),
            "the second write waits"
        );
        assert!(
            hold(room_key("!lock-b:example.org"))
                .now_or_never()
                .is_some(),
            "other room not blocked"
        );
        assert!(
            hold(account_key("!lock-a:example.org"))
                .now_or_never()
                .is_some(),
            "separate account key"
        );
        drop(first);
        assert!(
            hold(room_key("!lock-a:example.org"))
                .now_or_never()
                .is_some(),
            "key free after write"
        );
    }
}
