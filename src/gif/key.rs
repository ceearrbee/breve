//! The user's GIF key: where it is kept and which key a search uses.
//! The key is a credential. It goes to the keyring and never reaches a log.

use crate::support::generation::SharedGeneration;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use super::provider::{Provider, PROVIDERS};

// The keyring key of each provider, by id, after [`load`] or [`save`].
static STORED: Mutex<BTreeMap<&'static str, String>> = Mutex::new(BTreeMap::new());

// Keys from the environment and from a file.
type FixedKeys = (Option<String>, Option<String>);

static FIXED_KEYS: OnceLock<BTreeMap<&'static str, FixedKeys>> = OnceLock::new();

// The key a search uses: the environment, then the keyring, then the file,
// then the build. A blank key counts as no key.
fn pick_key(
    env: Option<&str>,
    stored: Option<&str>,
    file: Option<&str>,
    baked: Option<&str>,
) -> Option<String> {
    [env, stored, file, baked]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|key| !key.is_empty())
        .map(str::to_owned)
}

/// The key of `provider`, or `None`. A key saved in Settings applies at once, with no restart.
pub(crate) fn api_key(provider: &Provider) -> Option<String> {
    let fixed = FIXED_KEYS.get_or_init(|| {
        PROVIDERS
            .iter()
            .map(|p| (p.id, (std::env::var(p.env_var).ok(), file_key(p))))
            .collect()
    });
    let (env, file) = fixed.get(provider.id)?;
    pick_key(
        env.as_deref(),
        stored(provider).as_deref(),
        file.as_deref(),
        super::baked::key(provider.env_var).as_deref(),
    )
}

/// Whether this build has a baked-in key for `provider`. A key the user adds replaces it.
pub(crate) fn baked(provider: &Provider) -> bool {
    super::baked::key(provider.env_var).is_some()
}

// The key in a key file in the working directory (development only) or the config directory.
fn file_key(provider: &Provider) -> Option<String> {
    let mut candidates = Vec::new();
    // A released binary doesn't control its working directory.
    if crate::config::PROFILE == "development" {
        candidates.push(std::path::PathBuf::from(provider.dev_file));
    }
    candidates.push(
        crate::support::paths::shared_dir(&crate::support::paths::config_root())
            .join(provider.config_file),
    );
    candidates
        .into_iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .map(|contents| contents.trim().to_owned())
        .find(|key| !key.is_empty())
}

pub(crate) fn stored(provider: &Provider) -> Option<String> {
    STORED
        .lock()
        .ok()
        .and_then(|stored| stored.get(provider.id).cloned())
}

// Counts the saves so far, so a load that a later save overtook doesn't store its value.
static SAVES: SharedGeneration = SharedGeneration::new();

// Calls [`remember`] with the `key` of a load that started after `saves` saves. A save during
// the read has a newer key, so nothing is stored then.
fn remember_loaded(provider: &Provider, key: Option<String>, saves: u64) {
    if SAVES.is_current(saves) {
        remember(provider, key);
    }
}

fn remember(provider: &Provider, key: Option<String>) {
    if let Ok(mut stored) = STORED.lock() {
        match key.filter(|key| !key.trim().is_empty()) {
            Some(key) => stored.insert(provider.id, key),
            None => stored.remove(provider.id),
        };
    }
}

/// Reads each provider's key from the keyring into memory. Run it on the tokio runtime. If one
/// provider fails, the others still load and the first failure is returned.
pub(crate) async fn load() -> Result<(), String> {
    let mut failure = None;
    for provider in PROVIDERS {
        let saves = SAVES.current();
        match read(provider).await {
            Ok(key) => remember_loaded(provider, key, saves),
            Err(error) => {
                failure.get_or_insert(error);
            }
        }
    }
    failure.map_or(Ok(()), Err)
}

/// Keeps `key` of `provider` in the keyring. A blank `key` deletes the key there.
/// Run it on the tokio runtime.
pub(crate) async fn save(provider: &Provider, key: &str) -> Result<(), String> {
    let key = key.trim();
    save_through(provider, key, write(provider, key)).await
}

