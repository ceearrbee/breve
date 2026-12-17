//! Shared helpers with no Matrix or product logic.

pub(crate) mod account_data;
pub(crate) mod actions;
pub(crate) mod announce;
pub(crate) mod audio_stream;
pub(crate) mod away_wait;
pub(crate) mod casefold;
pub(crate) mod chars;
pub(crate) mod check_list;
pub(crate) mod debounce;
pub(crate) mod desktop_clock;
pub(crate) mod desktop_setting;
pub(crate) mod dialog;
pub(crate) mod do_not_disturb;
pub(crate) mod files;
pub(crate) mod fonts;
pub(crate) mod generation;
pub(crate) mod hold;
pub(crate) mod html;
pub(crate) mod i18n;
pub(crate) mod image_crop;
pub(crate) mod image_metadata;
pub(crate) mod image_size;
pub(crate) mod instance;
pub(crate) mod keys;
pub(crate) mod laid_out;
pub(crate) mod list_model;
pub(crate) mod list_state;
pub(crate) mod location;
pub(crate) mod locks;
#[cfg(target_os = "macos")]
pub(crate) mod mac_keychain;
pub(crate) mod media;
pub(crate) mod media_files;
pub(crate) mod media_trim;
#[cfg(test)]
pub(crate) mod menu_case;
pub(crate) mod metrics;
pub(crate) mod net;
pub(crate) mod notice;
pub(crate) mod one_window;
mod owner_tasks;
pub(crate) mod pack_zip;
pub(crate) mod paged;
pub(crate) mod password_dialog;
pub(crate) mod paths;
pub(crate) mod performance;
pub(crate) mod platform;
pub(crate) mod quit;
pub(crate) mod regions;
pub(crate) mod relaunch;
pub(crate) mod runtime;
pub(crate) mod session_scope;
#[cfg(feature = "string-pick")]
pub(crate) mod string_pick;
#[cfg(feature = "string-pick")]
pub(crate) mod surfaces;
#[cfg(test)]
pub(crate) mod test_users;
pub(crate) mod time;
pub(crate) mod toast;
pub(crate) mod ttl;
pub(crate) mod uri;
pub(crate) mod widgets;
// Compiled in tests on every system to test its file store off Windows too.
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), expect(dead_code))]
pub(crate) mod windows_keyring;
pub(crate) mod wording;
pub(crate) mod wsl;
