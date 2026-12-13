//! Opens what an async lookup found. Only the latest open acts, so a slow lookup that a later
//! click replaced opens nothing.

use glib::prelude::*;

use crate::matrix::HitTarget;

/// Opens the thread `thread`, or else the message `event_id`, for the open `stamp`. Does
/// nothing once a later open has replaced the stamp. Returns true if it opened.
pub(crate) fn open_found<T>(
    this: &T,
    stamp: u64,
    room_id: &str,
    event_id: &str,
    thread: Option<&str>,
    open: impl FnOnce(&T, HitTarget<'_>),
) -> bool {
    if !crate::support::generation::is_latest_open(stamp) {
        return false;
    }
    open(this, HitTarget::of(room_id, event_id, thread));
    true
}

/// Awaits `lookup`, then calls [`open_found`] if `this` is still alive.
pub(crate) fn open_after_lookup<T: ObjectType>(
    this: &T,
    stamp: u64,
    room_id: &str,
    event_id: &str,
    lookup: impl std::future::Future<Output = Option<String>> + 'static,
    open: impl FnOnce(&T, HitTarget<'_>) + 'static,
) {
    let (weak, room_id, event_id) = (this.downgrade(), room_id.to_owned(), event_id.to_owned());
    glib::spawn_future_local(async move {
        let thread = lookup.await;
        if let Some(this) = weak.upgrade() {
            open_found(&this, stamp, &room_id, &event_id, thread.as_deref(), open);
        }
    });
}
