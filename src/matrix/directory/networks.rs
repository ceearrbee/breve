//! Bridged networks on the user's homeserver (`GET /thirdparty/protocols`), each with its own
//! directory. The request takes no server, so other homeservers show none.

use matrix_sdk::ruma::api::client::thirdparty::get_protocols;
use matrix_sdk::Client;

use crate::matrix::support::{self, Endpoint, Verdict};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Network {
    pub protocol: String,
    pub desc: String,
    pub instance_id: String,
}

/// Networks with an instance ID, sorted by protocol then name. Returns `Err` on a failed read.
/// A homeserver with no bridge gives an empty list. One without the route has no bridge to list
/// and isn't asked again.
pub(crate) async fn networks(client: &Client) -> Result<Vec<Network>, super::DirectoryError> {
    let homeserver = client.homeserver().to_string();
    if support::not_served(&homeserver, Endpoint::ThirdPartyProtocols) {
        return Ok(Vec::new());
    }
    let response = match client.send(get_protocols::v3::Request::new()).await {
        Ok(response) => response,
        Err(error) if support::is_unrecognized(&error) => {
            support::record(
                &homeserver,
                Endpoint::ThirdPartyProtocols,
                Verdict::NotServed,
            );
            return Ok(Vec::new());
        }
        Err(error) => return Err(error.into()),
    };
    support::record(&homeserver, Endpoint::ThirdPartyProtocols, Verdict::Served);
    let mut out: Vec<Network> = response
        .protocols
        .into_iter()
        .flat_map(|(protocol, details)| {
            details.instances.into_iter().filter_map(move |instance| {
                Some(Network {
                    protocol: protocol.clone(),
                    desc: crate::matrix::clean_name(&instance.desc),
                    instance_id: instance.instance_id?,
                })
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.protocol, &a.desc).cmp(&(&b.protocol, &b.desc)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    #[async_test]
    async fn test_instance_with_id_is_network() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/thirdparty/protocols$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "irc": {
                    "user_fields": [], "location_fields": [], "icon": "",
                    "field_types": {},
                    "instances": [
                        {"desc": "Libera", "fields": {}, "network_id": "libera",
                         "instance_id": "irc-libera"},
                        {"desc": "No ID", "fields": {}, "network_id": "x"}
                    ]
                }
            })))
            .mount(server.server())
            .await;
        let got = super::networks(&client).await.expect("read");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].protocol, "irc");
        assert_eq!(got[0].desc, "Libera");
        assert_eq!(got[0].instance_id, "irc-libera");
    }

    #[async_test]
    async fn test_no_bridge_gives_empty_list() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/thirdparty/protocols$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .mount(server.server())
            .await;
        assert!(super::networks(&client).await.expect("read").is_empty());
    }

    #[async_test]
    async fn test_unrecognized_networks_empty_asked_once() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("GET"))
            .and(path_regex(r"/thirdparty/protocols$"))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(serde_json::json!({"errcode": "M_UNRECOGNIZED", "error": "no"})),
            )
            .expect(1)
            .mount(server.server())
            .await;
        assert!(super::networks(&client).await.expect("empty").is_empty());
        assert!(super::networks(&client).await.expect("empty").is_empty());
    }
}
