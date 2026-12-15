//! Profiles: one account each, several open at once, each its own process.
//! The default profile keeps every path and attribute from before profiles.

pub(crate) mod account;
pub(crate) mod keyring;
pub(crate) mod launcher;
mod name;
mod select;
pub(crate) mod store;

use std::path::PathBuf;
use std::sync::OnceLock;

#[cfg(test)]
use name::MAX_LEN as MAX_NAME;
pub(crate) use name::{Parsed, ProfileName};
pub(crate) use select::SelectError;

const LABEL_MAX: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Profile {
    name: Option<ProfileName>,
    isolated: bool,
    label: Option<String>,
}

impl Profile {
    pub(crate) fn named(name: ProfileName, isolated: bool, label: Option<&str>) -> Self {
        Self {
            name: Some(name),
            isolated,
            label: label.and_then(clean_label),
        }
    }

    pub(crate) fn name(&self) -> Option<&ProfileName> {
        self.name.as_ref()
    }

    pub(crate) fn is_default(&self) -> bool {
        self.name.is_none()
    }

    pub(crate) fn isolated(&self) -> bool {
        self.isolated
    }

    /// The D-Bus name. A Flatpak can own each name under its application ID.
    pub(crate) fn bus_id(&self) -> String {
        bus_id_of(self.name.as_ref())
    }

    /// Desktop file ID and Wayland application ID. The shell matches each window to its profile's
    /// launcher by it.
    pub(crate) fn desktop_id(&self) -> String {
        self.bus_id()
    }

    /// The GLib program name, which GTK puts in `WM_CLASS` on X11. It equals the launcher's
    /// `StartupWMClass`, and Cinnamon matches a Flatpak window to a launcher by it.
    pub(crate) fn program_name(&self) -> String {
        self.desktop_id()
    }

    pub(crate) fn storage_key(&self) -> PathBuf {
        storage_key_of(self.name.as_ref())
    }

    /// Directory under each root that the profiles share. An isolated profile shares nothing and
    /// gets its own directory.
    pub(crate) fn shared_key(&self) -> PathBuf {
        if self.isolated {
            self.storage_key()
        } else {
            PathBuf::from(crate::config::APP_ID)
        }
    }

    pub(crate) fn settings_key(&self) -> PathBuf {
        let base = PathBuf::from("breve");
        match &self.name {
            None => base,
            Some(name) => base.join(store::PROFILES).join(name.as_str()),
        }
    }

    pub(crate) fn display_name(&self) -> String {
        match (&self.name, &self.label) {
            (None, _) => "Breve".to_owned(),
            (Some(_), Some(label)) => format!("Breve ({label})"),
            (Some(name), None) => format!("Breve ({name})"),
        }
    }

    pub(crate) fn label(&self) -> String {
        match (&self.name, &self.label) {
            (_, Some(label)) => label.clone(),
            (Some(name), None) => name.to_string(),
            (None, None) => String::new(),
        }
    }
}

pub(crate) fn shown_name() -> String {
    let profile = current();
    if profile.is_default() {
        gettextrs::gettext("Breve")
    } else {
        profile.display_name()
    }
}

pub(crate) fn bus_id_of(name: Option<&ProfileName>) -> String {
    match name {
        None => crate::config::APP_ID.to_owned(),
        Some(name) => format!("{}.Profile.{name}", crate::config::APP_ID),
    }
}

pub(crate) fn storage_key_of(name: Option<&ProfileName>) -> PathBuf {
    let base = PathBuf::from(crate::config::APP_ID);
    match name {
        None => base,
        Some(name) => base.join(store::PROFILES).join(name.as_str()),
    }
}

/// A label with control characters and outer spaces removed, at most
/// [`LABEL_MAX`] characters long. `None` if nothing remains.
pub(crate) fn clean_label(label: &str) -> Option<String> {
    let kept: String = label
        .chars()
        .filter(|c| !c.is_control() && !is_format_mark(*c))
        .take(LABEL_MAX)
        .collect();
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_owned())
}

// Direction and joining marks could make a label look like another label.
fn is_format_mark(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

static CURRENT: OnceLock<Profile> = OnceLock::new();

static HAS_LAUNCHER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn note_launcher(present: bool) {
    HAS_LAUNCHER.store(present, std::sync::atomic::Ordering::Relaxed);
}

/// The desktop entry that a notification names. A profile without a launcher
/// names the application's launcher, which the notification server can find.
pub(crate) fn desktop_entry() -> String {
    entry_for(
        current(),
        HAS_LAUNCHER.load(std::sync::atomic::Ordering::Relaxed),
    )
}

fn entry_for(profile: &Profile, has_launcher: bool) -> String {
    if has_launcher {
        profile.desktop_id()
    } else {
        crate::config::APP_ID.to_owned()
    }
}

/// Must run before GTK starts, as X11 windows take `WM_CLASS` from the program name.
pub(crate) fn apply_program_name(profile: &Profile) {
    glib::set_prgname(Some(profile.program_name().as_str()));
}

/// The profile [`start`] picked, once per process. A read before `start` fixes the default.
pub(crate) fn current() -> &'static Profile {
    CURRENT.get_or_init(Profile::default)
}

