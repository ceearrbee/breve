//! Every read and write of [`gio::Settings`] goes through here. Without the schema a read
//! gives the default and a write does nothing.

use std::collections::BTreeMap;

use gtk::gio;
use gtk::prelude::*;

use super::keys::*;
use super::{
    burst_label, cache_bool, cached_bool, forget_cached_choices, invalidate_bool,
    retains_old_default, watched_key, StoredChoice, SETTINGS,
};

pub(super) const SIZE_SETTLE: std::time::Duration = std::time::Duration::from_millis(300);

pub(super) struct Settings {
    /// `None` if the schema isn't installed.
    pub(super) inner: Option<gio::Settings>,
}

impl Settings {
    pub(super) fn load() -> Self {
        // A read on another thread gets the defaults and creates no backend.
        if !super::home_thread::may_load_here() {
            tracing::error!(
                thread = std::thread::current().name().unwrap_or("unnamed"),
                "a setting was read off the GTK thread, so it returns the default"
            );
            return Self { inner: None };
        }
        // Key types and defaults come from the installed schema or `GSETTINGS_SCHEMA_DIR`.
        if gio::SettingsSchemaSource::default()
            .and_then(|source| source.lookup(crate::config::APP_ID, true))
            .is_none()
        {
            tracing::warn!(
                "GSettings schema {} not found; preferences won't persist",
                crate::config::APP_ID
            );
            return Self { inner: None };
        }

        let inner = Some(gio::Settings::with_backend(
            crate::config::APP_ID,
            &Self::backend(),
        ));
        // A write that doesn't go through `set_bool`, as from a `bind`, also clears both caches.
        if let Some(settings) = &inner {
            super::home_thread::remember_all(settings);
            settings.connect_changed(None, |settings, key| {
                invalidate_bool(key);
                forget_cached_choices();
                super::home_thread::remember_key(settings, key);
            });
        }
        let settings = Self { inner };
        settings.keep_separate_windows();
        settings.keep_earlier_layout();
        super::stamps::watch(&settings);
        settings
    }

    // True if `key` holds a stored value or has a stamp. A reset removes the stored value
    // and leaves the stamp.
    fn chosen(&self, key: &str) -> bool {
        self.is_user_set(key) || super::stamps::is_stamped(self, key)
    }

    /// An install from before the single-window default keeps its separate windows.
    pub(super) fn keep_separate_windows(&self) {
        let Some(settings) = &self.inner else {
            return;
        };
        if retains_old_default(
            self.chosen(SINGLE_WINDOW.name),
            settings.boolean(ONBOARDING_TOUR_SEEN.name),
        ) {
            self.write(SINGLE_WINDOW.name, &false.to_variant());
        }
    }

    /// An install that never stored a layout keeps the Plain layout it had before Home became the
    /// default. A key the user set or reset stays unchanged.
    pub(super) fn keep_earlier_layout(&self) {
        let Some(settings) = &self.inner else {
            return;
        };
        if !retains_old_default(
            self.chosen(LAYOUT_PRESET.name),
            settings.boolean(ONBOARDING_TOUR_SEEN.name),
        ) {
            return;
        }
        self.write(LAYOUT_PRESET.name, &"plain".to_variant());
        for key in [
            HOME_SURFACE,
            LAND_ON_HOME,
            SPACES_REORDER,
            TAB_FILTER,
            AUTO_SCALE_TO_WINDOW,
        ] {
            if !self.chosen(key.name) {
                self.write(key.name, &false.to_variant());
            }
        }
    }

    /// Keyfile backend instead of dconf. A toolbox or container has no writable dconf
    /// database, and dconf drops each write there.
    #[cfg(not(test))]
    pub(super) fn backend() -> gio::SettingsBackend {
        Self::backend_of(crate::profile::current())
    }

    #[cfg(not(test))]
    fn backend_of(profile: &crate::profile::Profile) -> gio::SettingsBackend {
        let mut path = crate::support::paths::config_root();
        path.push(profile.settings_key());
        if let Err(error) = std::fs::create_dir_all(&path) {
            tracing::warn!(%error, "failed to create the settings directory");
        }
        Self::restrict(&path, 0o700);
        path.push("settings.keyfile");
        // The settings name rooms and users, so the file is owner-only. Create it here: GLib
        // would use the umask mode.
        #[cfg(unix)]
        crate::logging::warn_err(
            "failed to create settings file",
            std::os::unix::fs::OpenOptionsExt::mode(
                std::fs::OpenOptions::new().create(true).append(true),
                0o600,
            )
            .open(&path),
        );
        Self::restrict(&path, 0o600);
        keyfile(&path)
    }

