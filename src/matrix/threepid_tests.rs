use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::async_test;
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path_regex};
use wiremock::{Mock, ResponseTemplate};

use super::*;

async fn signed_in(server: &MatrixMockServer) -> Client {
    server.client_builder().build().await
}

fn mount(server: &MatrixMockServer, verb: &str, path: &str, answer: ResponseTemplate) -> Mock {
    let _ = server;
    Mock::given(method(verb))
        .and(path_regex(path))
        .respond_with(answer)
}

#[async_test]
async fn test_addresses_of_account_are_read() {
    let server = MatrixMockServer::new().await;
    let client = signed_in(&server).await;
    mount(&server, "GET", r"/account/3pid$", ResponseTemplate::new(200).set_body_json(json!({
        "threepids": [
            { "medium": "email", "address": "me@example.org", "validated_at": 1, "added_at": 1 },
            { "medium": "msisdn", "address": "14035550100", "validated_at": 1, "added_at": 1 },
        ]
    })))
    .mount(server.server())
    .await;
    let found = list_threepids(&client).await.expect("the addresses");
    assert_eq!(found.len(), 2);
    assert!(found[0].is_email());
    assert!(!found[1].is_email());
}

#[async_test]
async fn test_unloaded_contact_list_errors() {
    let server = MatrixMockServer::new().await;
    let client = signed_in(&server).await;
    mount(
        &server,
        "GET",
        r"/account/3pid$",
        ResponseTemplate::new(500),
    )
    .mount(server.server())
    .await;
    assert!(list_threepids(&client).await.is_err());
}

#[async_test]
async fn test_removal_names_medium_and_address() {
    let server = MatrixMockServer::new().await;
    let client = signed_in(&server).await;
    Mock::given(method("POST"))
        .and(path_regex(r"/account/3pid/delete$"))
        .and(body_partial_json(
            json!({ "medium": "email", "address": "me@example.org" }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "id_server_unbind_result": "no-support" })),
        )
        .expect(1)
        .mount(server.server())
        .await;
    let contact = Threepid {
        medium: Medium::Email,
        address: "me@example.org".to_owned(),
    };
    remove_threepid(&client, &contact).await.expect("removed");
}

