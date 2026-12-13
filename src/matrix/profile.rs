use std::collections::HashMap;
use std::time::{Duration, Instant};

use matrix_sdk::ruma::api::client::profile::{get_profile, AvatarUrl, DisplayName};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::exports::http::StatusCode;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedUserId, UserId};
use matrix_sdk::{Client, Room};

/// A failed read is `Err`, and an empty list is `Ok`.
pub(crate) async fn ignored_users(client: &Client) -> Result<Vec<String>, String> {
    use matrix_sdk::ruma::events::ignored_user_list::IgnoredUserListEventContent;
    let raw = client
        .account()
        .account_data::<IgnoredUserListEventContent>()
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?;
    ignored_of(raw.as_ref())
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())
}

fn ignored_of(
    raw: Option<
        &matrix_sdk::ruma::serde::Raw<
            matrix_sdk::ruma::events::ignored_user_list::IgnoredUserListEventContent,
        >,
    >,
) -> Result<Vec<String>, serde_json::Error> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let mut users: Vec<String> = raw
        .deserialize()?
        .ignored_users
        .keys()
        .map(ToString::to_string)
        .collect();
    users.sort();
    Ok(users)
}

pub(crate) async fn set_ignored(client: &Client, user_id: &str, ignore: bool) -> bool {
    let Ok(id) = OwnedUserId::try_from(user_id) else {
        return false;
    };
    let account = client.account();
    let result = if ignore {
        account.ignore_user(&id).await
    } else {
        account.unignore_user(&id).await
    };
    match result {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, "failed to toggle ignore");
            false
        }
    }
}

/// Smallest direct target that is a Matrix user. The choice is stable across reads.
pub(crate) fn dm_partner(room: &Room) -> Option<OwnedUserId> {
    partner_of(room.direct_targets().iter().map(|id| id.as_user_id()))
}

fn partner_of<'a>(targets: impl IntoIterator<Item = Option<&'a UserId>>) -> Option<OwnedUserId> {
    targets.into_iter().flatten().min().map(ToOwned::to_owned)
}

pub(crate) struct UserProfile {
    /// The account profile, with both parts `None` when the read failed.
    pub profile: crate::domain::profile_header::Profile,
    pub fields: Vec<super::ProfileField>,
    pub reached: bool,
    /// Retry can help after a transport failure, rate limit or 5xx, but a 403 or 404 is final.
    pub retry: bool,
    /// The homeserver answered 401, so the session is no longer valid.
    pub signed_out: bool,
}

fn retry_can_help(status: Option<StatusCode>) -> bool {
    status.is_none_or(|status| status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS)
}

pub(crate) async fn user_profile(client: &Client, user_id: &str) -> UserProfile {
    let id = OwnedUserId::try_from(user_id).ok();
    let (mut retry, mut signed_out) = (false, false);
    let response = match &id {
        Some(id) => match client.account().fetch_user_profile_of(id).await {
            Ok(response) => Some(response),
            Err(error) => {
                // The error text can hold the request path, which names the user.
                let status = error.as_client_api_error().map(|api| api.status_code);
                tracing::warn!(?status, "failed to load user profile");
                retry = retry_can_help(status);
                signed_out = status == Some(StatusCode::UNAUTHORIZED);
                None
            }
        },
        None => None,
    };
    let profile = crate::domain::profile_header::Profile {
        name: response
            .as_ref()
            .and_then(|r| r.get_static::<DisplayName>().ok().flatten())
            .and_then(|name: String| super::names::shown_name(Some(&name))),
        avatar_url: response
            .as_ref()
            .and_then(|r| r.get_static::<AvatarUrl>().ok().flatten())
            .map(|mxc| mxc.to_string())
            .filter(|mxc| !mxc.is_empty()),
    };
    UserProfile {
        profile,
        fields: response
            .as_ref()
            .map(super::extended_profile::fields_of)
            .unwrap_or_default(),
        reached: response.is_some(),
        retry,
        signed_out,
    }
}

pub(crate) async fn profile_name(client: &Client, user_id: &UserId) -> String {
    let response = client.account().fetch_user_profile_of(user_id).await.ok();
    name_or_localpart(response.as_ref(), user_id.as_str())
}

