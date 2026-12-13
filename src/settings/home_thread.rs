//! Settings live on the GTK thread only. A first read on another thread would build a second
//! `gio::Settings` and keyfile backend, which raced the GTK thread in GIO and crashed at startup.

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::thread::ThreadId;

use gtk::prelude::*;

static HOME: OnceLock<ThreadId> = OnceLock::new();

/// Call first, on the GTK thread.
pub(crate) fn mark_home_thread() {
    let _ = HOME.set(std::thread::current().id());
}

/// True on the home thread, or on any thread while no home thread is marked (a unit test).
pub(super) fn may_load_here() -> bool {
    HOME.get()
        .is_none_or(|home| *home == std::thread::current().id())
}

/// Panics in a debug build on a write off the home thread. The write would go to that
/// thread's backend, which no window watches.
pub(super) fn check_write_here(key: &str) {
    debug_assert!(
        may_load_here(),
        "the setting {key} was written off the home thread"
    );
}

// Boolean keys as the home thread has them, for reads on other threads.
static MIRROR: std::sync::RwLock<BTreeMap<String, bool>> = std::sync::RwLock::new(BTreeMap::new());

pub(super) fn remember(key: &str, value: bool) {
    if let Ok(mut mirror) = MIRROR.write() {
        mirror.insert(key.to_owned(), value);
    }
}

pub(super) fn remember_all(settings: &gtk::gio::Settings) {
    if let Some(schema) = settings.settings_schema() {
        for key in schema.list_keys() {
            remember_key(settings, &key);
        }
    }
}

pub(super) fn remember_key(settings: &gtk::gio::Settings, key: &str) {
    let value = settings.value(key);
    if let Some(value) = value.get::<bool>() {
        remember(key, value);
    }
}

pub(super) fn mirrored(key: &str) -> Option<bool> {
    MIRROR.read().ok()?.get(key).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_home_thread_loads_settings() {
        mark_home_thread();
        assert!(may_load_here());
        let elsewhere = std::thread::spawn(may_load_here).join().unwrap();
        assert!(!elsewhere, "no second backend");
    }

    // The client builder reads `verified-devices-only` on a tokio worker at startup and
    // must get the user's value, not the default.
    #[test]
    fn worker_reads_home_value() {
        mark_home_thread();
        remember(crate::settings::VERIFIED_DEVICES_ONLY.name, true);
        let read = std::thread::spawn(|| crate::settings::VERIFIED_DEVICES_ONLY.get())
            .join()
            .unwrap();
        assert!(read, "worker reads default");
        remember(crate::settings::VERIFIED_DEVICES_ONLY.name, false);
        let read = std::thread::spawn(|| crate::settings::VERIFIED_DEVICES_ONLY.get())
            .join()
            .unwrap();
        assert!(!read, "worker misses change");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn off_thread_write_panics() {
        mark_home_thread();
        let written = std::thread::spawn(|| check_write_here("verified-devices-only")).join();
        assert!(written.is_err(), "worker write refused");
        check_write_here("verified-devices-only");
    }
}
