//! Per-profile account file with the user ID and homeserver, and no secrets.
//! Other processes route a Matrix URI by it, without the keyring or session store.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::store::Roots;
use super::ProfileName;

const ACCOUNT_FILE: &str = "account.json";
const ACCOUNT_FILE_MAX: u64 = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Account {
    pub(crate) user_id: String,
    pub(crate) homeserver: String,
}

impl Account {
    /// `None` if the user ID doesn't parse.
    pub(crate) fn server(&self) -> Option<String> {
        let user = matrix_sdk::ruma::UserId::parse(&self.user_id).ok()?;
        Some(user.server_name().to_string())
    }
}

fn path(roots: &Roots, name: Option<&ProfileName>) -> PathBuf {
    roots
        .data
        .join(super::storage_key_of(name))
        .join(ACCOUNT_FILE)
}

/// Written at each session start.
pub(crate) fn write(
    roots: &Roots,
    name: Option<&ProfileName>,
    account: &Account,
) -> std::io::Result<()> {
    let path = path(roots, name);
    if let Some(dir) = path.parent() {
        // The mode applies to a new directory only. The profile's own directory keeps its mode.
        crate::support::paths::private_dir_builder()
            .recursive(true)
            .create(dir)?;
    }
    let text = serde_json::to_vec(account).map_err(std::io::Error::other)?;
    crate::support::paths::write_private(&path, &text)
}

pub(crate) fn read(roots: &Roots, name: Option<&ProfileName>) -> Option<Account> {
    use std::io::Read;
    let file = std::fs::File::open(path(roots, name)).ok()?;
    let mut text = Vec::new();
    // Reading one byte past the limit tells a file that is too large from one that fits.
    file.take(ACCOUNT_FILE_MAX + 1)
        .read_to_end(&mut text)
        .ok()?;
    if text.len() as u64 > ACCOUNT_FILE_MAX {
        return None;
    }
    serde_json::from_slice(&text).ok()
}

/// Removed at sign-out. Deleting the profile removes it too.
pub(crate) fn remove(roots: &Roots, name: Option<&ProfileName>) -> std::io::Result<()> {
    crate::support::files::remove_if_present(&path(roots, name))
}

/// The default profile and each listed profile, with each one's account.
pub(crate) fn all(roots: &Roots) -> Vec<(Option<ProfileName>, Account)> {
    std::iter::once(None)
        .chain(
            super::store::list(roots)
                .into_iter()
                .map(|entry| Some(entry.name)),
        )
        .filter_map(|name| {
            let account = read(roots, name.as_ref())?;
            Some((name, account))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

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

    fn account(user: &str) -> Account {
        Account {
            user_id: user.to_owned(),
            homeserver: "https://matrix.work.example/".to_owned(),
        }
    }

    #[test]
    fn account_record_round_trips_privately() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let work = name("work");
        super::super::store::open(&roots, work.clone(), true, false).unwrap();
        assert_eq!(read(&roots, Some(&work)), None);
        write(&roots, Some(&work), &account("@me:work.example")).unwrap();
        assert_eq!(read(&roots, Some(&work)), Some(account("@me:work.example")));
        let mode = std::fs::metadata(path(&roots, Some(&work)))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(read(&roots, None), None, "default has its own");
        remove(&roots, Some(&work)).unwrap();
        assert_eq!(read(&roots, Some(&work)), None);
        remove(&roots, Some(&work)).unwrap();
    }

    #[test]
    fn server_comes_from_user_id() {
        assert_eq!(
            account("@me:work.example:8448").server().as_deref(),
            Some("work.example:8448")
        );
        assert_eq!(account("not an id").server(), None);
    }

    #[test]
    fn bad_record_reads_none() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let file = path(&roots, None);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"{not json").unwrap();
        assert_eq!(read(&roots, None), None);
        let big = format!(
            r#"{{"user_id":"@a:b.org","homeserver":"{}"}}"#,
            "x".repeat(10_000)
        );
        std::fs::write(&file, big).unwrap();
        assert_eq!(read(&roots, None), None);
    }

    #[test]
    fn all_lists_profiles_with_accounts() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        for each in ["work", "club"] {
            super::super::store::open(&roots, name(each), true, false).unwrap();
        }
        write(&roots, None, &account("@me:home.org")).unwrap();
        write(&roots, Some(&name("work")), &account("@me:work.example")).unwrap();
        let found = all(&roots);
        assert_eq!(
            found,
            vec![
                (None, account("@me:home.org")),
                (Some(name("work")), account("@me:work.example")),
            ]
        );
    }

    #[test]
    fn deleting_profile_removes_record() {
        let dir = tempfile::tempdir().unwrap();
        let roots = roots(dir.path());
        let work = name("work");
        super::super::store::open(&roots, work.clone(), true, false).unwrap();
        write(&roots, Some(&work), &account("@me:work.example")).unwrap();
        let mut deletion = super::super::store::begin_delete(&roots, &work).unwrap();
        deletion.retire().unwrap();
        deletion.finish().unwrap();
        assert!(!path(&roots, Some(&work)).exists());
        assert!(all(&roots).is_empty());
    }
}