fn name_or_localpart(response: Option<&get_profile::v3::Response>, user_id: &str) -> String {
    let name: Option<String> = response.and_then(|r| r.get_static::<DisplayName>().ok().flatten());
    name_or_localpart_of(name.as_deref(), user_id)
}

fn name_or_localpart_of(name: Option<&str>, user_id: &str) -> String {
    super::names::shown_name(name).unwrap_or_else(|| {
        UserId::parse(user_id).map_or_else(|_| user_id.to_owned(), |id| id.localpart().to_owned())
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProfileAvatar {
    /// The homeserver didn't answer, so ask again later.
    Unknown,
    Absent,
    Present(OwnedMxcUri),
}

const AVATAR_TTL: Duration = Duration::from_secs(600);

// Answers of this session, which the next account must not read.
static PROFILE_AVATARS: crate::support::session_scope::Scoped<
    HashMap<OwnedUserId, (Instant, ProfileAvatar)>,
> = crate::support::session_scope::Scoped::new(HashMap::new);

/// One small request instead of the room member list. Answers are kept for [`AVATAR_TTL`].
pub(crate) async fn profile_avatar(client: &Client, user_id: &UserId) -> ProfileAvatar {
    if let Some(known) = cached_avatar(user_id) {
        return known;
    }
    let session = crate::support::session_scope::generation();
    let picture = match client.account().fetch_user_profile_of(user_id).await {
        Ok(response) => avatar_from_url(
            response
                .get_static::<AvatarUrl>()
                .ok()
                .flatten()
                .as_ref()
                .map(|mxc| mxc.as_str()),
        ),
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            ProfileAvatar::Absent
        }
        Err(_) => return ProfileAvatar::Unknown,
    };
    if let Some(mut pictures) = PROFILE_AVATARS
        .lock_in(session)
        .filter(|_| super::session_active())
    {
        pictures.retain(|_, (at, _)| at.elapsed() < AVATAR_TTL);
        pictures.insert(user_id.to_owned(), (Instant::now(), picture.clone()));
    }
    picture
}

fn cached_avatar(user_id: &UserId) -> Option<ProfileAvatar> {
    let pictures = PROFILE_AVATARS.lock();
    let (at, picture) = pictures.get(user_id)?;
    (at.elapsed() < AVATAR_TTL).then(|| picture.clone())
}

fn avatar_from_url(avatar_url: Option<&str>) -> ProfileAvatar {
    avatar_url
        .filter(|mxc| !mxc.is_empty())
        .map(OwnedMxcUri::from)
        .filter(|mxc| mxc.is_valid())
        .map_or(ProfileAvatar::Absent, ProfileAvatar::Present)
}

#[cfg(test)]
mod tests {

    #[test]
    fn profile_name_hidden_marks_stripped() {
        assert_eq!(
            super::name_or_localpart_of(Some("Ca\u{200B}rol"), "@carol:example.org"),
            "Carol"
        );
        assert_eq!(
            super::name_or_localpart_of(Some("\u{202E}"), "@carol:example.org"),
            "carol"
        );
    }
    use super::{avatar_from_url, cached_avatar, ignored_of, ProfileAvatar, PROFILE_AVATARS};

    #[test]
    fn dm_partner_any_order() {
        use matrix_sdk::ruma::user_id;
        // `None` stands for a third-party invite, which is no user ID.
        let ids = [
            Some(user_id!("@erin:example.org")),
            Some(user_id!("@carol:example.org")),
            Some(user_id!("@dave:example.org")),
            None,
        ];
        let orders = [[0, 1, 2, 3], [3, 2, 1, 0], [3, 0, 2, 1], [2, 3, 0, 1]];
        for order in orders {
            let targets = order.iter().map(|&i| ids[i]);
            assert_eq!(
                super::partner_of(targets).as_deref(),
                Some(user_id!("@carol:example.org")),
                "order {order:?}"
            );
        }
        assert_eq!(super::partner_of([None]), None);
    }

    #[test]
    fn session_end_drops_picture_answers() {
        let user = matrix_sdk::ruma::user_id!("@alice:example.org");
        PROFILE_AVATARS.lock().insert(
            user.to_owned(),
            (std::time::Instant::now(), ProfileAvatar::Absent),
        );
        assert_eq!(cached_avatar(user), Some(ProfileAvatar::Absent));
        crate::support::session_scope::end();
        assert_eq!(cached_avatar(user), None);
        crate::support::session_scope::end();
    }

    #[test]
    fn unreadable_ignore_list_is_error() {
        let raw = |json: serde_json::Value| {
            matrix_sdk::ruma::serde::Raw::from_json(
                serde_json::value::to_raw_value(&json).expect("raw json"),
            )
        };
        let list = raw(serde_json::json!({
            "ignored_users": { "@erin:example.org": {}, "@dave:example.org": {} }
        }));
        assert_eq!(
            ignored_of(Some(&list)).expect("a list"),
            ["@dave:example.org", "@erin:example.org"]
        );
        assert_eq!(ignored_of(None).expect("a list"), Vec::<String>::new());
        let bad = raw(serde_json::json!({ "ignored_users": ["@dave:example.org"] }));
        assert!(ignored_of(Some(&bad)).is_err());
    }

    #[test]
    fn profile_picture_needs_valid_uri() {
        assert_eq!(avatar_from_url(None), ProfileAvatar::Absent);
        assert_eq!(avatar_from_url(Some("")), ProfileAvatar::Absent);
        assert_eq!(avatar_from_url(Some("not a uri")), ProfileAvatar::Absent);
        assert_eq!(
            avatar_from_url(Some("mxc://example.org/abc")),
            ProfileAvatar::Present("mxc://example.org/abc".into())
        );
    }

    #[tokio::test]
    async fn one_read_gives_name_fields() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use serde_json::json;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/profile/[^/]*bo[^/]*$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "displayname": "Bo", "m.tz": "UTC", "avatar_url": "mxc://localhost/bo"
            })))
            .expect(1)
            .mount(server.server())
            .await;

        let profile = super::user_profile(&client, "@bob:localhost").await;
        assert_eq!(profile.profile.name.as_deref(), Some("Bo"));
        assert_eq!(
            profile.profile.avatar_url.as_deref(),
            Some("mxc://localhost/bo")
        );
        assert_eq!(profile.fields.len(), 1);
        assert_eq!(profile.fields[0].key, "m.tz");
        assert!(profile.reached);
        server.server().verify().await;
    }

    #[tokio::test]
    async fn refused_profile_read_not_reached() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/profile/"))
            .respond_with(ResponseTemplate::new(500))
            .mount(server.server())
            .await;

        let profile = super::user_profile(&client, "@bob:localhost").await;
        assert!(!profile.reached);
        assert!(profile.retry, "a 5xx can pass");
        assert_eq!(profile.profile.name, None);
    }

    #[tokio::test]
    async fn missing_profile_offers_no_retry() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/profile/"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "errcode": "M_NOT_FOUND", "error": "Profile was not found"
            })))
            .mount(server.server())
            .await;

        let profile = super::user_profile(&client, "@bob:localhost").await;
        assert!(!profile.reached);
        assert!(!profile.retry);
        assert!(!profile.signed_out);
        assert_eq!(
            profile.profile,
            crate::domain::profile_header::Profile::default()
        );
    }

    #[tokio::test]
    async fn status_401_ends_session() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/profile/"))
            .respond_with(ResponseTemplate::new(401).set_body_json(serde_json::json!({
                "errcode": "M_UNKNOWN_TOKEN", "error": "Invalid token"
            })))
            .mount(server.server())
            .await;

        let profile = super::user_profile(&client, "@bob:localhost").await;
        assert!(profile.signed_out);
        assert!(!profile.retry);
    }

    #[test]
    fn only_passing_fault_offers_retry() {
        use super::StatusCode;
        assert!(super::retry_can_help(None));
        assert!(super::retry_can_help(Some(StatusCode::BAD_GATEWAY)));
        assert!(super::retry_can_help(Some(StatusCode::TOO_MANY_REQUESTS)));
        assert!(!super::retry_can_help(Some(StatusCode::FORBIDDEN)));
        assert!(!super::retry_can_help(Some(StatusCode::NOT_FOUND)));
    }
}
