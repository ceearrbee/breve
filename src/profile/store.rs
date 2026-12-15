//! Profiles on disk. A profile is the directory `<data>/<app-id>/profiles/<name>` with its label
//! and isolated mark. Cache and settings use the same relative path under their roots.

use std::path::{Path, PathBuf};

use super::name::{Parsed, ProfileName};
use super::select::SelectError;
use super::Profile;

pub(crate) const PROFILES: &str = "profiles";
const LABEL_FILE: &str = "label";
// Names the profile a start with no `--profile` opens. No profile name starts with a dot.
const DEFAULT_FILE: &str = ".default";
const ISOLATED_FILE: &str = "isolated";
pub(crate) const LOCK_FILE: &str = "instance.lock";
const LABEL_FILE_MAX: u64 = 1024;

#[derive(Debug, Clone)]
pub(crate) struct Roots {
    pub(crate) data: PathBuf,
    pub(crate) cache: PathBuf,
    pub(crate) config: PathBuf,
}

impl Roots {
    pub(crate) fn live() -> Self {
        Self {
            data: crate::support::paths::data_root(),
            cache: crate::support::paths::cache_root(),
            config: crate::support::paths::config_root(),
        }
    }

    fn dirs_of(&self, name: &ProfileName) -> [PathBuf; 4] {
        let profile = Profile::named(name.clone(), false, None);
        let key = profile.storage_key();
        [
            self.data.join(&key),
            self.cache.join(&key),
            self.config.join(&key),
            self.config.join(profile.settings_key()),
        ]
    }

    fn profiles_dir(&self) -> PathBuf {
        self.data.join(crate::config::APP_ID).join(PROFILES)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) name: ProfileName,
    pub(crate) label: Option<String>,
    pub(crate) isolated: bool,
}

impl Entry {
    pub(crate) fn profile(&self) -> Profile {
        Profile::named(self.name.clone(), self.isolated, self.label.as_deref())
    }
}

/// Opens the profile `name`. A new profile is an error unless `create` is set. `isolated` applies
/// only to a new profile.
pub(crate) fn open(
    roots: &Roots,
    name: ProfileName,
    create: bool,
    isolated: bool,
) -> Result<Profile, SelectError> {
    refuse_links(roots, &name)?;
    let dir = roots.data.join(super::storage_key_of(Some(&name)));
    let new = std::fs::symlink_metadata(&dir).is_err();
    if new && !create {
        return Err(SelectError::Unknown {
            name: name.to_string(),
            known: list(roots)
                .into_iter()
                .map(|entry| entry.name.to_string())
                .collect(),
        });
    }
    let marked = dir.join(ISOLATED_FILE).exists();
    if isolated && !new && !marked {
        return Err(SelectError::AlreadyShares);
    }
    crate::support::paths::create_private_dir(&dir).map_err(SelectError::Io)?;
    if isolated && new {
        crate::support::paths::write_private(&dir.join(ISOLATED_FILE), b"")
            .map_err(SelectError::Io)?;
    }
    Ok(Profile::named(
        name,
        isolated || marked,
        read_label(&dir).as_deref(),
    ))
}

// A symlink in place of a profile directory could point the store outside its root.
fn refuse_links(roots: &Roots, name: &ProfileName) -> Result<(), SelectError> {
    for dir in roots.dirs_of(name) {
        for path in [dir.parent().map(Path::to_path_buf), Some(dir)]
            .into_iter()
            .flatten()
        {
            if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
                return Err(SelectError::Link(path));
            }
        }
    }
    Ok(())
}

fn read_label(dir: &Path) -> Option<String> {
    use std::io::Read;
    let file = std::fs::File::open(dir.join(LABEL_FILE)).ok()?;
    let mut text = String::new();
    file.take(LABEL_FILE_MAX).read_to_string(&mut text).ok()?;
    super::clean_label(&text)
}