// Like [`save`], with the keyring write passed in as the `written` future, which runs only
// when awaited.
async fn save_through(
    provider: &Provider,
    key: &str,
    written: impl std::future::Future<Output = Result<(), String>>,
) -> Result<(), String> {
    // Counted before and after the write. A load that overlaps either edge can read the old key,
    // and its value is refused.
    SAVES.bump();
    let written = written.await;
    SAVES.bump();
    written?;
    remember(provider, Some(key.to_owned()));
    Ok(())
}

fn attributes(provider: &Provider) -> std::collections::HashMap<&'static str, &'static str> {
    std::collections::HashMap::from([
        ("application", crate::config::APP_ID),
        ("type", provider.keyring_type),
    ])
}

async fn read(provider: &Provider) -> Result<Option<String>, String> {
    let keyring = crate::profile::keyring::open()
        .await
        .map_err(|error| error.to_string())?;
    let items = crate::profile::keyring::search(
        &keyring,
        attributes(provider),
        crate::profile::keyring::Scope::Shared,
    )
    .await
    .map_err(|error| error.to_string())?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    let secret = item.secret().await.map_err(|error| error.to_string())?;
    Ok(Some(String::from_utf8_lossy(&secret).into_owned()))
}

async fn write(provider: &Provider, key: &str) -> Result<(), String> {
    let keyring = crate::profile::keyring::open()
        .await
        .map_err(|error| error.to_string())?;
    if key.is_empty() {
        crate::profile::keyring::delete(
            &keyring,
            attributes(provider),
            crate::profile::keyring::Scope::Shared,
        )
        .await
    } else {
        crate::profile::keyring::store(
            &keyring,
            provider.keyring_label,
            attributes(provider),
            key.as_bytes(),
            crate::profile::keyring::Scope::Shared,
        )
        .await
    }
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_load_does_not_overwrite_save() {
        let provider = &PROVIDERS[0];
        let before = SAVES.current();
        remember(provider, Some("saved".to_owned()));
        SAVES.bump();
        remember_loaded(provider, None, before);
        assert_eq!(stored(provider).as_deref(), Some("saved"));
        remember_loaded(provider, Some("loaded".to_owned()), before + 1);
        assert_eq!(stored(provider).as_deref(), Some("loaded"));
        remember(provider, None);
    }

    #[tokio::test]
    async fn save_survives_load_during_write() {
        let provider = &PROVIDERS[0];
        let started = std::cell::Cell::new(None);
        let written = async {
            started.set(Some(SAVES.current()));
            Ok(())
        };
        save_through(provider, "saved", written)
            .await
            .expect("the write succeeds");
        let started = started.get().expect("the write ran");
        remember_loaded(provider, Some("before".to_owned()), started);
        assert_eq!(stored(provider).as_deref(), Some("saved"));
        remember(provider, None);
    }

    #[test]
    fn fixed_keys_are_read_once() {
        let first = api_key(&super::super::provider::GIPHY);
        let fixed = FIXED_KEYS.get().expect("the answer was not kept");
        assert_eq!(fixed.len(), PROVIDERS.len());
        assert_eq!(first, api_key(&super::super::provider::GIPHY));
    }

    #[test]
    fn each_source_outranks_next() {
        assert_eq!(
            pick_key(Some("env"), Some("kept"), Some("file"), Some("baked")).as_deref(),
            Some("env")
        );
        assert_eq!(
            pick_key(None, Some("kept"), Some("file"), Some("baked")).as_deref(),
            Some("kept")
        );
        assert_eq!(
            pick_key(None, None, Some("file"), Some("baked")).as_deref(),
            Some("file")
        );
        assert_eq!(
            pick_key(None, None, None, Some("baked")).as_deref(),
            Some("baked")
        );
        assert_eq!(pick_key(None, None, None, None), None);
    }

    #[test]
    fn blank_key_is_no_key() {
        assert_eq!(
            pick_key(Some("  "), Some(""), Some("\n"), Some(" baked ")).as_deref(),
            Some("baked")
        );
        assert_eq!(pick_key(Some(" \t"), None, None, Some(" ")), None);
        assert_eq!(
            pick_key(Some(" key\n"), None, None, None).as_deref(),
            Some("key")
        );
    }
}
