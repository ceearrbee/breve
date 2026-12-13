//! Notification keyword rules (words that highlight besides the user's name), as thin wrappers
//! over `notification_rules::settings`.

use matrix_sdk::notification_settings::NotificationSettings;
use matrix_sdk::Client;

pub(crate) async fn keywords(client: &Client) -> Vec<String> {
    sorted(&super::notification_rules::settings(client).await).await
}

async fn sorted(settings: &NotificationSettings) -> Vec<String> {
    let mut keywords: Vec<String> = settings.enabled_keywords().await.into_iter().collect();
    keywords.sort();
    keywords
}

/// Adds or re-enables a keyword. The store learns of the change at the next sync, and the returned
/// list comes from the settings that wrote it.
pub(crate) async fn add_keyword(client: &Client, keyword: String) -> Result<Vec<String>, String> {
    let settings = super::notification_rules::settings(client).await;
    settings
        .add_keyword(keyword)
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?;
    Ok(sorted(&settings).await)
}

pub(crate) async fn remove_keyword(
    client: &Client,
    keyword: String,
) -> Result<Vec<String>, String> {
    let settings = super::notification_rules::settings(client).await;
    settings
        .remove_keyword(&keyword)
        .await
        .map_err(|error| crate::domain::error_text::Failure::from(error).to_string())?;
    Ok(sorted(&settings).await)
}

#[cfg(test)]
mod sdk_tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::*;

    async fn rule_writes_answer(server: &MatrixMockServer, status: u16) {
        let body = if status == 200 {
            json!({})
        } else {
            json!({"errcode": "M_FORBIDDEN", "error": "No"})
        };
        Mock::given(method("PUT"))
            .and(path_regex(r"^/_matrix/client/v3/pushrules/global/"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .expect(1..)
            .mount(server.server())
            .await;
    }

    #[async_test]
    async fn test_keyword_round_trips() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        rule_writes_answer(&server, 200).await;

        let after = add_keyword(&client, "deploy".to_owned())
            .await
            .expect("the keyword");
        assert_eq!(after, ["deploy"]);
    }

    #[async_test]
    async fn test_refused_keyword_is_error() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        rule_writes_answer(&server, 403).await;

        assert!(add_keyword(&client, "deploy".to_owned()).await.is_err());
    }

    #[async_test]
    async fn test_removed_keyword_leaves_list() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        crate::matrix::set_session_active(true);
        rule_writes_answer(&server, 200).await;
        Mock::given(method("DELETE"))
            .and(path_regex(
                r"^/_matrix/client/v3/pushrules/global/content/deploy$",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;

        add_keyword(&client, "deploy".to_owned())
            .await
            .expect("the keyword");
        let after = remove_keyword(&client, "deploy".to_owned())
            .await
            .expect("the removal");
        assert!(after.is_empty(), "{after:?}");
    }
}