/// Each named profile, sorted by name. A symlink, a file, or a directory whose name isn't a valid
/// profile name is not a profile.
pub(crate) fn list(roots: &Roots) -> Vec<Entry> {
    sweep(roots);
    let Ok(entries) = std::fs::read_dir(roots.profiles_dir()) else {
        return Vec::new();
    };
    let mut found: Vec<Entry> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| {
            let text = entry.file_name().into_string().ok()?;
            let Ok(Parsed::Named(name)) = ProfileName::parse(&text) else {
                return None;
            };
            // A case-folded name would be a second directory for one profile.
            if name.as_str() != text {
                return None;
            }
            let dir = entry.path();
            Some(Entry {
                name,
                label: read_label(&dir),
                isolated: dir.join(ISOLATED_FILE).exists(),
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

pub(crate) fn create(roots: &Roots, label: &str, isolated: bool) -> Result<Entry, CreateError> {
    let label = super::clean_label(label).ok_or(CreateError::NoName)?;
    let base = ProfileName::from_label(&label).ok_or(CreateError::NoName)?;
    let taken: Vec<ProfileName> = list(roots).into_iter().map(|entry| entry.name).collect();
    let name = base.unique(&taken);
    refuse_links(roots, &name).map_err(|_| CreateError::Link)?;
    let dir = roots.data.join(super::storage_key_of(Some(&name)));
    // Only a new directory counts. A second window that creates the same name at once gets an
    // error and never the other window's profile.
    std::fs::create_dir_all(roots.profiles_dir()).map_err(CreateError::Io)?;
    crate::support::paths::private_dir_builder()
        .create(&dir)
        .map_err(CreateError::Io)?;
    crate::support::paths::write_private(&dir.join(LABEL_FILE), label.as_bytes())
        .map_err(CreateError::Io)?;
    if isolated {
        crate::support::paths::write_private(&dir.join(ISOLATED_FILE), b"")
            .map_err(CreateError::Io)?;
    }
    Ok(Entry {
        name,
        label: Some(label),
        isolated,
    })
}

/// Profile a start with no `--profile` opens. `None` (the unnamed profile) also covers a missing
/// file, a bad name and a deleted profile.
pub(crate) fn default_name(roots: &Roots) -> Option<ProfileName> {
    let name = default_mark(roots)?;
    list(roots)
        .into_iter()
        .map(|entry| entry.name)
        .find(|listed| *listed == name)
}

fn default_mark(roots: &Roots) -> Option<ProfileName> {
    let text = std::fs::read_to_string(roots.profiles_dir().join(DEFAULT_FILE)).ok()?;
    ProfileName::parse(text.trim()).ok()?.named()
}

/// `None` restores the unnamed profile as the default.
pub(crate) fn set_default(roots: &Roots, name: Option<&ProfileName>) -> std::io::Result<()> {
    let path = roots.profiles_dir().join(DEFAULT_FILE);
    match name {
        Some(name) => {
            std::fs::create_dir_all(roots.profiles_dir())?;
            crate::support::paths::write_private(&path, name.as_str().as_bytes())
        }
        None => match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        },
    }
}

/// Changes only the label and keeps the name, and with it the store and keyring items.
pub(crate) fn rename(roots: &Roots, name: &ProfileName, label: &str) -> Result<Entry, RenameError> {
    let label = super::clean_label(label).ok_or(RenameError::NoName)?;
    refuse_links(roots, name).map_err(|_| RenameError::Link)?;
    let dir = roots.data.join(super::storage_key_of(Some(name)));
    if !dir.is_dir() {
        return Err(RenameError::Missing);
    }
    crate::support::paths::write_private(&dir.join(LABEL_FILE), label.as_bytes())
        .map_err(RenameError::Io)?;
    Ok(Entry {
        name: name.clone(),
        label: Some(label),
        isolated: dir.join(ISOLATED_FILE).exists(),
    })
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum RenameError {
    #[error("the label is empty")]
    NoName,
    #[error("the profile doesn't exist")]
    Missing,
    #[error("a symlink replaces a profile directory")]
    Link,
    #[error("{0}")]
    Io(std::io::Error),
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CreateError {
    #[error("the label doesn't produce a name")]
    NoName,
    #[error("a symlink replaces a profile directory")]
    Link,
    #[error("{0}")]
    Io(std::io::Error),
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum DeleteError {
    #[error("the profile is open")]
    Running,
    #[error("a symlink replaces a profile directory")]
    Link,
    #[error("{0}")]
    Io(std::io::Error),
}

pub(crate) fn lock_path(roots: &Roots, name: Option<&ProfileName>) -> PathBuf {
    roots.data.join(super::storage_key_of(name)).join(LOCK_FILE)
}

/// The lock on a profile that is being deleted. While it's held, the profile can't start.
/// [`Deletion::retire`] first moves each directory aside, which removes the profile from the list
/// in one step. The caller then deletes the keyring items and the launcher, and
/// [`Deletion::finish`] removes the moved directories.
#[derive(Debug)]
pub(crate) struct Deletion {
    _lock: std::fs::File,
    roots: Roots,
    name: ProfileName,
    retired: Vec<PathBuf>,
}

// Prefix of a directory that a delete moved aside. A name with a dot is never a profile name.
const GONE: &str = ".gone-";

pub(crate) fn begin_delete(roots: &Roots, name: &ProfileName) -> Result<Deletion, DeleteError> {
    refuse_links(roots, name).map_err(|_| DeleteError::Link)?;
    let dir = roots.data.join(super::storage_key_of(Some(name)));
    if std::fs::symlink_metadata(&dir).is_err() {
        return Err(DeleteError::Io(std::io::ErrorKind::NotFound.into()));
    }
    match crate::support::instance::lock(&lock_path(roots, Some(name))) {
        Ok(Some(file)) => Ok(Deletion {
            _lock: file,
            roots: roots.clone(),
            name: name.clone(),
            retired: Vec::new(),
        }),
        Ok(None) => Err(DeleteError::Running),
        Err(error) => Err(DeleteError::Io(error)),
    }
}

impl Deletion {
    pub(crate) fn name(&self) -> &ProfileName {
        &self.name
    }

    /// Moves each of the profile's directories aside under a non-profile name. A rename is one step
    /// on one file system. If one fails, the earlier ones move back and the profile is unchanged.
    pub(crate) fn retire(&mut self) -> Result<(), DeleteError> {
        use rand::distr::{Alphanumeric, SampleString};
        refuse_links(&self.roots, &self.name).map_err(|_| DeleteError::Link)?;
        let mark = Alphanumeric.sample_string(&mut rand::rng(), 8);
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        for dir in self.roots.dirs_of(&self.name) {
            if std::fs::symlink_metadata(&dir).is_err() {
                continue;
            }
            let aside = dir.with_file_name(format!("{GONE}{}-{mark}", self.name));
            if let Err(error) = std::fs::rename(&dir, &aside) {
                for (from, to) in moved.into_iter().rev() {
                    crate::logging::warn_err(
                        "failed to move profile directory back",
                        std::fs::rename(&to, &from),
                    );
                }
                return Err(DeleteError::Io(error));
            }
            moved.push((dir, aside));
        }
        self.retired = moved.into_iter().map(|(_, aside)| aside).collect();
        // A new profile with this name must not become the default.
        if default_mark(&self.roots).as_ref() == Some(&self.name) {
            crate::logging::warn_err(
                "failed to clear default profile",
                set_default(&self.roots, None),
            );
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<(), DeleteError> {
        let mut first = Ok(());
        for dir in &self.retired {
            match remove_gone(dir) {
                // Another sweep already removed it.
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    first = first.and(Err(DeleteError::Io(error)));
                }
                _ => {}
            }
        }
        first
    }
}

fn remove_gone(path: &Path) -> std::io::Result<()> {
    let kind = std::fs::symlink_metadata(path)?.file_type();
    if kind.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

// A sweep waits this long before removing a moved-aside directory. A delete in another process
// moves its directories back if a later one fails to move.
const GONE_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(60);

pub(crate) fn sweep(roots: &Roots) {
    sweep_older_than(roots, GONE_MIN_AGE);
}

// Time since the entry was moved aside. A rename updates the change time and leaves the modified
// time. An unreadable or future time gives zero and keeps the entry.
#[cfg(unix)]
fn age_of(metadata: &std::fs::Metadata) -> std::time::Duration {
    use std::os::unix::fs::MetadataExt;
    let nanos = u32::try_from(metadata.ctime_nsec()).unwrap_or(0);
    let changed = u64::try_from(metadata.ctime()).map_or(std::time::UNIX_EPOCH, |secs| {
        std::time::UNIX_EPOCH + std::time::Duration::new(secs, nanos)
    });
    std::time::SystemTime::now()
        .duration_since(changed)
        .unwrap_or_default()
}

// Windows has no change time, so the modified time stands in.
#[cfg(not(unix))]
fn age_of(metadata: &std::fs::Metadata) -> std::time::Duration {
    metadata
        .modified()
        .ok()
        .and_then(|changed| std::time::SystemTime::now().duration_since(changed).ok())
        .unwrap_or_default()
}

fn sweep_older_than(roots: &Roots, min_age: std::time::Duration) {
    let parents = [
        roots.profiles_dir(),
        roots.cache.join(crate::config::APP_ID).join(PROFILES),
        roots.config.join(crate::config::APP_ID).join(PROFILES),
        roots.config.join("breve").join(PROFILES),
    ];
    for parent in parents {
        let Ok(entries) = std::fs::read_dir(&parent) else {
            continue;
        };
        for entry in entries.flatten() {
            let moved_aside = entry.file_name().to_string_lossy().starts_with(GONE);
            let old_enough = entry
                .metadata()
                .is_ok_and(|metadata| age_of(&metadata) >= min_age);
            if moved_aside && old_enough {
                crate::logging::warn_err(
                    "failed to remove deleted profile directory",
                    remove_gone(&entry.path()),
                );
            }
        }
    }
}

#[cfg(test)]
fn delete(roots: &Roots, name: &ProfileName) -> Result<(), DeleteError> {
    let mut deletion = begin_delete(roots, name)?;
    deletion.retire()?;
    deletion.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots(dir: &Path) -> Roots {
        Roots {
            data: dir.join("data"),
            cache: dir.join("cache"),
            config: dir.join("config"),
        }
    }

    fn name(text: &str) -> ProfileName {
        ProfileName::parse(text).unwrap().named().unwrap()
    }

    #[test]
    fn new_profile_listed_with_label() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let entry = create(&roots, "Work Mail", false).unwrap();
        assert_eq!(entry.name.as_str(), "work_mail");
        let second = create(&roots, "work mail", true).unwrap();
        assert_eq!(second.name.as_str(), "work_mail_2");
        let listed = list(&roots);
        assert_eq!(listed, vec![entry, second]);
        assert!(listed[1].isolated);
    }

    #[test]
    fn chosen_default_persists_until_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        assert_eq!(default_name(&roots), None);
        set_default(&roots, None).unwrap();
        let work = create(&roots, "Work", false).unwrap().name;
        set_default(&roots, Some(&work)).unwrap();
        assert_eq!(default_name(&roots), Some(work.clone()));
        assert_eq!(list(&roots).len(), 1, "mark isn't a profile");
        set_default(&roots, None).unwrap();
        assert_eq!(default_name(&roots), None);
        set_default(&roots, Some(&work)).unwrap();
        delete(&roots, &work).unwrap();
        assert_eq!(default_name(&roots), None, "deleted default is unnamed");
        create(&roots, "Work", false).unwrap();
        assert_eq!(default_name(&roots), None, "old mark gone");
        std::fs::write(roots.profiles_dir().join(DEFAULT_FILE), b"../x").unwrap();
        assert_eq!(default_name(&roots), None);
    }

    #[test]
    fn deleting_other_profile_keeps_default() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let work = create(&roots, "Work", false).unwrap().name;
        let home = create(&roots, "Home", false).unwrap().name;
        set_default(&roots, Some(&work)).unwrap();
        delete(&roots, &home).unwrap();
        assert_eq!(default_name(&roots), Some(work));
    }

    #[test]
    fn create_rejects_unusable_labels() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            create(&roots(dir.path()), "  \n", false),
            Err(CreateError::NoName)
        ));
        assert!(matches!(
            create(&roots(dir.path()), "日本", false),
            Err(CreateError::NoName)
        ));
    }

    #[test]
    fn list_skips_non_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let base = roots.profiles_dir();
        std::fs::create_dir_all(base.join("good")).unwrap();
        std::fs::create_dir_all(base.join("Upper")).unwrap();
        std::fs::create_dir_all(base.join("..hidden")).unwrap();
        std::fs::write(base.join("afile"), b"").unwrap();
        std::os::unix::fs::symlink(dir.path(), base.join("alink")).unwrap();
        let names: Vec<_> = list(&roots)
            .into_iter()
            .map(|e| e.name.to_string())
            .collect();
        assert_eq!(names, ["good"]);
    }

    #[test]
    fn open_creates_private_isolated_directory() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let profile = open(&roots, name("work"), true, true).unwrap();
        assert!(profile.isolated());
        let made = roots.data.join(profile.storage_key());
        let bits = std::fs::metadata(&made).unwrap().permissions().mode();
        assert_eq!(bits & 0o777, 0o700);
        assert!(open(&roots, name("work"), false, false).unwrap().isolated());
    }

    #[test]
    fn isolated_on_shared_profile_errors() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        assert!(!open(&roots, name("work"), true, false).unwrap().isolated());
        assert!(matches!(
            open(&roots, name("work"), true, true),
            Err(SelectError::AlreadyShares)
        ));
    }

    #[test]
    fn open_and_delete_stop_at_symlink() {
        for pick in 0..4 {
            let dir = tempfile::tempdir().unwrap();
            let outside = tempfile::tempdir().unwrap();
            let roots = roots(dir.path());
            let target = roots.dirs_of(&name("work"))[pick].clone();
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(outside.path(), &target).unwrap();
            assert!(
                matches!(
                    open(&roots, name("work"), true, false),
                    Err(SelectError::Link(_))
                ),
                "root {pick}"
            );
            assert!(matches!(
                delete(&roots, &name("work")),
                Err(DeleteError::Link)
            ));
            assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn linked_profiles_dir_blocks_open() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let app = roots.data.join(crate::config::APP_ID);
        std::fs::create_dir_all(&app).unwrap();
        std::os::unix::fs::symlink(outside.path(), app.join(PROFILES)).unwrap();
        assert!(matches!(
            open(&roots, name("work"), true, false),
            Err(SelectError::Link(_))
        ));
    }

    #[test]
    fn label_read_capped_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(LABEL_FILE), "Work\nExec=x".repeat(500)).unwrap();
        let label = read_label(dir.path()).unwrap();
        assert!(!label.contains('\n'));
        assert!(label.chars().count() <= 64);
    }

    #[test]
    fn delete_waits_for_instance_spares_default() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let work = name("work");
        open(&roots, work.clone(), true, false).unwrap();
        for each in roots.dirs_of(&work) {
            std::fs::create_dir_all(&each).unwrap();
            std::fs::write(each.join("x"), b"x").unwrap();
        }
        let default_file = roots.data.join(crate::config::APP_ID).join("drafts.json");
        std::fs::write(&default_file, b"{}").unwrap();
        let settings = roots.config.join("breve").join("settings.keyfile");
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        std::fs::write(&settings, b"").unwrap();

        let running = crate::support::instance::lock(&lock_path(&roots, Some(&work)))
            .unwrap()
            .unwrap();
        assert!(matches!(delete(&roots, &work), Err(DeleteError::Running)));
        assert!(roots.dirs_of(&work).iter().all(|d| d.exists()));
        drop(running);

        let mut deletion = begin_delete(&roots, &work).unwrap();
        assert!(
            crate::support::instance::lock(&lock_path(&roots, Some(&work)))
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            begin_delete(&roots, &work),
            Err(DeleteError::Running)
        ));
        deletion.retire().unwrap();
        // Moved aside, the profile leaves the list and `--profile` can't open it.
        assert!(list(&roots).is_empty());
        assert!(open(&roots, work.clone(), false, false).is_err());
        deletion.finish().unwrap();
        assert!(roots.dirs_of(&work).iter().all(|d| !d.exists()));
        assert!(default_file.exists() && settings.exists());
        assert!(list(&roots).is_empty());
    }

    #[test]
    fn open_unknown_name_lists_known() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        match open(&roots, name("missing"), false, false) {
            Err(SelectError::Unknown { name, known }) => {
                assert_eq!(name, "missing");
                assert!(known.is_empty());
            }
            other => panic!("{other:?}"),
        }
        assert!(!roots.data.exists());
        open(&roots, name("work"), true, false).unwrap();
        assert!(open(&roots, name("work"), false, false).is_ok());
        match open(&roots, name("missing"), false, false) {
            Err(SelectError::Unknown { known, .. }) => assert_eq!(known, ["work"]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn failed_retire_rolls_back_moves() {
        use std::os::unix::fs::PermissionsExt;
        if !crate::test_support::mode_bits_bind() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let work = name("work");
        open(&roots, work.clone(), true, false).unwrap();
        for each in roots.dirs_of(&work) {
            std::fs::create_dir_all(&each).unwrap();
        }
        // The cache parent refuses a rename, so the data directory, moved first, must come back.
        let cache_parent = roots.dirs_of(&work)[1].parent().unwrap().to_path_buf();
        std::fs::set_permissions(&cache_parent, std::fs::Permissions::from_mode(0o555)).unwrap();
        let mut deletion = begin_delete(&roots, &work).unwrap();
        let failed = deletion.retire();
        std::fs::set_permissions(&cache_parent, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(failed, Err(DeleteError::Io(_))));
        assert!(roots.dirs_of(&work).iter().all(|d| d.exists()));
        drop(deletion);
        assert_eq!(list(&roots).len(), 1);
    }

    #[test]
    fn sweep_finishes_failed_removal() {
        use std::os::unix::fs::PermissionsExt;
        if !crate::test_support::mode_bits_bind() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let work = name("work");
        open(&roots, work.clone(), true, false).unwrap();
        let data = roots.dirs_of(&work)[0].clone();
        let stuck = data.join("stuck");
        std::fs::create_dir_all(&stuck).unwrap();
        std::fs::write(stuck.join("file"), b"x").unwrap();
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o555)).unwrap();

        let mut deletion = begin_delete(&roots, &work).unwrap();
        deletion.retire().unwrap();
        let aside = deletion.retired[0].clone();
        assert!(deletion.finish().is_err(), "the read-only folder stays");
        assert!(roots.dirs_of(&work).iter().all(|d| !d.exists()));
        assert!(aside.exists());
        std::fs::set_permissions(aside.join("stuck"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        assert!(list(&roots).is_empty());
        assert!(aside.exists(), "fresh leftover stays");
        sweep_older_than(&roots, std::time::Duration::ZERO);
        assert!(!aside.exists());
    }

    #[test]
    fn sweep_spares_recent_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let parent = roots.profiles_dir();
        let fresh = parent.join(format!("{GONE}work-abc"));
        let other = parent.join("work");
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::create_dir_all(&other).unwrap();

        sweep(&roots);
        assert!(fresh.exists(), "under a minute old");
        assert!(other.exists());

        sweep_older_than(&roots, std::time::Duration::ZERO);
        assert!(!fresh.exists());
        assert!(other.exists());
    }

    #[test]
    fn entry_age_counts_last_change() {
        let dir = tempfile::tempdir().unwrap();
        let metadata = std::fs::metadata(dir.path()).unwrap();
        assert!(age_of(&metadata) < std::time::Duration::from_secs(60));
    }

    #[test]
    fn delete_missing_profile_errors() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        assert!(matches!(
            delete(&roots, &name("ghost")),
            Err(DeleteError::Io(_))
        ));
        assert!(!roots.data.exists());
    }

    #[test]
    fn default_lock_path_in_data_dir() {
        let roots = roots(Path::new("/r"));
        assert_eq!(
            lock_path(&roots, None),
            Path::new("/r/data")
                .join(crate::config::APP_ID)
                .join("instance.lock")
        );
    }

    #[test]
    fn rename_updates_label_not_name() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let entry = create(&roots, "Work", true).unwrap();
        let renamed = rename(&roots, &entry.name, "  Office \n").unwrap();
        assert_eq!(renamed.name, entry.name);
        assert_eq!(renamed.label.as_deref(), Some("Office"));
        assert!(renamed.isolated);
        assert_eq!(list(&roots), vec![renamed]);
    }

    #[test]
    fn rename_accepts_non_latin_label() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let entry = create(&roots, "Work", false).unwrap();
        let renamed = rename(&roots, &entry.name, "日本").unwrap();
        assert_eq!(renamed.label.as_deref(), Some("日本"));
    }

    #[test]
    fn rename_rejects_blank_label() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let entry = create(&roots, "Work", false).unwrap();
        assert!(matches!(
            rename(&roots, &entry.name, " \n "),
            Err(RenameError::NoName)
        ));
        assert_eq!(list(&roots), vec![entry]);
    }

    #[test]
    fn rename_missing_profile_reports_missing() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        assert!(matches!(
            rename(&roots, &name("ghost"), "Ghost"),
            Err(RenameError::Missing)
        ));
        assert!(list(&roots).is_empty());
        assert!(!roots.data.join(storage_key_of_named("ghost")).exists());
    }

    #[test]
    fn rename_stops_at_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let target = roots.dirs_of(&name("work"))[0].clone();
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(outside.path(), &target).unwrap();
        assert!(matches!(
            rename(&roots, &name("work"), "Office"),
            Err(RenameError::Link)
        ));
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn half_written_label_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let entry = create(&roots, "Work", false).unwrap();
        let profile_dir = roots.data.join(storage_key_of_named("work"));
        let staging = profile_dir.join(format!(
            "{}label{}",
            crate::support::paths::STAGING_PREFIX,
            crate::support::paths::STAGING_SUFFIX
        ));
        std::fs::write(&staging, b"Ren").unwrap();

        let listed = list(&roots);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, entry.name);
        assert_eq!(listed[0].label.as_deref(), Some("Work"));
    }

    #[test]
    fn unlabeled_folder_survives_create() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let stopped = roots.data.join(storage_key_of_named("work"));
        std::fs::create_dir_all(&stopped).unwrap();
        std::fs::write(stopped.join("data"), b"store").unwrap();

        assert_eq!(list(&roots).len(), 1);
        let entry = create(&roots, "Work", false).unwrap();
        assert_ne!(entry.name, name("work"));
        assert_eq!(std::fs::read(stopped.join("data")).unwrap(), b"store");
    }

    fn storage_key_of_named(text: &str) -> PathBuf {
        crate::profile::storage_key_of(Some(&name(text)))
    }
}
