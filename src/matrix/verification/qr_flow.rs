//! Runs QR verification end to end on the SDK's mock homeserver: Breve shows a code, another
//! verified device of the account scans it, and Breve confirms. To-device messages route by user.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use matrix_sdk::encryption::verification::{QrVerificationData, Verification};
use matrix_sdk::ruma::events::key::verification::VerificationMethod;
use matrix_sdk::ruma::{owned_device_id, owned_user_id, OwnedDeviceId, OwnedUserId};
use matrix_sdk::test_utils::mocks::encryption::PendingToDeviceMessages;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::Client;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

use super::{start_self_verification, VerificationControl, VerificationUpdate};
use crate::test_support::on_app_runtime;

type Queue = Arc<Mutex<PendingToDeviceMessages>>;

// Queues to-device messages of `user` per target device. A wildcard goes to every one of
// `devices`.
async fn capture(
    server: &MatrixMockServer,
    user: &OwnedUserId,
    devices: [OwnedDeviceId; 2],
    queue: Queue,
) {
    let sender = user.clone();
    Mock::given(method("PUT"))
        .and(path_regex(r"^/_matrix/client/.*/sendToDevice/([^/]+)/.*"))
        .respond_with(move |request: &Request| {
            let body: serde_json::Value = request.body_json().expect("a body");
            let kind = request
                .url
                .path_segments()
                .and_then(|mut segments| segments.nth_back(1))
                .expect("an event type")
                .to_owned();
            let mut queue = queue.lock().expect("the queue");
            for (user_id, targets) in body["messages"].as_object().expect("messages") {
                for (target, content) in targets.as_object().expect("devices") {
                    let named: Vec<OwnedDeviceId> = if target == "*" {
                        devices.to_vec()
                    } else {
                        vec![target.as_str().into()]
                    };
                    let event = serde_json::json!({
                        "sender": sender,
                        "type": kind,
                        "content": content,
                    });
                    for device in named {
                        queue
                            .entry(user_id.as_str().try_into().expect("a user id"))
                            .or_default()
                            .entry(device)
                            .or_default()
                            .push(serde_json::from_value(event.clone()).expect("an event"));
                    }
                }
            }
            ResponseTemplate::new(200).set_body_json(serde_json::json!({}))
        })
        // Before the mock of the preset, which takes a named device only.
        .with_priority(1)
        .mount(server.server())
        .await;
}

async fn deliver(server: &MatrixMockServer, queue: &Queue, client: &Client) {
    let waiting = {
        let mut queue = queue.lock().expect("the queue");
        queue
            .get_mut(client.user_id().expect("a user"))
            .and_then(|devices| devices.remove(client.device_id().expect("a device")))
            .unwrap_or_default()
    };
    for message in waiting {
        server
            .mock_sync()
            .ok_and_run(client, |sync| {
                sync.add_to_device_event(message.deserialize_as().expect("an event"));
            })
            .await;
    }
}

fn waiting_flow(queue: &Queue, client: &Client) -> Option<String> {
    let queue = queue.lock().expect("the queue");
    let message = queue
        .get(client.user_id()?)?
        .get(client.device_id()?)?
        .first()?
        .deserialize_as::<serde_json::Value>()
        .ok()?;
    message["content"]["transaction_id"]
        .as_str()
        .map(ToOwned::to_owned)
}

