//! Logs in with a password, an SSO redirect or OAuth. Each ends with a `Client` the caller stores.
//! A password login to a known session keeps its device and keys.

#[cfg(windows)]
use crate::support::windows_keyring as oo7;
use matrix_sdk_base::crypto::CollectStrategy;

use super::*;

// The SDK clones this config into each of its four SQLite stores. The default opens a 2 MiB page
// cache per connection and 4 connections per core, while low-memory uses 500 KB and 3.
fn store_config(db_path: &str, passphrase: &str, plan: store_key::KeyPlan) -> SqliteStoreConfig {
    let config = SqliteStoreConfig::with_low_memory_config(PathBuf::from(db_path)).pool_max_size(3);
    store_key::with_secret(config, passphrase, plan)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Homeserver<'a> {
    /// A server name runs `.well-known` discovery and a URL runs a `/versions` check. Both need
    /// network.
    Discover(&'a str),
    /// The resolved URL a session stored. It makes no request, and a start without network still
    /// opens it.
    Known(&'a str),
}

// A `Known` value that is not an http(s) URL (a hand-edited entry, say) takes the discovery path.
fn with_homeserver(builder: ClientBuilder, homeserver: Homeserver<'_>) -> ClientBuilder {
    match homeserver {
        Homeserver::Known(url) if is_web_url(url) => builder.homeserver_url(url),
        // A delegated domain gives a 404 with `homeserver_url` alone.
        Homeserver::Known(value) | Homeserver::Discover(value) => {
            builder.server_name_or_homeserver_url(value)
        }
    }
}

fn is_web_url(value: &str) -> bool {
    Url::parse(value).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// An older store the key doesn't open falls back to the passphrase, and nothing is deleted.
pub(super) async fn build_client(
    homeserver: Homeserver<'_>,
    db_path: &str,
    media_cache_dir: &std::path::Path,
    passphrase: &str,
    handle_refresh_tokens: bool,
) -> Result<Client, SessionError> {
    // Owner-only: the store is encrypted, but its listing need not be public.
    crate::support::paths::create_private_dir(media_cache_dir)?;
    *crate::support::locks::lock(&CACHE_STORE) = Some(media_cache_dir.to_path_buf());
    let stores = std::path::Path::new(db_path);
    super::cache_backup::run(stores, media_cache_dir).await;
    let plan = store_key::plan_at(stores, passphrase);
    let open = |plan| {
        let config = store_config(db_path, passphrase, plan);
        client_builder(homeserver, config, media_cache_dir, handle_refresh_tokens)
    };
    let result = open(plan)?.build().await;
    let store_failed = matches!(result, Err(matrix_sdk::ClientBuildError::SqliteStore(_)));
    let client = match store_key::after_open(plan, result.is_ok(), store_failed) {
        store_key::Step::Opened { mark } => {
            if mark {
                store_key::mark(stores);
            }
            result?
        }
        store_key::Step::RetryWithPassphrase => {
            if let Err(error) = &result {
                tracing::warn!(%error, "store did not open with its key; Breve opens it with passphrase");
            }
            open(store_key::KeyPlan::Passphrase)?.build().await?
        }
        store_key::Step::Fail => result?,
    };
    finish_client(client).await
}

/// Thread replies have their own receipts, so the unread count skips them. MSC4306 subscriptions
/// stay off: they change push rules and sync, and Follow needs none of it.
const THREADING: matrix_sdk::ThreadingSupport = matrix_sdk::ThreadingSupport::Enabled {
    with_subscriptions: false,
};

// The SDK default shares with every unblocked device, while strict shares only with trusted ones.
fn key_recipients(only_verified: bool) -> CollectStrategy {
    if only_verified {
        CollectStrategy::OnlyTrustedDevices
    } else {
        CollectStrategy::default()
    }
}

fn client_builder(
    homeserver: Homeserver<'_>,
    config: SqliteStoreConfig,
    media_cache_dir: &std::path::Path,
    handle_refresh_tokens: bool,
) -> Result<ClientBuilder, SessionError> {
    let mut builder = with_homeserver(Client::builder(), homeserver)
        .sqlite_store_with_config_and_cache_path(config, Some(media_cache_dir.to_path_buf()))
        // GApplication keeps one process per store, so no on-disk lease lock is needed.
        .cross_process_store_config(
            matrix_sdk::cross_process_lock::CrossProcessLockConfig::SingleProcess,
        )
        // The SDK default retries a 5xx `M_LIMIT_EXCEEDED`, which feeds the rate limit. One attempt
        // only: `models::avatar` owns media retries, and sync and the send queue retry themselves.
        .request_config(RequestConfig::new().retry_limit(1))
        .media_fetcher(crate::matrix::media_fetcher::fetcher())
        // `Disabled` (the default) counts a thread reply as unread, and a main receipt won't clear
        // it.
        .with_threading_support(THREADING)
        // The client reads this once. A changed setting applies from the next start.
        .with_room_key_recipient_strategy(key_recipients(
            crate::settings::VERIFIED_DEVICES_ONLY.get(),
        ))
        // With visible history, an invite shares earlier keys (MSC4268). Explicit, though the SDK
        // default is on.
        .with_enable_share_history_on_invite(true)
        // `Manual`, the SDK default, never downloads room keys; `AfterDecryptionFailure` fetches
        // one per failed decrypt, even after a restore.
        .with_encryption_settings(EncryptionSettings {
            auto_enable_cross_signing: true,
            auto_enable_backups: true,
            backup_download_strategy: BackupDownloadStrategy::AfterDecryptionFailure,
        });
    if handle_refresh_tokens {
        builder = builder.handle_refresh_tokens();
    }
    if let Some(client) = crate::support::net::sdk_http_client().map_err(SessionError::Proxy)? {
        builder = builder.http_client(client);
    }
    Ok(builder)
}

async fn finish_client(client: Client) -> Result<Client, SessionError> {
    // Set here: the builder form would also stop the discovery a sign-in needs.
    if crate::settings::NO_WELL_KNOWN_LOOKUP.get() {
        client.disable_well_known_lookup(true);
    }
    // The send queue reports media upload progress only on request, and the echo row shows a bar.
    client.send_queue().enable_upload_progress(true);
    // Bound the media cache with the SDK default (400 MiB, 20 MiB per file, 60 days).
    client
        .media()
        .set_media_retention_policy(MediaRetentionPolicy::default())
        .await?;
    let media = client.media();
    crate::support::runtime::spawn_detached(async move {
        if let Err(error) = media.clean().await {
            tracing::warn!(%error, "media cache cleanup failed");
        }
    });
    Ok(client)
}

/// Replaces a saved session only with `replace_saved`. Its store holds megolm keys not in backup.
pub(super) async fn fresh_client(
    homeserver: &str,
    replace_saved: bool,
) -> Result<(Client, String, String, u64), SessionError> {
    let (live, parked) = saved_items().await;
    let live = keyring_present(live)?;
    if blocks_new_login(&live, &parked, replace_saved) {
        return Err(SessionError::SavedSessionPresent);
    }
    let round = begin_round();
    let dir = session_dir();
    // A new login has a new passphrase and gets new stores under their own name. The old ones go
    // only after the login succeeds (`retire_old_stores`).
    crate::support::paths::create_private_dir(&dir)?;
    let name = format!("store-{:016x}", rand::random::<u64>());
    let db_path = dir.join(&name).to_string_lossy().into_owned();
    let passphrase = random_passphrase();
    // The last argument has the client handle refresh tokens. OAuth gives them, and a password
    // session without one never refreshes.
    let client = build_client(
        Homeserver::Discover(homeserver),
        &db_path,
        &cache_dir().join(&name),
        &passphrase,
        true,
    )
    .await?;
    Ok((client, db_path, passphrase, round))
}

fn is_old_store(name: &str, keep: &str) -> bool {
    name != keep && (name == "store" || name.starts_with("store-"))
}

// Counts the sign-ins that made new stores. A removal stops once a later sign-in starts. That
// sign-in's store isn't the one the removal keeps.
static STORE_ROUND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn begin_round() -> u64 {
    STORE_ROUND.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

fn still_round(round: u64) -> bool {
    STORE_ROUND.load(std::sync::atomic::Ordering::SeqCst) == round
}

// Removes stores of earlier sign-ins on the blocking pool, while `round` is the latest.
fn retire_old_stores(db_path: &str, round: u64) {
    let Some(keep) = std::path::Path::new(db_path)
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
    else {
        return;
    };
    crate::support::runtime::spawn_detached(async move {
        crate::logging::warn_err(
            "old store cleanup panicked",
            crate::support::runtime::spawn_blocking_tokio(move || {
                remove_old_stores(&old_store_dirs(), &keep, || still_round(round));
            })
            .await,
        );
    });
}

// The session folder stays after a lost key: the keyring file set aside can hold the passphrase of
// an old store, which has room keys.
fn old_store_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![cache_dir()];
    if !crate::profile::keyring::was_set_aside() {
        dirs.push(session_dir());
    }
    dirs
}

fn remove_old_stores(dirs: &[std::path::PathBuf], keep: &str, current: impl Fn() -> bool) {
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| is_old_store(name, keep))
            {
                if !current() {
                    return;
                }
                crate::logging::warn_err(
                    "failed to remove old store",
                    crate::support::files::remove_dir_if_present(&entry.path()),
                );
            }
        }
    }
}

