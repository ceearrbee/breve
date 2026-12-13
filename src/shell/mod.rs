//! Parts of the application around its windows, such as sign-in, the tray, sounds and updates.

pub(crate) mod background;
pub(crate) mod connection;
pub(crate) mod count_badge;
pub(crate) mod cue_row;
pub(crate) mod invite;
pub(crate) mod invite_risk;
pub(crate) mod keyring_setup;
pub(crate) mod launcher;
pub(crate) mod leave;
mod leave_space;
pub(crate) mod login;
mod login_enter;
mod login_keyring;
mod login_reset;
pub(crate) mod mutual_rooms;
#[cfg(test)]
mod narrow_fit;
pub(crate) mod popup_guard;
pub(crate) mod room_copy;
pub(crate) mod room_prefs;
pub(crate) mod samples;
pub(crate) mod settings_sync;
pub(crate) mod sound;
pub(crate) mod space_window;
pub(crate) mod thread_targets;
pub(crate) mod tray;
pub(crate) mod updates;
