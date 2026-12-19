use std::sync::{Arc, Mutex};

use matrix_sdk::ruma::owned_user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk::Client;
use matrix_sdk_test::async_test;
use serde_json::{json, Value};
use wiremock::matchers::{header_exists, method, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

use super::*;

fn own_field(field: &str) -> String {
    format!(r"/profile/[^/]*example[^/]*/{}$", field.replace('.', r"\."))
}

async fn record_puts(server: &MatrixMockServer, field: &str) -> Arc<Mutex<Vec<Value>>> {
    let sent = Arc::new(Mutex::new(Vec::new()));
    let log = sent.clone();
    Mock::given(method("PUT"))
        .and(path_regex(own_field(field)))
        .respond_with(move |request: &Request| {
            log.lock()
                .expect("the lock")
                .push(serde_json::from_slice::<Value>(&request.body).expect("a JSON body"));
            ResponseTemplate::new(200).set_body_json(json!({}))
        })
        .mount(server.server())
        .await;
    sent
}

async fn client(server: &MatrixMockServer) -> Client {
    server.client_builder().build().await
}

fn refusal(status: u16) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({
        "errcode": "M_FORBIDDEN",
        "error": "no"
    }))
}

#[async_test]
async fn test_time_zone_uses_spec_key() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    let sent = record_puts(&server, TIME_ZONE).await;

    set_time_zone(&client, "Europe/Berlin")
        .await
        .expect("the write");

    assert_eq!(
        sent.lock().expect("the lock").as_slice(),
        [json!({"m.tz": "Europe/Berlin"})]
    );
}

#[async_test]
async fn test_time_zone_refusal_has_message() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    Mock::given(method("PUT"))
        .and(path_regex(own_field(TIME_ZONE)))
        .respond_with(refusal(403))
        .mount(server.server())
        .await;

    let error = set_time_zone(&client, "Europe/Berlin")
        .await
        .expect_err("a refusal");
    assert!(!error.is_empty());
}

#[async_test]
async fn test_cleared_time_zone_deletes_field() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    Mock::given(method("DELETE"))
        .and(path_regex(own_field(TIME_ZONE)))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server.server())
        .await;

    clear_time_zone(&client).await.expect("the delete");
}

#[async_test]
async fn test_empty_status_deletes_field() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    Mock::given(method("DELETE"))
        .and(path_regex(own_field(STATUS_UNSTABLE)))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server.server())
        .await;
    let sent = record_puts(&server, STATUS_UNSTABLE).await;

    set_status(&client, " ", "").await.expect("the delete");

    assert!(sent.lock().expect("the lock").is_empty());
}

#[async_test]
async fn test_status_is_trimmed() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    let sent = record_puts(&server, STATUS_UNSTABLE).await;

    set_status(&client, " 🌙 ", "  away for lunch ")
        .await
        .expect("the write");

    let sent = sent.lock().expect("the lock");
    let (emoji, line) = status_parts(&sent[0][STATUS_UNSTABLE]);
    assert_eq!((emoji.as_str(), line.as_str()), ("🌙", "away for lunch"));
    assert!(!sent[0].to_string().contains("  away"));
}

#[async_test]
async fn test_profile_read_carries_token() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]*bo[^/]*$"))
        .and(header_exists("authorization"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"m.tz": "UTC", "displayname": "Bo"})),
        )
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]*bo[^/]*$"))
        .respond_with(refusal(401))
        .mount(server.server())
        .await;

    let fields = read_fields(&client, &owned_user_id!("@bob:localhost"))
        .await
        .expect("the read");

    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].key, TIME_ZONE);
}

#[async_test]
async fn test_refused_read_errors_without_status() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/"))
        .respond_with(refusal(401))
        .mount(server.server())
        .await;

    assert!(read_fields(&client, &owned_user_id!("@bob:localhost"))
        .await
        .is_err());
    assert_eq!(my_status(&client).await, None);
}

#[async_test]
async fn test_own_status_reads_back() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]*example[^/]*$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "org.matrix.msc4426.status": {"emoji": "🌙", "text": "Away"}
        })))
        .mount(server.server())
        .await;

    assert_eq!(
        my_status(&client).await,
        Some(("🌙".to_owned(), "Away".to_owned()))
    );
}

#[async_test]
async fn test_versions_failure_hides_controls() {
    let server = MatrixMockServer::new().await;
    server.mock_versions().error500().mount().await;
    let client = server.client_builder().no_server_versions().build().await;
    assert_eq!(supports_extended_profiles(&client).await, None);
}

#[async_test]
async fn test_matrix_1_16_takes_fields() {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_versions(vec!["v1.16"])
        .ok()
        .mount()
        .await;
    let client = server.client_builder().no_server_versions().build().await;
    assert_eq!(supports_extended_profiles(&client).await, Some(true));
}

#[async_test]
async fn test_stable_flag_enables_profile_fields() {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_versions(vec!["v1.12"])
        .with_feature("uk.tcpip.msc4133.stable", true)
        .ok()
        .mount()
        .await;
    let client = server.client_builder().no_server_versions().build().await;
    assert_eq!(supports_extended_profiles(&client).await, Some(true));
}

#[async_test]
async fn test_no_flag_disables_profile_fields() {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_versions(vec!["v1.12"])
        .ok()
        .mount()
        .await;
    let client = server.client_builder().no_server_versions().build().await;
    assert_eq!(supports_extended_profiles(&client).await, Some(false));
}

async fn own_profile(server: &MatrixMockServer, answer: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path_regex(r"/profile/[^/]*example[^/]*$"))
        .respond_with(answer)
        .mount(server.server())
        .await;
}

#[async_test]
async fn test_zone_load_server_error_surfaces() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    own_profile(&server, ResponseTemplate::new(500)).await;
    assert!(my_time_zone(&client).await.is_err());
}

fn coded(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "errcode": code, "error": "x" }))
}

#[async_test]
async fn test_error_responses_are_failures() {
    use crate::domain::error_text::Reason;
    let cases = [
        (coded(404, "M_UNRECOGNIZED"), Some(Reason::Unsupported)),
        (ResponseTemplate::new(404).set_body_string("<html>"), None),
        (coded(429, "M_LIMIT_EXCEEDED"), Some(Reason::RateLimited)),
        (coded(403, "M_FORBIDDEN"), Some(Reason::ReadRefused)),
    ];
    for (answer, reason) in cases {
        let server = MatrixMockServer::new().await;
        let client = client(&server).await;
        own_profile(&server, answer).await;
        let failure = my_time_zone(&client).await.expect_err("not an answer");
        assert_eq!(failure.reason, reason);
    }
}

#[async_test]
async fn test_profile_zone_or_none_answers() {
    let server = MatrixMockServer::new().await;
    let one = client(&server).await;
    own_profile(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({ "m.tz": "Europe/Berlin" })),
    )
    .await;
    assert_eq!(
        my_time_zone(&one).await.ok(),
        Some(Some("Europe/Berlin".to_owned()))
    );

    let server = MatrixMockServer::new().await;
    let other = client(&server).await;
    own_profile(&server, coded(404, "M_NOT_FOUND")).await;
    assert_eq!(my_time_zone(&other).await.ok(), Some(None));
}
