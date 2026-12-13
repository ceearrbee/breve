//! Session login, storage and restore. Session, store path and passphrase go to the OS keyring
//! through [`oo7`], never plain to disk. A soft logout keeps the session for relogin.

#[cfg(windows)]
use crate::support::windows_keyring as oo7;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::registration::{
    ApplicationType, ClientMetadata, Localized, OAuthGrantType,
};
use matrix_sdk::authentication::oauth::{
    ClientId, ClientRegistrationData, OAuthError, OAuthSession, UserSession,
};
use matrix_sdk::authentication::{AuthSession, SessionTokens};
use matrix_sdk::config::RequestConfig;
use matrix_sdk::encryption::{BackupDownloadStrategy, EncryptionSettings};
use matrix_sdk::media::MediaRetentionPolicy;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::store::RoomLoadSettings;
use matrix_sdk::utils::local_server::LocalServerBuilder;
use matrix_sdk::utils::UrlOrQuery;
use matrix_sdk::SqliteStoreConfig;
use matrix_sdk::{Client, ClientBuilder, SessionChange};
use rand::distr::{Alphanumeric, SampleString};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use url::Url;

use crate::config::APP_ID;

// Logout and a rejected token clear it. Late tasks then send no request with a dead token.
static SESSION_ACTIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

mod cache_backup;
mod kind;
mod login;
mod other_profile;
mod parked;
mod password_reset;
mod probe;
mod profile;
mod relogin_oauth;
mod store_key;
mod tokens;

pub(crate) use kind::FailureKind;
pub(crate) use login::*;
pub(crate) use other_profile::{retains_keyring, sign_out_profile};
pub(crate) use password_reset::{
    begin_password_reset, finish_password_reset, PendingReset, ResetError,
};
pub(crate) use probe::{probe as probe_sign_in, SignInMethods};
pub(crate) use profile::{account_profile, AccountProfile};
pub(crate) use tokens::*;

pub(crate) fn set_session_active(active: bool) {
    // A new session advances the generation. Tasks begun between sessions then lose their writes.
    if active && !session_active() {
        crate::support::session_scope::advance();
    }
    SESSION_ACTIVE.store(active, std::sync::atomic::Ordering::Release);
}

pub(crate) fn session_active() -> bool {
    SESSION_ACTIVE.load(std::sync::atomic::Ordering::Acquire)
}

const KEYRING_ATTR_TYPE: &str = "matrix-session";
// Device display name at login, which other clients show in their session lists.
const DEVICE_NAME: &str = "Breve";
const PASSPHRASE_LEN: usize = 48;

