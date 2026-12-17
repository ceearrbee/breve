//! The password of Breve's keyring file on macOS: one item of the login keychain.

use security_framework::os::macos::keychain::SecKeychain;

const ACCOUNT: &str = "keyring file";
// `errSecDuplicateItem` and `errSecItemNotFound`.
const DUPLICATE: i32 = -25299;
const NOT_FOUND: i32 = -25300;

// Held while the keychain asks the user, so a retry waits and doesn't open a second prompt.
static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

// Reads the password, or makes one on first use.
pub(crate) async fn password() -> std::io::Result<oo7::Secret> {
    let asking = ASKING.lock().await;
    super::runtime::spawn_blocking_tokio(move || {
        let _asking = asking;
        password_in(&SecKeychain::default()?)
    })
    .await
    .map_err(std::io::Error::other)?
    .map_err(std::io::Error::other)
}

fn password_in(keychain: &SecKeychain) -> security_framework::base::Result<oo7::Secret> {
    let find = || {
        keychain
            .find_generic_password(crate::config::APP_ID, ACCOUNT)
            .map(|(password, _)| oo7::Secret::blob(&*password))
    };
    match find() {
        Err(error) if error.code() == NOT_FOUND => {}
        found => return found,
    }
    let new = oo7::Secret::blob(rand::random::<[u8; 32]>());
    match keychain.add_generic_password(crate::config::APP_ID, ACCOUNT, new.as_bytes()) {
        Ok(()) => Ok(new),
        // Another profile's process added one first.
        Err(error) if error.code() == DUPLICATE => find(),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use security_framework::os::macos::keychain::CreateOptions;

    fn keychain_in(dir: &tempfile::TempDir) -> SecKeychain {
        CreateOptions::new()
            .password("test")
            .create(dir.path().join("test.keychain"))
            .expect("a keychain")
    }

    #[test]
    fn password_made_once() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = keychain_in(&dir);
        let first = password_in(&keychain).unwrap();
        assert_eq!(first.as_bytes().len(), 32);
        assert_eq!(password_in(&keychain).unwrap(), first);
        let other = tempfile::tempdir().unwrap();
        assert_ne!(password_in(&keychain_in(&other)).unwrap(), first);
    }

    #[test]
    fn racing_first_uses_agree() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.keychain");
        keychain_in(&dir);
        let start = std::sync::Barrier::new(8);
        let found: Vec<_> = std::thread::scope(|scope| {
            let racers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let keychain = SecKeychain::open(&path).unwrap();
                        start.wait();
                        password_in(&keychain).unwrap()
                    })
                })
                .collect();
            racers.into_iter().map(|r| r.join().unwrap()).collect()
        });
        assert!(found.iter().all(|password| *password == found[0]));
    }

    #[test]
    fn locked_keychain_keeps_password() {
        let dir = tempfile::tempdir().unwrap();
        let mut keychain = keychain_in(&dir);
        let first = password_in(&keychain).unwrap();
        let locked = std::process::Command::new("security")
            .arg("lock-keychain")
            .arg(dir.path().join("test.keychain"))
            .status();
        assert!(locked.unwrap().success());
        let quiet = SecKeychain::disable_user_interaction().unwrap();
        // `errSecInteractionNotAllowed`: told apart from an absent item, which makes a password.
        assert_eq!(password_in(&keychain).unwrap_err().code(), -25308);
        let found = keychain.find_generic_password(crate::config::APP_ID, ACCOUNT);
        assert_eq!(found.err().map(|error| error.code()), Some(-25308));
        drop(quiet);
        keychain.unlock(Some("test")).unwrap();
        assert_eq!(password_in(&keychain).unwrap(), first);
    }

    // A save gives up after 10 s and tries again. One that waits for a prompt holds no thread.
    #[tokio::test]
    async fn waiting_callers_hold_no_thread() {
        let _prompt = ASKING.lock().await;
        let wait = std::time::Duration::from_millis(50);
        for _ in 0..8 {
            assert!(tokio::time::timeout(wait, password()).await.is_err());
        }
        let free = crate::support::runtime::spawn_blocking_tokio(|| ());
        assert!(tokio::time::timeout(wait * 20, free).await.is_ok());
    }
}
