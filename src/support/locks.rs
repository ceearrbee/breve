use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks `mutex`, taking the value even if a panic poisoned it. The values here are caches
/// or tallies that a single write keeps whole. One panic must not repeat at every lock.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::lock;

    #[test]
    fn poisoned_lock_gives_value() {
        let mutex = Mutex::new(7);
        let _ = std::panic::catch_unwind(|| {
            let _guard = mutex.lock().expect("not yet poisoned");
            panic!("poison it");
        });
        assert!(mutex.is_poisoned());
        assert_eq!(*lock(&mutex), 7);
    }
}