#[derive(Debug, thiserror::Error)]
pub(crate) enum SessionError {
    #[error("matrix client error: {0}")]
    Sdk(#[from] matrix_sdk::Error),
    #[error("client build error: {0}")]
    Build(#[from] matrix_sdk::ClientBuildError),
    #[error("http error: {0}")]
    Http(#[from] matrix_sdk::HttpError),
    #[error("oauth error: {0}")]
    OAuth(#[from] OAuthError),
    #[error("keyring error: {0}")]
    Keyring(#[from] oo7::Error),
    #[error("malformed stored session: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("session storage i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("login completed without producing a session")]
    NoSession,
    #[error("browser login was canceled")]
    Cancelled,
    #[error("Breve could not open the sign-in page in a browser.")]
    NoBrowser,
    #[error("a saved session is on this device")]
    SavedSessionPresent,
    /// The proxy setting gives no client, and nothing goes out direct in its place.
    #[error("the proxy setting is not usable: {0}")]
    Proxy(String),
}

from_panicked!(SessionError, |panicked| Self::Sdk(panicked.into()));

// `OAuthSession` is not `Serialize`. This keeps the client ID and user session.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredOAuth {
    client_id: String,
    user: UserSession,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum StoredAuth {
    Matrix(MatrixSession),
    OAuth(StoredOAuth),
}

// Kept in the keyring; `Debug` never prints the passphrase or tokens.
#[derive(Clone, Serialize, Deserialize)]
struct StoredSession {
    homeserver: String,
    db_path: String,
    // Host and toolbox homes share the keyring, so the path is stored. `None` in older sessions.
    #[serde(default)]
    cache_path: Option<String>,
    passphrase: String,
    auth: StoredAuth,
}

impl std::fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let auth = match self.auth {
            StoredAuth::Matrix(_) => "Matrix",
            StoredAuth::OAuth(_) => "OAuth",
        };
        f.debug_struct("StoredSession")
            .field("homeserver", &self.homeserver)
            .field("auth", &auth)
            .finish_non_exhaustive()
    }
}

// `persist` writes it with the session so the next restore opens the same stores.
static CACHE_STORE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

// The stored path, or this home's for a session saved before the path was kept.
fn cache_store(stored: Option<&str>) -> PathBuf {
    stored.map_or_else(|| cache_dir().join("store"), PathBuf::from)
}

// An absolute path named `store` or `store-<hex>` with an app ID component, as the cache stores
// are. `.` or `..` segments are refused: the keyring item could be altered.
fn is_breve_cache_store(path: &std::path::Path) -> bool {
    let named = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name == "store"
                || name.strip_prefix("store-").is_some_and(|hex| {
                    !hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        });
    // `components` drops a `.` inside a path. The segments come from the text.
    let plain = !path
        .to_string_lossy()
        .split('/')
        .any(|segment| segment == "." || segment == "..");
    named
        && plain
        && path.is_absolute()
        && path
            .components()
            .any(|part| part.as_os_str() == std::ffi::OsStr::new(APP_ID))
}

fn remembered_cache_store() -> Option<String> {
    crate::support::locks::lock(&CACHE_STORE)
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
}

fn keyring_attributes() -> HashMap<&'static str, &'static str> {
    HashMap::from([("application", APP_ID), ("type", KEYRING_ATTR_TYPE)])
}

// Shown by Passwords and Keys. Lookup goes by the attributes, never by this name.
fn keyring_label(user_id: Option<&str>) -> String {
    user_id.map_or_else(|| "Breve".to_owned(), |user| format!("Breve ({user})"))
}

// A refresh token needs `handle_refresh_tokens`, or the first expired token ends the session.
fn has_refresh_token(auth: &StoredAuth) -> bool {
    match auth {
        StoredAuth::Matrix(session) => session.tokens.refresh_token.is_some(),
        StoredAuth::OAuth(oauth) => oauth.user.tokens.refresh_token.is_some(),
    }
}

fn session_can_refresh(tokens: Option<SessionTokens>) -> bool {
    tokens.is_some_and(|tokens| tokens.refresh_token.is_some())
}

fn session_dir() -> PathBuf {
    crate::support::paths::profile_dir(&crate::support::paths::data_root()).join("session")
}

fn cache_dir() -> PathBuf {
    crate::support::paths::profile_dir(&crate::support::paths::cache_root()).join("session")
}

fn random_passphrase() -> String {
    Alphanumeric.sample_string(&mut rand::rng(), PASSPHRASE_LEN)
}

// Use `Client::session`, never `matrix_auth().session()`, which returns a `MatrixSession` even for
// OAuth. The refresh would hit the legacy endpoint and fail.
fn stored_auth(client: &Client) -> Result<StoredAuth, SessionError> {
    match client.session() {
        Some(AuthSession::Matrix(session)) => Ok(StoredAuth::Matrix(session)),
        Some(AuthSession::OAuth(session)) => Ok(StoredAuth::OAuth(StoredOAuth {
            client_id: session.client_id.as_str().to_owned(),
            user: session.user,
        })),
        _ => Err(SessionError::NoSession),
    }
}

async fn persist(client: &Client, db_path: &str, passphrase: &str) -> Result<(), SessionError> {
    persist_tokens(client, db_path, passphrase)
        .await
        .map(|_written| ())
}

fn tokens_of(auth: &StoredAuth) -> SessionTokens {
    match auth {
        StoredAuth::Matrix(session) => session.tokens.clone(),
        StoredAuth::OAuth(oauth) => oauth.user.tokens.clone(),
    }
}

async fn persist_tokens(
    client: &Client,
    db_path: &str,
    passphrase: &str,
) -> Result<SessionTokens, SessionError> {
    let auth = stored_auth(client)?;
    let written = tokens_of(&auth);

    let stored = StoredSession {
        homeserver: client.homeserver().to_string(),
        db_path: db_path.to_owned(),
        cache_path: remembered_cache_store(),
        passphrase: passphrase.to_owned(),
        auth,
    };
    let secret = serde_json::to_vec(&stored)?;

    {
        let keyring = crate::profile::keyring::open().await?;
        crate::profile::keyring::store(
            &keyring,
            &keyring_label(client.user_id().map(AsRef::as_ref)),
            keyring_attributes(),
            secret,
            crate::profile::keyring::Scope::Own,
        )
        .await?;
    }
    Ok(written)
}

async fn read_stored() -> Result<Option<StoredSession>, SessionError> {
    stored_in(&crate::profile::keyring::open().await?, parked::own_tag()).await
}

async fn stored_in(
    keyring: &oo7::Keyring,
    tag: Option<&str>,
) -> Result<Option<StoredSession>, SessionError> {
    let items = crate::profile::keyring::search_for(keyring, keyring_attributes(), tag).await?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    let secret = item.secret().await?;
    Ok(Some(serde_json::from_slice(&secret)?))
}

pub(crate) struct SavedSession(StoredSession);

/// `None` on first start or with stores gone or half gone. The entry stays for the next sign-in to
/// replace. Opening it would give the old device an empty crypto store.
pub(crate) async fn read_saved_session() -> Result<Option<SavedSession>, SessionError> {
    let keyring = crate::profile::keyring::open().await?;
    saved_in(&keyring, parked::own_tag(), &session_dir()).await
}

async fn saved_in(
    keyring: &oo7::Keyring,
    tag: Option<&str>,
    session_dir: &std::path::Path,
) -> Result<Option<SavedSession>, SessionError> {
    let Some(stored) = stored_in(keyring, tag).await? else {
        return Ok(None);
    };
    if is_own_store_gone(std::path::Path::new(&stored.db_path), session_dir) {
        tracing::warn!("saved session has no usable stores; not restored");
        return Ok(None);
    }
    Ok(Some(SavedSession(stored)))
}

// Only a store of this home counts. Another home sharing the keyring keeps its stores elsewhere.
fn is_own_store_gone(db_path: &std::path::Path, session_dir: &std::path::Path) -> bool {
    db_path.starts_with(session_dir) && stores_are_gone(db_path)
}

// A half-wiped store would open with a new crypto account under the old device ID. An unreadable
// store is not gone, and the open says why.
fn stores_are_gone(db_path: &std::path::Path) -> bool {
    match std::fs::metadata(db_path.join(store_key::CRYPTO_DB)) {
        Ok(_) => false,
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Not the application's session until [`OpenedSession::keep`]. A late start attempt therefore
/// takes no session generation and rotates no token.
pub(crate) struct OpenedSession {
    client: Client,
    db_path: String,
    passphrase: String,
}

impl OpenedSession {
    pub(crate) fn keep(self) -> Client {
        let origin = TokenOrigin::Stored;
        install_session_persistence(&self.client, self.db_path, self.passphrase, origin);
        self.client
    }
}

pub(crate) async fn open_saved_session(saved: SavedSession) -> Result<OpenedSession, SessionError> {
    let SavedSession(stored) = saved;
    let db_path = stored.db_path.clone();
    let passphrase = stored.passphrase.clone();
    let client = open_stored(stored).await?;
    Ok(OpenedSession {
        client,
        db_path,
        passphrase,
    })
}

// Builds the client of a stored session and restores its auth. Neither step sends a request, so a
// start with no network opens the session.
async fn open_stored(stored: StoredSession) -> Result<Client, SessionError> {
    let client = build_client(
        Homeserver::Known(&stored.homeserver),
        &stored.db_path,
        &cache_store(stored.cache_path.as_deref()),
        &stored.passphrase,
        has_refresh_token(&stored.auth),
    )
    .await?;
    match stored.auth {
        StoredAuth::Matrix(session) => {
            client
                .matrix_auth()
                .restore_session(session, RoomLoadSettings::default())
                .await?;
        }
        StoredAuth::OAuth(stored) => {
            let session = OAuthSession {
                client_id: ClientId::new(stored.client_id),
                user: stored.user,
            };
            client
                .oauth()
                .restore_session(session, RoomLoadSettings::default())
                .await?;
        }
    }
    Ok(client)
}

// Used for a token the server rejected, where the revoke in `logout` fails. It sends no request.
async fn forget_keyring() -> Result<(), SessionError> {
    // The parked session holds the passphrase of the same stores.
    if let Err(error) = parked::discard().await {
        tracing::warn!(%error, "failed to delete parked session");
    }
    {
        let keyring = crate::profile::keyring::open().await?;
        crate::profile::keyring::delete(
            &keyring,
            keyring_attributes(),
            crate::profile::keyring::Scope::Own,
        )
        .await?;
    }
    Ok(())
}

// Removes the encrypted stores on disk so the next login can't collide with them.
// `fresh_client` removes old stores too.
fn wipe_local_stores() -> std::io::Result<()> {
    // The cache store can be in the other home, so this removes only paths shaped like a Breve
    // store.
    let remembered = remembered_cache_store()
        .map(PathBuf::from)
        .filter(|path| is_breve_cache_store(path));
    wipe_dirs(
        [Some(session_dir()), Some(cache_dir()), remembered]
            .into_iter()
            .flatten(),
    )
}

fn wipe_dirs(dirs: impl Iterator<Item = PathBuf>) -> std::io::Result<()> {
    let mut first = Ok(());
    for dir in dirs {
        if let Err(error) = crate::support::files::remove_dir_if_present(&dir) {
            tracing::warn!(%error, "failed to remove session store on logout");
            first = first.and(Err(error));
        }
    }
    first
}

pub(crate) struct LoggedOut {
    pub(crate) server: Result<(), SessionError>,
    pub(crate) local: Result<(), SessionError>,
}

impl LoggedOut {
    /// The sign-out task panicked. Neither step is known to have finished.
    pub(crate) fn stopped(panicked: crate::support::runtime::Panicked) -> Self {
        Self {
            server: Err(panicked.into()),
            local: Err(panicked.into()),
        }
    }
}

// Uses the OAuth server if the session came from one. A token the homeserver doesn't know means
// the session is already gone, and that answer is not a failure.
async fn revoke_on_server(client: &Client) -> Result<(), SessionError> {
    if client.oauth().full_session().is_some() {
        return client.oauth().logout().await.map_err(Into::into);
    }
    match client.matrix_auth().logout().await {
        Ok(_) => Ok(()),
        Err(error) if is_unknown_token(&error) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

// The revoke sends the saved token as is, and a server can accept one it no longer knows.
fn refreshes_before_revoke(client: &Client) -> bool {
    client.oauth().full_session().is_some() && session_can_refresh(client.session_tokens())
}

// A session the refresh finds gone is already revoked. Another refresh failure (no network, server
// error) still tries the revoke with the token at hand.
async fn revoke_live(client: &Client) -> Result<(), SessionError> {
    if refreshes_before_revoke(client) {
        match client.oauth().refresh_access_token().await {
            Ok(()) => {}
            Err(error) if other_profile::is_invalid_grant(&error) => return Ok(()),
            Err(error) => {
                tracing::warn!(%error, "refresh before sign-out failed; revoking as is");
            }
        }
    }
    revoke_on_server(client).await
}

// This matches `M_UNKNOWN_TOKEN` for a gone session. A soft logout keeps the device and doesn't
// count.
fn is_unknown_token(error: &matrix_sdk::HttpError) -> bool {
    matches!(
        error.client_api_error_kind(),
        Some(matrix_sdk::ruma::api::error::ErrorKind::UnknownToken(data)) if !data.soft_logout
    )
}

// Deleted before and after `revoke`. A quit during it then leaves nothing to restore, even if a
// refresh saves the session again. The second result counts.
async fn revoke_between_forgets<S, F, Fut>(
    revoke: impl std::future::Future<Output = S>,
    forget: F,
) -> (S, Result<(), SessionError>)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<(), SessionError>>,
{
    if let Err(error) = forget().await {
        tracing::debug!(%error, "failed to delete saved session before revoke");
    }
    let server = revoke.await;
    (server, forget().await)
}

/// Runs before the sync stops. A quit from here on leaves nothing to restore.
pub(crate) async fn forget_saved_session() {
    // A locked keyring can wait on a prompt nobody answers, and the sync must stop anyway.
    match tokio::time::timeout(FORGET_LIMIT, forget_keyring()).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::debug!(%error, "failed to delete saved session before sync stopped");
        }
        Err(_) => tracing::debug!("keyring did not answer before sync stopped"),
    }
}

const FORGET_LIMIT: Duration = Duration::from_secs(5);

/// The local part runs whatever the server answers, and a failed step doesn't stop the next.
pub(crate) async fn logout(client: &Client) -> LoggedOut {
    let (server, saved) = revoke_between_forgets(revoke_live(client), forget_keyring).await;

    // A manager token outlives the session on the manager. It goes with it.
    if let Some(user) = client.user_id() {
        crate::logging::warn_err(
            "failed to delete integration manager tokens",
            crate::matrix::integrations::token::forget_account(user.as_str()).await,
        );
    }

    // The saved session went first: a saved token over a wiped store would restore into an empty
    // crypto store. The wipe runs off the async workers. Removing a large store takes seconds.
    let stores = match crate::support::runtime::spawn_blocking_tokio(wipe_local_stores).await {
        Ok(wiped) => wiped.map_err(SessionError::from),
        Err(stopped) => Err(SessionError::from(stopped)),
    };
    LoggedOut {
        server,
        local: stores.and(saved),
    }
}

#[cfg(test)]
mod tests;