// Polls for 2 s, until the request reaches `client`.
async fn wait_for_flow(queue: &Queue, client: &Client) -> String {
    for _ in 0..100 {
        if let Some(flow_id) = waiting_flow(queue, client) {
            return flow_id;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the request didn't reach the verified device");
}

// Delivers both ways until Breve says something `wanted` accepts.
async fn until(
    server: &MatrixMockServer,
    queue: &Queue,
    devices: [&Client; 2],
    updates: &mut super::VerificationUpdateReceiver,
    wanted: impl Fn(&VerificationUpdate) -> bool,
) -> VerificationUpdate {
    for _ in 0..100 {
        for device in devices {
            deliver(server, queue, device).await;
        }
        while let Ok(Some(update)) =
            tokio::time::timeout(Duration::from_millis(50), updates.recv()).await
        {
            if wanted(&update) {
                return update;
            }
            assert!(
                !matches!(
                    update,
                    VerificationUpdate::Cancelled { .. } | VerificationUpdate::Failed { .. }
                ),
                "flow ended early: {update:?}"
            );
        }
    }
    panic!("Breve never said what the test waits for");
}

// Two devices of one account: `TRUSTED`, which holds the cross-signing keys,
// and `BREVE`, new and unverified. Each knows the keys of the other.
async fn two_devices(server: &MatrixMockServer, user: &OwnedUserId) -> (Client, Client, Queue) {
    server.mock_crypto_endpoints_preset().await;
    let trusted = server
        .client_builder_for_crypto_end_to_end(user, &owned_device_id!("TRUSTED"))
        .build()
        .await;
    let breve = server
        .client_builder_for_crypto_end_to_end(user, &owned_device_id!("BREVE"))
        .build()
        .await;
    trusted
        .encryption()
        .bootstrap_cross_signing(None)
        .await
        .expect("cross-signing");
    server.exchange_e2ee_identities(&trusted, &breve).await;
    for device in [&trusted, &breve] {
        server
            .mock_sync()
            .ok_and_run(device, |sync| {
                sync.add_change_device(user);
            })
            .await;
    }
    let queue: Queue = Arc::default();
    capture(
        server,
        user,
        [owned_device_id!("TRUSTED"), owned_device_id!("BREVE")],
        queue.clone(),
    )
    .await;
    (trusted, breve, queue)
}

#[test]
fn qr_scan_verifies_device() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let user: OwnedUserId = owned_user_id!("@alice:example.org");
        let (trusted, breve, queue) = two_devices(&server, &user).await;

        let (mut updates, controls) = start_self_verification(breve.clone())
            .await
            .expect("a request");
        let devices = [&trusted, &breve];
        let first = tokio::time::timeout(Duration::from_secs(5), updates.recv()).await;
        assert!(
            matches!(first, Ok(Some(VerificationUpdate::Asked))),
            "{first:?}"
        );

        let flow_id = wait_for_flow(&queue, &trusted).await;
        deliver(&server, &queue, &trusted).await;
        let request = trusted
            .encryption()
            .get_verification_request(&user, &flow_id)
            .await
            .expect("the verified device has the request");
        request
            .accept_with_methods(vec![
                VerificationMethod::QrCodeScanV1,
                VerificationMethod::ReciprocateV1,
            ])
            .await
            .expect("the accept");

        let shown = until(&server, &queue, devices, &mut updates, |u| {
            matches!(u, VerificationUpdate::Qr { .. })
        })
        .await;
        let VerificationUpdate::Qr { width, modules } = shown else {
            unreachable!();
        };
        assert_eq!(modules.len(), width * width, "a square of modules");
        let Some(Verification::QrV1(code)) =
            breve.encryption().get_verification(&user, &flow_id).await
        else {
            panic!("Breve holds the code it shows");
        };
        let data = QrVerificationData::from_bytes(code.to_bytes().expect("the bytes"))
            .expect("a code that reads");
        let scan = request
            .scan_qr_code(data)
            .await
            .expect("the scan")
            .expect("a flow from the scan");

        until(&server, &queue, devices, &mut updates, |u| {
            matches!(u, VerificationUpdate::QrScanned)
        })
        .await;
        controls
            .send(VerificationControl::Confirm)
            .expect("the flow listens");
        let done = until(&server, &queue, devices, &mut updates, |u| {
            matches!(u, VerificationUpdate::Done { .. })
        })
        .await;
        assert!(matches!(done, VerificationUpdate::Done { own: true }));
        assert!(scan.is_done(), "both sides done");
        let other = breve
            .encryption()
            .get_device(&user, "TRUSTED".into())
            .await
            .expect("a store")
            .expect("the other device");
        assert!(other.is_verified(), "scanner verified");
    });
}

// Sends a request from `breve` to its own account, which `trusted` accepts with QR only, and
// returns the flow ID.
async fn accepted_without_emoji(
    server: &MatrixMockServer,
    queue: &Queue,
    user: &OwnedUserId,
    trusted: &Client,
    breve: &Client,
) -> (
    matrix_sdk::encryption::verification::VerificationRequest,
    String,
) {
    let identity = breve
        .encryption()
        .request_user_identity(user)
        .await
        .expect("a request")
        .expect("an identity");
    let ours = identity.request_verification().await.expect("a request");
    let flow_id = wait_for_flow(queue, trusted).await;
    deliver(server, queue, trusted).await;
    trusted
        .encryption()
        .get_verification_request(user, &flow_id)
        .await
        .expect("the verified device has the request")
        .accept_with_methods(vec![
            VerificationMethod::QrCodeScanV1,
            VerificationMethod::ReciprocateV1,
        ])
        .await
        .expect("the accept");
    deliver(server, queue, breve).await;
    (ours, flow_id)
}

