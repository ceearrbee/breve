//! Web data of one account's widgets, in one directory per account. A widget login survives a
//! restart and no other account sees it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Directory name for `user_id`. ASCII letters and digits stay and every other byte (`_` too)
/// becomes `_` plus two hex digits. Names are unique and never hold `/`, `.` or `..`. An empty ID
/// gets `_`, which keeps it from being the parent directory.
pub(crate) fn account_dir_name(user_id: &str) -> String {
    if user_id.is_empty() {
        return "_".to_owned();
    }
    let mut name = String::with_capacity(user_id.len());
    for byte in user_id.bytes() {
        if byte.is_ascii_alphanumeric() {
            name.push(char::from(byte));
        } else {
            let _ = write!(name, "_{byte:02x}");
        }
    }
    name
}

pub(crate) fn dirs(data_root: &Path, cache_root: &Path, user_id: &str) -> (PathBuf, PathBuf) {
    let name = account_dir_name(user_id);
    (
        data_root.join("widgets").join(&name),
        cache_root.join("widgets").join(name),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Store {
    Account,
    /// Memory only, for the life of the page.
    Nothing,
}

/// `token_in_address` means the URL contains a secret that a disk cache would keep.
pub(crate) fn store_for(token_in_address: bool) -> Store {
    if token_in_address {
        Store::Nothing
    } else {
        Store::Account
    }
}

/// Cookie file of a session whose data is in `data`. A widget sign-in needs it; `WebKit` keeps no
/// cookie on disk until it has one.
pub(crate) fn cookie_file(data: &Path) -> PathBuf {
    data.join("cookies.sqlite")
}

/// Deletes the data and cache directory of `user_id`'s widgets at sign-out. A missing directory
/// isn't a failure. The first failure is returned.
pub(crate) fn forget(data_root: &Path, cache_root: &Path, user_id: &str) -> std::io::Result<()> {
    let (data, cache) = dirs(data_root, cache_root, user_id);
    let mut first = Ok(());
    for dir in [data, cache] {
        match std::fs::remove_dir_all(&dir) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                first = first.and(Err(error));
            }
            _ => {}
        }
    }
    first
}

#[cfg(test)]
mod tests {

    #[test]
    fn cookies_live_in_account_data() {
        let (data, _) = dirs(Path::new("/d"), Path::new("/c"), "@alice:example.org");
        assert!(cookie_file(&data).starts_with(&data));
    }
    use super::*;

    #[test]
    fn token_in_url_stores_nothing() {
        assert_eq!(store_for(true), Store::Nothing);
        assert_eq!(store_for(false), Store::Account);
    }

    #[test]
    fn forget_deletes_only_account_directories() {
        let data = tempfile::tempdir().expect("a data root");
        let cache = tempfile::tempdir().expect("a cache root");
        let (alice_data, alice_cache) = dirs(data.path(), cache.path(), "@alice:example.org");
        let (bob_data, bob_cache) = dirs(data.path(), cache.path(), "@bob:example.org");
        for dir in [&alice_data, &alice_cache, &bob_data, &bob_cache] {
            std::fs::create_dir_all(dir.join("inner")).expect("a directory");
            std::fs::write(dir.join("inner/cookies"), b"x").expect("a file");
        }
        forget(data.path(), cache.path(), "@alice:example.org").expect("deleted");
        assert!(!alice_data.exists() && !alice_cache.exists());
        assert!(bob_data.join("inner/cookies").exists());
        assert!(bob_cache.join("inner/cookies").exists());
        assert!(data.path().join("widgets").exists());
    }

    #[test]
    fn forget_without_directories_succeeds() {
        let data = tempfile::tempdir().expect("a data root");
        let cache = tempfile::tempdir().expect("a cache root");
        assert!(forget(data.path(), cache.path(), "@alice:example.org").is_ok());
    }

    #[test]
    fn user_id_becomes_safe_name() {
        assert_eq!(
            account_dir_name("@alice:example.org"),
            "_40alice_3aexample_2eorg"
        );
    }

    // The old rule turned every punctuation mark into `_`, giving these one name.
    #[test]
    fn punctuated_ids_get_distinct_dirs() {
        assert_ne!(
            account_dir_name("@a.b:example.org"),
            account_dir_name("@a_b:example.org")
        );
        assert_ne!(
            account_dir_name("@a_2eb:example.org"),
            account_dir_name("@a.b:example.org")
        );
        assert_ne!(account_dir_name("@a=b:x"), account_dir_name("@a/b:x"));
    }

    #[test]
    fn account_dir_name_has_no_separators() {
        for user in ["@../../etc:x", "..", ".", "/", ""] {
            let name = account_dir_name(user);
            assert!(!name.contains('/'), "{user}");
            assert!(!name.contains('.'), "{user}");
            assert!(!name.is_empty(), "{user}");
        }
        assert_eq!(account_dir_name(""), "_");
    }

    #[test]
    fn non_ascii_escaped_per_byte() {
        assert_eq!(account_dir_name("@é:x"), "_40_c3_a9_3ax");
    }

    #[test]
    fn accounts_get_own_directories() {
        let (data, cache) = dirs(Path::new("/d"), Path::new("/c"), "@alice:b");
        assert_eq!(data, Path::new("/d/widgets/_40alice_3ab"));
        assert_eq!(cache, Path::new("/c/widgets/_40alice_3ab"));
        let (other, _) = dirs(Path::new("/d"), Path::new("/c"), "@alice:c");
        assert_ne!(data, other);
    }
}
