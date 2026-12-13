//! Process-lifetime memos that a sign-out must empty. Each is keyed by a room or user ID alone,
//! so without that reset the next account would read the previous account's answers.

/// Widget state also moves a generation and can't live in a plain
/// [`crate::support::session_scope`] store.
pub(crate) fn forget_session_memos() {
    super::widgets::cache::forget_all();
    super::dehydrated::forget_renewal();
}