    // The keyfile backend writes through a rename that keeps the mode of the file it replaces.
    #[cfg(not(test))]
    fn restrict(path: &std::path::Path, mode: u32) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if path.exists() {
                if let Err(error) =
                    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
                {
                    tracing::warn!(%error, "failed to restrict the settings file");
                }
            }
        }
        #[cfg(not(unix))]
        let _ = (path, mode);
    }

    /// In-memory backend for tests. A test never writes the user's session keyfile.
    #[cfg(test)]
    pub(super) fn backend() -> gio::SettingsBackend {
        gio::memory_settings_backend_new()
    }

    #[cfg(test)]
    fn backend_of(_: &crate::profile::Profile) -> gio::SettingsBackend {
        Self::backend()
    }

    /// Main's settings, read from its file while another profile runs.
    pub(super) fn of_main(&self) -> Self {
        if crate::profile::current().is_default() {
            return self.handle();
        }
        let inner = self.inner.as_ref().map(|_| {
            let backend = Self::backend_of(&crate::profile::Profile::default());
            gio::Settings::with_backend(crate::config::APP_ID, &backend)
        });
        Self { inner }
    }

    pub(super) fn flag(&self, key: Key<bool>) -> bool {
        self.inner
            .as_ref()
            .map_or(key.default, |settings| settings.boolean(key.name))
    }

    pub(super) fn bind_window_state<W: IsA<gtk::Window> + IsA<glib::Object>>(&self, window: &W) {
        let Some(settings) = &self.inner else {
            return;
        };
        settings.bind(WINDOW_MAXIMIZED, window, "maximized").build();
        // Single-window mode docks a chat panel and GTK4 can't grow a mapped window. Open
        // wide and ignore any saved width that could clip the chat.
        if settings.boolean(SINGLE_WINDOW.name) {
            window.set_default_size(1100, 760);
        } else {
            self.bind_size(window, WINDOW_WIDTH, WINDOW_HEIGHT);
        }
    }

    // A size from clamping the window to the screen isn't saved. A smaller screen then never
    // shrinks the saved size for good.
    fn bind_size<W: IsA<gtk::Window> + IsA<glib::Object>>(
        &self,
        window: &W,
        width_key: &'static str,
        height_key: &'static str,
    ) {
        let Some(settings) = &self.inner else {
            return;
        };
        for (key, property) in [(width_key, "default-width"), (height_key, "default-height")] {
            settings
                .bind(key, window, property)
                .flags(gio::SettingsBindFlags::GET)
                .build();
        }
        let window: &gtk::Window = window.upcast_ref();
        let width = self.remember_later(width_key);
        window.connect_default_width_notify(move |window| width(window.default_width()));
        let height = self.remember_later(height_key);
        window.connect_default_height_notify(move |window| height(window.default_height()));
    }

    // Waits [`SIZE_SETTLE`] after the last change: dragging an edge reports a size per frame
    // and each write rewrites the keyfile. Clamped sizes are ignored. Quitting writes a
    // pending size at once.
    fn remember_later(&self, key: &'static str) -> impl Fn(i32) + 'static {
        let taken = std::rc::Rc::new(std::cell::Cell::new(None));
        let to = self.handle();
        let save = crate::support::debounce::settle_kept(
            u64::try_from(SIZE_SETTLE.as_millis()).unwrap_or(u64::MAX),
            glib::clone!(
                #[strong]
                taken,
                move || {
                    if let Some(size) = taken.take() {
                        to.write(key, &glib::Variant::from(size));
                    }
                }
            ),
        );
        move |size| {
            if size > 0 && !crate::support::platform::is_cutting() {
                taken.set(Some(size));
                save();
            }
        }
    }

    fn handle(&self) -> Self {
        Self {
            inner: self.inner.clone(),
        }
    }

    /// Ignores a size from clamping to the screen and a size of 0 or less.
    pub(super) fn bind_chat_window_state<W: IsA<gtk::Window> + IsA<glib::Object>>(
        &self,
        window: &W,
    ) {
        let Some(settings) = &self.inner else {
            return;
        };
        settings
            .bind(CHAT_WINDOW_MAXIMIZED, window, "maximized")
            .build();
        self.bind_size(window, CHAT_WINDOW_WIDTH, CHAT_WINDOW_HEIGHT);
    }

    pub(super) fn set_bool(&self, key: &'static str, value: bool) {
        cache_bool(key, value);
        self.write(key, &value.to_variant());
    }

    /// Skips a value the user already wrote: each write wakes every listener.
    pub(super) fn write(&self, key: &str, value: &glib::Variant) {
        if let Some(settings) = self.to_write(key, value) {
            if let Err(error) = settings.set_value(key, value) {
                tracing::warn!(%error, key, "failed to write setting");
            }
        }
    }

    /// `None` without a schema or when the user already wrote `value`. Compares against the
    /// user value, not the default. A first write of the default then still marks the key chosen.
    pub(super) fn to_write(&self, key: &str, value: &glib::Variant) -> Option<&gio::Settings> {
        self.inner
            .as_ref()
            .filter(|settings| settings.user_value(key).as_ref() != Some(value))
    }

    /// An absent schema or an unknown string gives the choice's default.
    pub(super) fn choice<C: StoredChoice + Default>(&self, key: &str) -> C {
        self.inner
            .as_ref()
            .and_then(|settings| C::parse(&settings.string(key)))
            .unwrap_or_default()
    }

    pub(super) fn set_choice<C: StoredChoice>(&self, key: &str, value: C) {
        self.set_string(key, value.as_str());
    }

    pub(super) fn is_user_set(&self, key: &str) -> bool {
        self.inner
            .as_ref()
            .is_some_and(|settings| settings.user_value(key).is_some())
    }

    pub(super) fn reset(&self, key: &str) {
        if let Some(settings) = self.inner.as_ref() {
            settings.reset(key);
        }
    }

    pub(super) fn set_string(&self, key: &str, value: &str) {
        self.write(key, &value.to_variant());
    }

    pub(super) fn set_int(&self, key: &str, value: i32) {
        self.write(key, &value.to_variant());
    }

    pub(super) fn roster_layout(&self) -> super::RosterLayout {
        self.choice(ROSTER_LAYOUT)
    }

    pub(super) fn set_roster_layout(&self, value: super::RosterLayout) {
        self.set_choice(ROSTER_LAYOUT, value);
    }

    pub(super) fn chat_navigation(&self) -> super::ChatNavigation {
        self.choice(CHAT_NAVIGATION)
    }

    pub(super) fn set_chat_navigation(&self, value: super::ChatNavigation) {
        self.set_choice(CHAT_NAVIGATION, value);
    }

    pub(super) fn room_text_scale(&self, room_id: &str) -> Option<f64> {
        self.room_map::<f64>(ROOM_TEXT_SCALE).get(room_id).copied()
    }

    pub(super) fn set_room_text_scale(&self, room_id: &str, value: Option<f64>) {
        self.set_room_entry(ROOM_TEXT_SCALE, room_id, value);
    }

    pub(super) fn room_chat_colour(&self, room_id: &str) -> Option<String> {
        self.room_dict_entry(ROOM_CHAT_COLOUR, room_id)
    }

    pub(super) fn set_room_chat_colour(&self, room_id: &str, value: Option<&str>) {
        self.set_room_dict_entry(ROOM_CHAT_COLOUR, room_id, value);
    }

    /// One entry of a room-keyed string map (`a{ss}`), the shape of every per-room look setting.
    pub(super) fn room_dict_entry(&self, key: &str, room_id: &str) -> Option<String> {
        self.room_dict(key).get(room_id).cloned()
    }

    pub(super) fn room_dict(&self, key: &str) -> BTreeMap<String, String> {
        self.room_map(key)
    }

    pub(super) fn set_room_dict_entry(&self, key: &str, room_id: &str, value: Option<&str>) {
        self.set_room_entry(key, room_id, value.map(str::to_owned));
    }

    // An unreadable value gives an empty map.
    fn room_map<V: FromVariant>(&self, key: &str) -> BTreeMap<String, V> {
        self.inner
            .as_ref()
            .and_then(|settings| BTreeMap::<String, V>::from_variant(&settings.value(key)))
            .unwrap_or_default()
    }

    fn set_room_entry<V: FromVariant + ToVariant + StaticVariantType>(
        &self,
        key: &str,
        room_id: &str,
        value: Option<V>,
    ) {
        let mut entries = self.room_map::<V>(key);
        with_entry(&mut entries, room_id, value);
        self.write(key, &entries.to_variant());
    }

    /// Whether `room_id` is open to its room events: `true` open, `false` closed, `None` follows
    /// `show-technical-events`.
    pub(super) fn room_open(&self, room_id: &str) -> Option<bool> {
        self.room_map::<bool>(ROOM_TECH).get(room_id).copied()
    }

    pub(super) fn set_room_open(&self, room_id: &str, open: Option<bool>) {
        self.set_room_entry(ROOM_TECH, room_id, open);
    }

    pub(super) fn connect_changed_keys(
        &self,
        what: &'static str,
        keys: &'static [&'static str],
        callback: impl Fn(&[&'static str]) + 'static,
    ) -> Option<glib::SignalHandlerId> {
        self.inner.as_ref().map(|settings| {
            // One action can write a bundle of keys. The callback runs once per burst, on the
            // next idle. The log line names the keys.
            let pending: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>> =
                std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let callback = std::rc::Rc::new(callback);
            settings.connect_changed(None, move |_, key| {
                let Some(key) = watched_key(keys, key) else {
                    return;
                };
                let scheduled = {
                    let mut pending = pending.borrow_mut();
                    let scheduled = !pending.is_empty();
                    if !pending.contains(&key) {
                        pending.push(key);
                    }
                    scheduled
                };
                if scheduled {
                    return;
                }
                // Weak: a disconnect before the idle drops the handler and so the callback.
                let (pending, callback) = (pending.clone(), std::rc::Rc::downgrade(&callback));
                glib::idle_add_local_once(move || {
                    // Empty the set before the callback runs: it can write a key itself, and
                    // that write must start a new burst.
                    let keys = std::mem::take(&mut *pending.borrow_mut());
                    if let Some(callback) = callback.upgrade() {
                        crate::support::metrics::timed(&burst_label(what, &keys), || {
                            callback(&keys);
                        });
                    }
                });
            })
        })
    }

    pub(super) fn disconnect(&self, id: glib::SignalHandlerId) {
        if let Some(settings) = &self.inner {
            settings.disconnect(id);
        }
    }
}

fn keyfile(path: &std::path::Path) -> gio::SettingsBackend {
    let root_path = format!("/{}/", crate::config::APP_ID.replace('.', "/"));
    // `root_group` is required. With `None` the keyfile backend refuses to store keys
    // directly at `root_path`.
    gio::keyfile_settings_backend_new(&path.to_string_lossy(), &root_path, Some("Settings"))
}

impl Key<bool> {
    /// Served from `BOOL_CACHE` after the first read.
    pub(crate) fn get(self) -> bool {
        if !super::home_thread::may_load_here() {
            return super::home_thread::mirrored(self.name).unwrap_or(self.default);
        }
        if let Some(cached) = cached_bool(self.name) {
            return cached;
        }
        let value = SETTINGS.with(|s| s.flag(self));
        cache_bool(self.name, value);
        value
    }

    pub(crate) fn set(self, value: bool) {
        super::home_thread::check_write_here(self.name);
        SETTINGS.with(|s| s.set_bool(self.name, value));
    }
}

impl Key<&'static str> {
    pub(crate) fn get(self) -> String {
        SETTINGS.with(|s| {
            s.inner.as_ref().map_or_else(
                || self.default.to_owned(),
                |settings| settings.string(self.name).into(),
            )
        })
    }

    pub(crate) fn set(self, value: &str) {
        super::home_thread::check_write_here(self.name);
        SETTINGS.with(|s| s.set_string(self.name, value));
    }
}

impl Key<i32> {
    pub(crate) fn get(self) -> i32 {
        SETTINGS.with(|s| {
            s.inner
                .as_ref()
                .map_or(self.default, |settings| settings.int(self.name))
        })
    }

    pub(crate) fn set(self, value: i32) {
        super::home_thread::check_write_here(self.name);
        SETTINGS.with(|s| s.set_int(self.name, value));
    }
}

impl Key<f64> {
    pub(crate) fn get(self) -> f64 {
        SETTINGS.with(|s| {
            s.inner
                .as_ref()
                .map_or(self.default, |settings| settings.double(self.name))
        })
    }

    pub(crate) fn set(self, value: f64) {
        super::home_thread::check_write_here(self.name);
        SETTINGS.with(|s| s.set_double(self.name, value));
    }
}

/// `None` removes the entry, so the map holds only the rooms that chose.
pub(super) fn with_entry<V>(entries: &mut BTreeMap<String, V>, room_id: &str, value: Option<V>) {
    match value {
        Some(entry) => {
            entries.insert(room_id.to_owned(), entry);
        }
        None => {
            entries.remove(room_id);
        }
    }
}

#[cfg(test)]
mod tests;
