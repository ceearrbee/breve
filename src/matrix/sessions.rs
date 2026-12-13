//! Lists, renames and signs out devices. Sign-out needs UIAA (password or the SSO fallback page),
//! while OAuth (MAS) sessions are managed on the authorization server's account page.

use matrix_sdk::authentication::AuthApi;
use matrix_sdk::ruma::api::client::discovery::get_authorization_server_metadata::v1::{
    AccountManagementActionData, DeviceDeleteData,
};
use matrix_sdk::ruma::api::client::uiaa::{self, AuthType};
use matrix_sdk::ruma::OwnedDeviceId;
use matrix_sdk::Client;

use super::account::AccountError;

pub(crate) struct DeviceInfo {
    pub id: String,
    pub display_name: String,
    pub is_current: bool,
    pub verified: bool,
    pub last_seen_ms: Option<u64>,
    pub stale: bool,
}

pub(crate) async fn devices(client: &Client) -> Result<Vec<DeviceInfo>, AccountError> {
    let current = client
        .device_id()
        .map(matrix_sdk::ruma::DeviceId::to_string)
        .unwrap_or_default();
    let user_id = client.user_id().map(ToOwned::to_owned);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    let mut devices = Vec::new();
    for device in client.devices().await?.devices {
        let verified = match &user_id {
            Some(user) => client
                .encryption()
                .get_device(user, &device.device_id)
                .await
                .ok()
                .flatten()
                .is_some_and(|device| device.is_verified()),
            None => false,
        };
        let id = device.device_id.to_string();
        let is_current = id == current;
        let last_seen_ms = device.last_seen_ts.map(|at| u64::from(at.get()));
        devices.push(DeviceInfo {
            is_current,
            display_name: device.display_name.unwrap_or_default(),
            verified,
            last_seen_ms,
            stale: is_stale(is_current, last_seen_ms, now_ms),
            id,
        });
    }
    sort_devices(&mut devices);
    Ok(devices)
}

// The Devices page text says "90 days", so change both together.
const STALE_AFTER_DAYS: u64 = 90;
const DAY_MS: u64 = 86_400_000;

// Current device first, then most recently seen. A device with no last-seen time sorts last, and
// ties fall back to the ID so the order is stable between reads.
fn sort_devices(devices: &mut [DeviceInfo]) {
    devices.sort_by(|a, b| {
        b.is_current
            .cmp(&a.is_current)
            .then(b.last_seen_ms.cmp(&a.last_seen_ms))
            .then(a.id.cmp(&b.id))
    });
}

// A device with no last-seen time isn't stale: the homeserver doesn't say.
fn is_stale(is_current: bool, last_seen_ms: Option<u64>, now_ms: u64) -> bool {
    !is_current
        && last_seen_ms.is_some_and(|seen| now_ms.saturating_sub(seen) >= STALE_AFTER_DAYS * DAY_MS)
}

pub(crate) async fn rename_device(
    client: &Client,
    device_id: &str,
    name: &str,
) -> Result<(), AccountError> {
    let device = OwnedDeviceId::from(device_id);
    client.rename_device(&device, name).await?;
    Ok(())
}