#[async_test]
async fn test_add_asks_password_then_adds() {
    let server = MatrixMockServer::new().await;
    let client = signed_in(&server).await;
    mount(
        &server,
        "POST",
        r"/account/3pid/email/requestToken$",
        ResponseTemplate::new(200).set_body_json(json!({ "sid": "s1" })),
    )
    .mount(server.server())
    .await;
    let check = send_email_check(&client, " me@example.org ")
        .await
        .expect("a check");

    Mock::given(method("POST"))
        .and(path_regex(r"/account/3pid/add$"))
        .and(body_partial_json(
            json!({ "auth": { "type": "m.login.password" } }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server.server())
        .await;
    mount(
        &server,
        "POST",
        r"/account/3pid/add$",
        ResponseTemplate::new(401).set_body_json(json!({
            "flows": [{ "stages": ["m.login.password"] }],
            "params": {},
            "session": "uia1",
        })),
    )
    .mount(server.server())
    .await;

    let confirm = begin_add(&client, &check).await.expect("a confirm");
    let Confirm::Password { session } = confirm else {
        panic!("a password, not {confirm:?}");
    };
    let proof = Proof::Password {
        session,
        password: "secret".to_owned(),
    };
    finish_add(&client, &check, proof).await.expect("added");
}

#[async_test]
async fn test_add_before_link_reports_wait() {
    let server = MatrixMockServer::new().await;
    let client = signed_in(&server).await;
    mount(
        &server,
        "POST",
        r"/account/3pid/email/requestToken$",
        ResponseTemplate::new(200).set_body_json(json!({ "sid": "s1" })),
    )
    .mount(server.server())
    .await;
    mount(
        &server,
        "POST",
        r"/account/3pid/add$",
        ResponseTemplate::new(400).set_body_json(json!({
            "errcode": "M_THREEPID_AUTH_FAILED",
            "error": "not validated",
        })),
    )
    .mount(server.server())
    .await;
    let check = send_email_check(&client, "me@example.org")
        .await
        .expect("a check");
    let failure = begin_add(&client, &check).await.expect_err("not yet");
    assert!(link_not_opened(&failure), "{}", failure.text);
    assert_eq!(wait_again(&check, &failure), Some(WaitAgain::Link));
}

#[test]
fn phone_check_waits_without_code() {
    let failure = Failure::text("[400 / M_THREEPID_AUTH_FAILED] not validated");
    let check = |submit_url: Option<&str>| ContactCheck {
        secret: ClientSecret::new(),
        sid: matrix_sdk::ruma::OwnedSessionId::try_from("sid").expect("a sid"),
        phone: true,
        submit_url: submit_url.map(ToOwned::to_owned),
    };
    assert_eq!(wait_again(&check(None), &failure), Some(WaitAgain::Text));
    assert_eq!(
        wait_again(&check(Some("https://id.example.org/submit")), &failure),
        None
    );
    assert_eq!(
        wait_again(&check(None), &Failure::text("M_FORBIDDEN")),
        None
    );
}

#[test]
fn phone_needs_plus_digits() {
    assert_eq!(
        phone_number(" +1 (403) 555-0100 ").as_deref(),
        Some("+14035550100")
    );
    assert_eq!(
        phone_number("+44.20.7946.0018").as_deref(),
        Some("+442079460018")
    );
    assert_eq!(
        phone_number("+1\u{a0}403\u{202f}555\u{2011}0100").as_deref(),
        Some("+14035550100")
    );
    // "(0)" is the trunk zero of a call inside the country, and the international form drops it.
    assert_eq!(
        phone_number("+44 (0) 20 7946 0018").as_deref(),
        Some("+442079460018")
    );
    for refused in [
        "+0 20 7946 0018",
        "4035550100",
        "+",
        "+12345",
        "+1234567890123456",
        "+1 403 555 01OO",
        "",
    ] {
        assert_eq!(phone_number(refused), None, "{refused}");
    }
}

async fn phone_check(
    server: &MatrixMockServer,
    answer: serde_json::Value,
) -> Result<ContactCheck, Failure> {
    let client = signed_in(server).await;
    Mock::given(method("POST"))
        .and(path_regex(r"/account/3pid/msisdn/requestToken$"))
        .and(body_partial_json(
            json!({ "phone_number": "+14035550100", "country": "CA" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(server.server())
        .await;
    send_phone_check(&client, "CA", "+14035550100").await
}

#[async_test]
async fn test_phone_check_needs_secure_url() {
    let server = MatrixMockServer::new().await;
    let none = phone_check(&server, json!({ "sid": "p1" }))
        .await
        .expect("a check with no code step");
    assert!(none.is_phone() && !none.takes_code());
    let server = MatrixMockServer::new().await;
    let plain = phone_check(&server, json!({ "sid": "p1", "submit_url": "http://hs/x" })).await;
    assert!(plain.is_err());
    let server = MatrixMockServer::new().await;
    let secure = json!({ "sid": "p1", "submit_url": "https://hs/x" });
    let check = phone_check(&server, secure).await.expect("a check");
    assert!(check.is_phone() && check.takes_code());
}

#[test]
fn code_right_wrong_error() {
    assert_eq!(parse_code_response(200, br#"{"success":true}"#), Ok(true));
    assert_eq!(parse_code_response(200, br#"{"success":false}"#), Ok(false));
    assert_eq!(parse_code_response(200, b"not json"), Ok(false));
    let wrong = br#"{"errcode":"M_THREEPID_AUTH_FAILED","error":"bad"}"#;
    assert_eq!(parse_code_response(400, wrong), Ok(false));
    assert!(parse_code_response(500, b"").is_err());
}