// A driver on an already ready request shows the code once, then reports `NoEmoji` if the other
// side has none.
#[test]
fn qr_shown_once_not_repeated() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let user: OwnedUserId = owned_user_id!("@alice:example.org");
        let (trusted, breve, queue) = two_devices(&server, &user).await;
        let (request, _) = accepted_without_emoji(&server, &queue, &user, &trusted, &breve).await;
        assert!(request.is_ready(), "the accept reached Breve");

        let (mut updates, controls) = super::spawn_driver(request);
        let devices = [&trusted, &breve];
        until(&server, &queue, devices, &mut updates, |u| {
            matches!(u, VerificationUpdate::Qr { .. })
        })
        .await;
        controls
            .send(VerificationControl::UseEmoji)
            .expect("the flow listens");
        let mut seen = Vec::new();
        while let Ok(Some(update)) =
            tokio::time::timeout(Duration::from_millis(300), updates.recv()).await
        {
            seen.push(update);
        }
        assert!(
            !seen
                .iter()
                .any(|u| matches!(u, VerificationUpdate::Qr { .. })),
            "code echo not shown: {seen:?}"
        );
        assert!(
            seen.iter()
                .any(|u| matches!(u, VerificationUpdate::NoEmoji)),
            "{seen:?}"
        );
    });
}

// Puts the public identity of another sign-in of `client`'s user in its store, as if the identity
// was reset elsewhere.
async fn replace_public_identity(client: &Client) {
    use matrix_sdk_base::crypto::store::types::{Changes, IdentityChanges};
    use matrix_sdk_base::crypto::store::CryptoStore;
    use matrix_sdk_base::crypto::{UserIdentity, UserIdentityData};

    let user = client.user_id().expect("a user");
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    let other = server
        .client_builder_for_crypto_end_to_end(user, &owned_device_id!("OTHER"))
        .build()
        .await;
    other
        .encryption()
        .bootstrap_cross_signing(None)
        .await
        .expect("cross-signing");
    let machine = other.olm_machine_for_testing().await;
    let identity = machine
        .as_ref()
        .expect("a machine")
        .get_identity(user, None)
        .await
        .expect("a store");
    let Some(UserIdentity::Own(identity)) = identity else {
        panic!("the other sign-in has an identity");
    };
    let changes = Changes {
        identities: IdentityChanges {
            changed: vec![UserIdentityData::Own((*identity).clone())],
            ..Default::default()
        },
        ..Default::default()
    };
    let machine = client.olm_machine_for_testing().await;
    let store = machine.as_ref().expect("a machine").store();
    CryptoStore::save_changes(&**store, changes)
        .await
        .expect("the store takes it");
}

#[test]
fn mismatched_keys_ask_for_recovery_key() {
    on_app_runtime(async {
        let server = MatrixMockServer::new().await;
        let user: OwnedUserId = owned_user_id!("@alice:example.org");
        let (trusted, breve, queue) = two_devices(&server, &user).await;
        // The device that holds the keys runs the driver here.
        let identity = trusted
            .encryption()
            .request_user_identity(&user)
            .await
            .expect("a request")
            .expect("an identity");
        let request = identity.request_verification().await.expect("a request");
        let flow_id = wait_for_flow(&queue, &breve).await;
        deliver(&server, &queue, &breve).await;
        breve
            .encryption()
            .get_verification_request(&user, &flow_id)
            .await
            .expect("the other device has the request")
            .accept()
            .await
            .expect("the accept");
        deliver(&server, &queue, &trusted).await;
        assert!(request.is_ready(), "the accept arrived");
        replace_public_identity(&trusted).await;

        let (mut updates, _controls) = super::spawn_driver(request);
        let end = tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(update) = updates.recv().await {
                if let VerificationUpdate::Cancelled { .. } | VerificationUpdate::Failed { .. } =
                    update
                {
                    return Some(update);
                }
            }
            None
        })
        .await
        .expect("the flow ends");
        let Some(VerificationUpdate::Cancelled { reason }) = end else {
            panic!("{end:?}");
        };
        assert!(reason.contains("recovery key"), "{reason}");
    });
}