// Removed if the login fails or is canceled. A quit doesn't drop the login future. They stay.
struct NewStores(Option<String>);

impl NewStores {
    fn new(db_path: &str) -> Self {
        Self(Some(db_path.to_owned()))
    }

    fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for NewStores {
    fn drop(&mut self) {
        if let Some(db_path) = self.0.take() {
            discard_new_stores(&db_path);
        }
    }
}

// Runs `persist_new_session` in its own task. A cancel after the keyring write then can't
// remove the stores the saved session names, and the next start opens the new session.
async fn persist_owning(
    client: &Client,
    db_path: &str,
    passphrase: &str,
    stores: NewStores,
    round: u64,
) -> Result<(), SessionError> {
    let (client, db_path, passphrase) = (client.clone(), db_path.to_owned(), passphrase.to_owned());
    let signed_in = client.clone();
    let revoke = async move {
        if let Err(error) = revoke_on_server(&signed_in).await {
            tracing::warn!(%error, "device with no saved session stays in account");
        }
    };
    own_stores(
        Box::pin(async move {
            let saved = persist_new_session(&client, &db_path, &passphrase).await;
            // Runs in the task that finishes even after a cancel.
            if saved.is_ok() {
                retire_old_stores(&db_path, round);
            }
            saved
        }),
        revoke,
        stores,
    )
    .await
}

// Stores stay only once `save` succeeds. A panic counts as a failed save, not a hang. Its own
// revoke didn't run, and `revoke` signs the device out.
async fn own_stores(
    save: impl std::future::Future<Output = Result<(), SessionError>> + Send + 'static,
    revoke: impl std::future::Future<Output = ()> + Send + 'static,
    stores: NewStores,
) -> Result<(), SessionError> {
    let saved = crate::support::runtime::spawn_tokio_to_end(async move {
        let saved = save.await;
        if saved.is_ok() {
            stores.keep();
        }
        saved
    })
    .await;
    if let Ok(saved) = saved {
        return saved;
    }
    crate::support::runtime::spawn_tokio_to_end(revoke)
        .await
        .unwrap_or_default();
    Err(SessionError::NoSession)
}

fn discard_new_stores(db_path: &str) {
    let path = std::path::Path::new(db_path);
    crate::logging::warn_err(
        "failed to remove new store",
        crate::support::files::remove_dir_if_present(path),
    );
    if let Some(name) = path.file_name() {
        crate::logging::warn_err(
            "failed to remove new cache store",
            crate::support::files::remove_dir_if_present(&cache_dir().join(name)),
        );
    }
}

// A keyring that doesn't answer counts as holding one. Nothing is wiped on a guess.
fn blocks_new_login<T, P>(
    live: &Result<Option<T>, SessionError>,
    parked: &Result<Option<P>, SessionError>,
    replace_saved: bool,
) -> bool {
    !replace_saved && (!matches!(live, Ok(None)) || !matches!(parked, Ok(None)))
}

// No Secret Service means a new session couldn't be saved, so this fails before a device is
// created.
fn keyring_present<T>(
    read: Result<Option<T>, SessionError>,
) -> Result<Result<Option<T>, SessionError>, SessionError> {
    match read {
        Err(error) if error.kind() == FailureKind::NoKeyring => Err(error),
        read => Ok(read),
    }
}

type SavedRead = Result<Option<StoredSession>, SessionError>;

// A sign-in replaces an item whose stores are gone too and deletes its passphrase, which is why
// it asks first. Never opens a store.
async fn saved_items_in(keyring: &oo7::Keyring, tag: Option<&str>) -> (SavedRead, SavedRead) {
    (
        super::stored_in(keyring, tag).await,
        super::parked::parked_in(keyring, tag).await,
    )
}

async fn saved_items() -> (SavedRead, SavedRead) {
    match crate::profile::keyring::open().await {
        Ok(keyring) => saved_items_in(&keyring, super::parked::own_tag()).await,
        Err(error) => (Err(error.into()), Err(SessionError::NoSession)),
    }
}

// A session whose stores are gone would get a new, empty crypto store, so it isn't opened.
async fn read_usable() -> Result<Option<StoredSession>, SessionError> {
    Ok(read_stored()
        .await?
        .and_then(|stored| super::parked::usable(stored, &session_dir())))
}

/// `replace_saved` is the user's consent to replace a saved session.
pub(crate) async fn login_password(
    homeserver: &str,
    username: &str,
    password: &str,
    replace_saved: bool,
) -> Result<Client, SessionError> {
    if let Some(client) = relogin_same_device(homeserver, username, password).await? {
        return Ok(client);
    }
    let (client, db_path, passphrase, round) = fresh_client(homeserver, replace_saved).await?;
    let stores = NewStores::new(&db_path);
    client
        .matrix_auth()
        .login_username(username, password)
        .initial_device_display_name(DEVICE_NAME)
        .send()
        .await?;
    persist_owning(&client, &db_path, &passphrase, stores, round).await?;
    install_session_persistence(&client, db_path, passphrase, TokenOrigin::Fresh);
    Ok(client)
}

// On a failed save the device is signed out, as far as the homeserver answers, to keep it from
// lingering.
async fn persist_new_session(
    client: &Client,
    db_path: &str,
    passphrase: &str,
) -> Result<(), SessionError> {
    save_or_revoke(persist(client, db_path, passphrase), async {
        if let Err(error) = revoke_on_server(client).await {
            tracing::warn!(%error, "device with no saved session stays in account");
        }
    })
    .await?;
    discard_parked().await;
    Ok(())
}

pub(super) async fn discard_parked() {
    if let Err(error) = super::parked::discard().await {
        tracing::warn!(%error, "failed to delete parked session");
    }
}

// Waits for `save`. If it fails, waits for `revoke` too and returns the failure of `save`.
async fn save_or_revoke(
    save: impl std::future::Future<Output = Result<(), SessionError>>,
    revoke: impl std::future::Future<Output = ()>,
) -> Result<(), SessionError> {
    let saved = save.await;
    if saved.is_err() {
        revoke.await;
    }
    saved
}

// Another account's token, or a device the store has no keys for, is logged out.
async fn owns_store(
    client: &Client,
    expected: &matrix_sdk::ruma::UserId,
    device: &matrix_sdk::ruma::DeviceId,
) -> bool {
    if client.user_id() == Some(expected) && client.device_id() == Some(device) {
        return true;
    }
    tracing::warn!("signed-in session does not match stored session");
    crate::logging::warn_err(
        "refused sign-in token left on homeserver",
        revoke_on_server(client).await,
    );
    false
}

/// After a soft logout the keys are valid, and a new device would lose every key not in backup.
/// `Ok(None)` means build a new client, and a refused password is `Err`.
pub(super) async fn relogin_same_device(
    homeserver: &str,
    username: &str,
    password: &str,
) -> Result<Option<Client>, SessionError> {
    let Some(stored) = stored_or_parked().await else {
        return Ok(None);
    };
    let StoredAuth::Matrix(session) = &stored.auth else {
        return Ok(None);
    };
    if !account_matches(
        session.meta.user_id.as_str(),
        &stored.homeserver,
        homeserver,
        username,
    ) {
        return Ok(None);
    }

    let device_id = session.meta.device_id.clone();
    let expected = session.meta.user_id.clone();
    let Some(client) = open_for_sign_in(homeserver, &stored).await else {
        return Ok(None);
    };
    let signed_in = client
        .matrix_auth()
        .login_username(username, password)
        .device_id(device_id.as_str())
        .initial_device_display_name(DEVICE_NAME)
        .send()
        .await;
    // The SDK keeps the tokens of another account when its crypto store refuses that account.
    if client.user_id().is_some() && !owns_store(&client, &expected, &device_id).await {
        return Ok(None);
    }
    signed_in?;
    persist(&client, &stored.db_path, &stored.passphrase).await?;
    install_session_persistence(
        &client,
        stored.db_path,
        stored.passphrase,
        TokenOrigin::Fresh,
    );
    discard_parked().await;
    tracing::info!("signed in again on account's existing device");
    Ok(Some(client))
}

pub(super) async fn stored_or_parked() -> Option<StoredSession> {
    match read_usable().await.ok().flatten() {
        Some(stored) => Some(stored),
        None => super::parked::read().await.ok().flatten(),
    }
}

pub(super) async fn open_stored(stored: &StoredSession) -> Option<Client> {
    open_stored_at(Homeserver::Known(&stored.homeserver), stored).await
}

/// Discovery runs first so a homeserver whose client API URL moved is found again ([`persist`]
/// saves it). With no answer, it falls back to the stored URL, which sends no request.
pub(super) async fn open_for_sign_in(typed: &str, stored: &StoredSession) -> Option<Client> {
    if let Some(client) = open_stored_at(Homeserver::Discover(typed), stored).await {
        return Some(client);
    }
    open_stored(stored).await
}

async fn open_stored_at(homeserver: Homeserver<'_>, stored: &StoredSession) -> Option<Client> {
    build_client(
        homeserver,
        &stored.db_path,
        &cache_store(stored.cache_path.as_deref()),
        &stored.passphrase,
        true,
    )
    .await
    .inspect_err(|error| {
        tracing::warn!(%error, "stored session did not open for new sign-in");
    })
    .ok()
}

/// The name is a localpart or user ID, compared without ASCII case, and the homeserver is a server
/// name or URL. [`owns_store`] checks the exact user ID afterwards.
pub(super) fn account_matches(
    stored_user: &str,
    stored_homeserver: &str,
    entered_homeserver: &str,
    entered_username: &str,
) -> bool {
    let localpart = stored_user
        .strip_prefix('@')
        .and_then(|rest| rest.split_once(':'))
        .map(|(localpart, _)| localpart);
    let user_matches = entered_username.eq_ignore_ascii_case(stored_user)
        || localpart.is_some_and(|localpart| entered_username.eq_ignore_ascii_case(localpart));

    user_matches && server_matches(stored_user, stored_homeserver, entered_homeserver)
}

/// Matches the stored URL, or the server name of the stored user ID.
pub(super) fn server_matches(
    stored_user: &str,
    stored_homeserver: &str,
    entered_homeserver: &str,
) -> bool {
    let server_name = stored_user.split_once(':').map(|(_, server)| server);
    let entered_host = host_of(entered_homeserver);
    entered_host.eq_ignore_ascii_case(host_of(stored_homeserver))
        || server_name.is_some_and(|server| entered_host.eq_ignore_ascii_case(server))
}

pub(super) fn host_of(value: &str) -> &str {
    let rest = value
        .split_once("://")
        .map_or(value, |(_, rest)| rest)
        .trim_end_matches('/');
    let rest = rest.split('/').next().unwrap_or(rest);
    // An IPv6 literal holds colons of its own. It ends at its bracket.
    if rest.starts_with('[') {
        return rest.find(']').map_or(rest, |close| &rest[..=close]);
    }
    rest.split(':').next().unwrap_or(rest)
}

/// OAuth 2.0 on OIDC homeservers, else legacy SSO. `open_url` runs on tokio; `false` (no app took
/// the URL) ends with [`SessionError::NoBrowser`].
pub(crate) async fn login_browser<F, Fut>(
    homeserver: &str,
    replace_saved: bool,
    create: bool,
    open_url: F,
) -> Result<Client, SessionError>
where
    F: FnOnce(String) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = bool> + Send,
{
    // The same OAuth account signing in again keeps its device and keys. A refused old device,
    // consent to replace the saved session, or a new account (`create`) makes a new device.
    if !replace_saved && !create {
        if let Some(client) =
            super::relogin_oauth::relogin_oauth(homeserver, open_url.clone()).await?
        {
            return Ok(client);
        }
    }
    let (client, db_path, passphrase, round) = fresh_client(homeserver, replace_saved).await?;
    // A cancel drops this future during the browser wait, and the guard removes the stores.
    let stores = NewStores::new(&db_path);
    if super::probe::has_oauth(&client).await? {
        login_oauth(&client, create, open_url).await?;
    } else {
        login_sso(&client, open_url).await?;
    }
    persist_owning(&client, &db_path, &passphrase, stores, round).await?;
    install_session_persistence(&client, db_path, passphrase, TokenOrigin::Fresh);
    Ok(client)
}

/// Authorization-code flow with a loopback redirect server.
pub(super) async fn login_oauth<F, Fut>(
    client: &Client,
    create: bool,
    open_url: F,
) -> Result<(), SessionError>
where
    F: FnOnce(String) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = bool> + Send,
{
    super::relogin_oauth::authorize(client, None, Some(client_metadata), create, open_url).await
}

/// The latch holds the real failure reason. The SDK error says only that a callback failed.
pub(super) async fn login_sso<F, Fut>(client: &Client, open_url: F) -> Result<(), SessionError>
where
    F: FnOnce(String) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = bool> + Send,
{
    let opened = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let latch = opened.clone();
    let result = client
        .matrix_auth()
        .login_sso(move |sso_url| async move {
            if open_url(sso_url).await {
                return Ok(());
            }
            latch.store(false, std::sync::atomic::Ordering::Release);
            Err(matrix_sdk::Error::UnknownError(Box::new(
                std::io::Error::other("the sign-in page did not open"),
            )))
        })
        .initial_device_display_name(DEVICE_NAME)
        .await;
    match result {
        Ok(_) => Ok(()),
        Err(error) => Err(browser_failure(
            opened.load(std::sync::atomic::Ordering::Acquire),
            error,
        )),
    }
}

pub(super) fn browser_failure(opened: bool, error: matrix_sdk::Error) -> SessionError {
    if opened {
        error.into()
    } else {
        SessionError::NoBrowser
    }
}

#[expect(clippy::expect_used, reason = "build invariant")]
pub(super) fn client_metadata(redirect_url: &Url) -> Result<Raw<ClientMetadata>, SessionError> {
    let client_uri = Url::parse(crate::config::WEBSITE).expect("WEBSITE is a valid URL");
    // MAS ignores a loopback request's port only against a portless registered URI.
    let mut redirect_url = redirect_url.clone();
    let _ = redirect_url.set_port(None);
    let mut metadata = ClientMetadata::new(
        ApplicationType::Native,
        vec![OAuthGrantType::AuthorizationCode {
            redirect_uris: vec![redirect_url],
        }],
        Localized::new(client_uri, None),
    );
    metadata.client_name = Some(Localized::new(DEVICE_NAME.to_owned(), None));
    Ok(Raw::new(&metadata)?)
}

#[cfg(test)]
mod store_tests;

#[cfg(test)]
mod tests;