pub(crate) const EXIT_NO_PROFILE: u8 = 2;
pub(crate) const EXIT_BUSY: u8 = 3;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OpenOutcome {
    Started,
    NoProfile,
    /// Another process holds the profile, such as a delete in progress.
    Busy,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Watch {
    Running,
    /// It stopped, with its exit code. `None` means a signal stopped it.
    Exited(Option<i32>),
}

pub(crate) fn open_outcome(watch: Watch) -> OpenOutcome {
    match watch {
        Watch::Running | Watch::Exited(Some(0)) => OpenOutcome::Started,
        Watch::Exited(Some(code)) if code == i32::from(EXIT_NO_PROFILE) => OpenOutcome::NoProfile,
        Watch::Exited(Some(code)) if code == i32::from(EXIT_BUSY) => OpenOutcome::Busy,
        Watch::Exited(_) => OpenOutcome::Failed,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StartOptions {
    pub(crate) picker: bool,
}

/// Picks this process's profile from the command line and
/// `BREVE_PROFILE`, before any directory or bus name is in use.
/// An error stops the start without touching any file or bus.
pub(crate) fn start(
    args: &[std::ffi::OsString],
    env: Option<&std::ffi::OsStr>,
) -> Result<StartOptions, SelectError> {
    let request = select::choose(args, env)?;
    let roots = store::Roots::live();
    let profile = match named_by(request.profile, &roots) {
        None => Profile::default(),
        Some(name) => store::open(&roots, name, request.create, request.isolated)?,
    };
    if CURRENT.set(profile).is_err() {
        tracing::error!("profile read before startup picked it");
        return Err(SelectError::TooLate);
    }
    Ok(StartOptions {
        picker: request.picker,
    })
}

// The profile a request names, or the starred one. `None` is the unnamed profile.
fn named_by(asked: Option<Parsed>, roots: &store::Roots) -> Option<ProfileName> {
    match asked {
        None => store::default_name(roots),
        Some(Parsed::Default) => None,
        Some(Parsed::Named(name)) => Some(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> ProfileName {
        ProfileName::parse("work").unwrap().named().unwrap()
    }

    // The default profile keeps each value of an install from before profiles, byte for byte. A
    // change here would strand every user's data.
    #[test]
    fn default_profile_uses_legacy_ids() {
        let profile = Profile::default();
        assert_eq!(profile.bus_id(), crate::config::APP_ID);
        assert_eq!(profile.desktop_id(), crate::config::APP_ID);
        assert_eq!(profile.program_name(), crate::config::APP_ID);
        assert_eq!(profile.storage_key(), PathBuf::from(crate::config::APP_ID));
        assert_eq!(profile.shared_key(), PathBuf::from(crate::config::APP_ID));
        assert_eq!(profile.settings_key(), PathBuf::from("breve"));
        assert_eq!(profile.display_name(), "Breve");
        assert_eq!(keyring::tag_of(&profile, keyring::Scope::Own), None);
        assert_eq!(keyring::tag_of(&profile, keyring::Scope::Shared), None);
    }

    #[test]
    fn bare_start_opens_chosen_default() {
        let dir = tempfile::tempdir().unwrap();
        let roots = store::Roots {
            data: dir.path().join("data"),
            cache: dir.path().join("cache"),
            config: dir.path().join("config"),
        };
        let work = store::create(&roots, "Work", false).unwrap().name;
        let home = store::create(&roots, "Home", false).unwrap().name;
        let pick = |list: &[&str]| {
            let args: Vec<std::ffi::OsString> = std::iter::once("breve")
                .chain(list.iter().copied())
                .map(Into::into)
                .collect();
            named_by(select::choose(&args, None).unwrap().profile, &roots)
        };
        assert_eq!(pick(&[]), None, "no star is Main");
        store::set_default(&roots, Some(&work)).unwrap();
        assert_eq!(pick(&[]), Some(work.clone()));
        assert_eq!(pick(&["matrix:u/a:example.org"]), Some(work));
        assert_eq!(pick(&["--profile", "default"]), None);
        assert_eq!(pick(&["--profile", "home"]), Some(home));
        assert_eq!(
            pick(&["--gapplication-service"]),
            None,
            "the bus ID is Main's"
        );
    }

    #[test]
    fn named_profile_has_own_values() {
        let profile = Profile::named(work(), false, None);
        assert_eq!(
            profile.bus_id(),
            format!("{}.Profile.work", crate::config::APP_ID)
        );
        assert_eq!(
            profile.storage_key(),
            PathBuf::from(crate::config::APP_ID).join("profiles/work")
        );
        assert_eq!(profile.shared_key(), PathBuf::from(crate::config::APP_ID));
        assert_eq!(profile.settings_key(), PathBuf::from("breve/profiles/work"));
        assert_eq!(profile.display_name(), "Breve (work)");
        assert_eq!(keyring::tag_of(&profile, keyring::Scope::Own), Some("work"));
        assert_eq!(keyring::tag_of(&profile, keyring::Scope::Shared), None);
    }

    #[test]
    fn isolated_profile_shares_nothing() {
        let profile = Profile::named(work(), true, Some("Work"));
        assert_eq!(profile.shared_key(), profile.storage_key());
        assert_eq!(
            keyring::tag_of(&profile, keyring::Scope::Shared),
            Some("work")
        );
        assert_eq!(profile.display_name(), "Breve (Work)");
    }

    #[test]
    fn start_exit_has_outcome() {
        assert_eq!(open_outcome(Watch::Running), OpenOutcome::Started);
        assert_eq!(open_outcome(Watch::Exited(Some(0))), OpenOutcome::Started);
        assert_eq!(open_outcome(Watch::Exited(Some(2))), OpenOutcome::NoProfile);
        assert_eq!(open_outcome(Watch::Exited(Some(3))), OpenOutcome::Busy);
        assert_eq!(open_outcome(Watch::Exited(Some(1))), OpenOutcome::Failed);
        assert_eq!(
            open_outcome(Watch::Exited(None)),
            OpenOutcome::Failed,
            "a signal"
        );
    }

    #[test]
    fn profile_sets_its_program_name() {
        let profile = Profile::named(work(), false, None);
        apply_program_name(&profile);
        assert_eq!(
            glib::prgname().as_deref(),
            Some(format!("{}.Profile.work", crate::config::APP_ID).as_str())
        );
    }

    #[test]
    fn notification_names_launcher_that_exists() {
        let profile = Profile::named(work(), false, None);
        assert_eq!(entry_for(&profile, true), profile.desktop_id());
        assert_eq!(entry_for(&profile, false), crate::config::APP_ID);
        assert_eq!(entry_for(&Profile::default(), true), crate::config::APP_ID);
    }

    #[test]
    fn label_loses_control_direction_chars() {
        assert_eq!(clean_label("Work\nExec=x").as_deref(), Some("WorkExec=x"));
        assert_eq!(clean_label("\u{202e}kroW").as_deref(), Some("kroW"));
        assert_eq!(clean_label("  \t "), None);
        assert_eq!(clean_label(&"x".repeat(100)).map(|l| l.len()), Some(64));
    }

    #[test]
    fn accepted_names_are_safe_everywhere() {
        use rand::{Rng, SeedableRng};
        let alphabet: Vec<char> = "abcxyzAZ09_-./\\ \0\n\u{202e}é日ａо$%\"'`"
            .chars()
            .collect();
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        let mut accepted = 0;
        for _ in 0..20_000 {
            let len = rng.random_range(0..40);
            let text: String = (0..len)
                .map(|_| alphabet[rng.random_range(0..alphabet.len())])
                .collect();
            let Ok(Parsed::Named(name)) = ProfileName::parse(&text) else {
                continue;
            };
            accepted += 1;
            let bus = bus_id_of(Some(&name));
            assert!(gio::Application::id_is_valid(&bus), "{bus}");
            assert!(bus.len() <= 255);
            let key = storage_key_of(Some(&name));
            let parts: Vec<_> = key.components().collect();
            assert_eq!(parts.len(), 3, "{key:?}");
            assert!(matches!(parts[2], std::path::Component::Normal(_)));
            let desktop = format!("{bus}.desktop");
            assert!(
                desktop
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._".contains(c)),
                "{desktop}"
            );
        }
        assert!(accepted > 100, "too few accepted: {accepted}");
        for len in 28..=MAX_NAME {
            for fill in ['a', 'z', '9', '_'] {
                let text: String = std::iter::once('w')
                    .chain(std::iter::repeat_n(fill, len - 1))
                    .collect();
                let name = ProfileName::parse(&text).unwrap().named().unwrap();
                let bus = bus_id_of(Some(&name));
                assert!(gio::Application::id_is_valid(&bus), "{bus}");
            }
        }
    }

    use gtk::gio;
}