pub(crate) fn uses_oauth(client: &Client) -> bool {
    matches!(client.auth_api(), Some(AuthApi::OAuth(_)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AccountPage {
    Profile,
    DeleteDevice(String),
    Deactivate,
}

pub(crate) async fn account_page_url(client: &Client, page: AccountPage) -> Option<String> {
    let metadata = client.oauth().server_metadata().await.ok()?;
    let device;
    let action = match &page {
        AccountPage::Profile => AccountManagementActionData::Profile,
        AccountPage::DeleteDevice(id) => {
            device = OwnedDeviceId::from(id.as_str());
            AccountManagementActionData::DeviceDelete(DeviceDeleteData::new(&device))
        }
        AccountPage::Deactivate => AccountManagementActionData::AccountDeactivate,
    };
    metadata
        .account_management_url_with_action(action)
        .map(|url| url.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Password,
    Browser,
    Unsupported,
}

// Only a one-stage flow is taken. A multi-stage flow needs a client of its own.
fn choose_stage(flows: &[Vec<AuthType>]) -> Stage {
    let one = |kind: &AuthType| {
        flows
            .iter()
            .any(|stages| stages.as_slice() == [kind.clone()])
    };
    if one(&AuthType::Password) {
        Stage::Password
    } else if one(&AuthType::Sso) {
        Stage::Browser
    } else {
        Stage::Unsupported
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Confirm {
    Done,
    Password {
        session: Option<String>,
    },
    Browser {
        session: String,
        url: String,
    },
    /// Approve on the authorization server's page. The app waits and needs no input.
    Approve {
        url: String,
    },
    Unsupported,
}

pub(crate) enum Proof {
    Password {
        session: Option<String>,
        password: String,
    },
    Browser {
        session: String,
    },
}

pub(crate) async fn begin_delete(
    client: &Client,
    device_id: &str,
) -> Result<Confirm, AccountError> {
    let device = OwnedDeviceId::from(device_id);
    let Err(error) = client
        .delete_devices(std::slice::from_ref(&device), None)
        .await
    else {
        return Ok(Confirm::Done);
    };
    let Some(info) = error.as_uiaa_response() else {
        return Err(error.into());
    };
    Ok(confirm_for(client, info))
}

pub(crate) async fn finish_delete(
    client: &Client,
    device_id: &str,
    proof: Proof,
) -> Result<(), AccountError> {
    let device = OwnedDeviceId::from(device_id);
    let auth = auth_data(client, proof);
    client
        .delete_devices(std::slice::from_ref(&device), Some(auth))
        .await?;
    Ok(())
}

/// Returns the stage the homeserver needs first. `erase` asks it to forget what the account
/// sent, where it can.
pub(crate) async fn begin_deactivate(
    client: &Client,
    erase: bool,
) -> Result<Confirm, AccountError> {
    let Err(error) = client.account().deactivate(None, None, erase).await else {
        return Ok(Confirm::Done);
    };
    let Some(info) = error.as_uiaa_response() else {
        return Err(error.into());
    };
    Ok(confirm_for(client, info))
}

pub(crate) async fn finish_deactivate(
    client: &Client,
    erase: bool,
    proof: Proof,
) -> Result<(), AccountError> {
    let auth = auth_data(client, proof);
    client.account().deactivate(None, Some(auth), erase).await?;
    Ok(())
}

pub(super) fn auth_data(client: &Client, proof: Proof) -> uiaa::AuthData {
    match proof {
        Proof::Password { session, password } => {
            let user = client
                .user_id()
                .map(matrix_sdk::ruma::UserId::to_string)
                .unwrap_or_default();
            let mut auth = uiaa::Password::new(
                uiaa::UserIdentifier::from(uiaa::MatrixUserIdentifier::new(user)),
                password,
            );
            auth.session = session;
            uiaa::AuthData::Password(auth)
        }
        Proof::Browser { session } => {
            uiaa::AuthData::FallbackAcknowledgement(uiaa::FallbackAcknowledgement::new(session))
        }
    }
}

pub(super) fn confirm_for(client: &Client, info: &uiaa::UiaaInfo) -> Confirm {
    let flows: Vec<Vec<AuthType>> = info.flows.iter().map(|flow| flow.stages.clone()).collect();
    match (choose_stage(&flows), info.session.clone()) {
        (Stage::Password, session) => Confirm::Password { session },
        (Stage::Browser, Some(session)) => match fallback_url(client, &session) {
            Some(url) => Confirm::Browser { session, url },
            None => Confirm::Unsupported,
        },
        _ => Confirm::Unsupported,
    }
}

// Fallback page for an SSO stage (client-server spec, "Fallback" under user-interactive auth).
fn fallback_url(client: &Client, session: &str) -> Option<String> {
    let mut url = client
        .homeserver()
        .join("_matrix/client/v3/auth/m.login.sso/fallback/web")
        .ok()?;
    url.query_pairs_mut().append_pair("session", session);
    Some(url.to_string())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::api::client::uiaa::AuthType;

    use super::{choose_stage, is_stale, sort_devices, DeviceInfo, Stage, DAY_MS};

    fn device(id: &str, current: bool, seen: Option<u64>) -> DeviceInfo {
        DeviceInfo {
            id: id.to_owned(),
            display_name: String::new(),
            is_current: current,
            verified: false,
            last_seen_ms: seen,
            stale: false,
        }
    }

    #[test]
    fn devices_sort_current_then_newest() {
        let mut list = vec![
            device("A", false, Some(10)),
            device("B", false, None),
            device("C", false, Some(30)),
            device("D", true, Some(1)),
            device("E", false, Some(30)),
        ];
        sort_devices(&mut list);
        let ids: Vec<&str> = list.iter().map(|device| device.id.as_str()).collect();
        assert_eq!(ids, ["D", "C", "E", "A", "B"]);
    }

    #[test]
    fn device_unseen_90_days_stale() {
        let now = 200 * DAY_MS;
        assert!(is_stale(false, Some(now - 90 * DAY_MS), now));
        assert!(!is_stale(false, Some(now - 90 * DAY_MS + 1), now));
        assert!(!is_stale(false, None, now), "no time, no mark");
        assert!(!is_stale(true, Some(0), now), "this device");
        assert!(
            !is_stale(false, Some(now + DAY_MS), now),
            "future time not stale"
        );
    }

    #[test]
    fn password_flow_preferred_over_browser() {
        let both = vec![vec![AuthType::Sso], vec![AuthType::Password]];
        assert_eq!(choose_stage(&both), Stage::Password);
        assert_eq!(choose_stage(&[vec![AuthType::Sso]]), Stage::Browser);
    }

    #[test]
    fn unfinishable_flow_is_unsupported() {
        let two = vec![vec![AuthType::Password, AuthType::EmailIdentity]];
        assert_eq!(choose_stage(&two), Stage::Unsupported);
        assert_eq!(choose_stage(&[vec![AuthType::Terms]]), Stage::Unsupported);
        assert_eq!(choose_stage(&[]), Stage::Unsupported);
    }
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::{json, Value};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    const DELETE: &str = "/_matrix/client/v3/delete_devices";
    const DEACTIVATE: &str = "/_matrix/client/v3/account/deactivate";

    async fn answers(server: &MatrixMockServer, at: &str, status: u16, body: Value) {
        Mock::given(method("POST"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server.server())
            .await;
    }

    fn password_flow() -> Value {
        json!({"flows": [{"stages": ["m.login.password"]}], "session": "s1", "params": {}})
    }

    #[async_test]
    async fn test_device_delete_asks_for_password() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        answers(&server, DELETE, 401, password_flow()).await;

        assert_eq!(
            begin_delete(&client, "DEV").await.expect("an answer"),
            Confirm::Password {
                session: Some("s1".to_owned())
            }
        );
    }

    #[async_test]
    async fn test_refused_delete_is_error() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        answers(
            &server,
            DELETE,
            403,
            json!({"errcode": "M_FORBIDDEN", "error": "No"}),
        )
        .await;

        assert!(begin_delete(&client, "DEV").await.is_err());
    }

    #[async_test]
    async fn test_wrong_password_is_error() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let mut wrong = password_flow();
        wrong["errcode"] = json!("M_FORBIDDEN");
        wrong["error"] = json!("Invalid password");
        wrong["completed"] = json!([]);
        answers(&server, DELETE, 401, wrong).await;

        let proof = Proof::Password {
            session: Some("s1".to_owned()),
            password: "wrong".to_owned(),
        };
        assert!(finish_delete(&client, "DEV", proof).await.is_err());
    }

    #[async_test]
    async fn test_deactivation_asks_before_it_runs() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        answers(&server, DEACTIVATE, 401, password_flow()).await;

        assert_eq!(
            begin_deactivate(&client, false).await.expect("an answer"),
            Confirm::Password {
                session: Some("s1".to_owned())
            }
        );
    }

    #[async_test]
    async fn test_two_stage_flow_unsupported() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        answers(
            &server,
            DELETE,
            401,
            json!({
                "flows": [{"stages": ["m.login.password", "m.login.email.identity"]}],
                "session": "s2",
                "params": {}
            }),
        )
        .await;

        assert_eq!(
            begin_delete(&client, "DEV").await.expect("an answer"),
            Confirm::Unsupported
        );
    }
}
