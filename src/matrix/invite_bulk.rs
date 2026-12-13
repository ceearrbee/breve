//! Declines many invites and blocks their senders with one write of the ignore list. Each change
//! clears every loaded room's cache in the SDK. Declines go one at a time ([`super::bulk`]).

use std::collections::BTreeSet;

use matrix_sdk::ruma::events::ignored_user_list::IgnoredUserListEventContent;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::{Client, Room};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Declined {
    pub failed: usize,
    /// The senders' block didn't write, but the declines went anyway.
    pub block_failed: bool,
    /// Invites whose sender didn't read. Nobody was blocked for them.
    pub sender_unknown: usize,
}

/// Distinct inviters excluding the user, plus the count of invites with an unreadable sender.
pub(crate) async fn inviters(invites: &[Room]) -> (Vec<OwnedUserId>, usize) {
    let mut found = BTreeSet::new();
    let mut unknown = 0;
    for room in invites {
        match room.invite_details().await {
            Ok(details) => {
                if Some(details.inviter_id.as_ref()) != room.client().user_id() {
                    found.insert(details.inviter_id);
                }
            }
            Err(error) => {
                tracing::debug!(%error, "failed to read invite sender");
                unknown += 1;
            }
        }
    }
    (found.into_iter().collect(), unknown)
}

fn add_ignored_users(list: &mut IgnoredUserListEventContent, users: &[OwnedUserId]) -> bool {
    let before = list.ignored_users.len();
    for user in users {
        list.ignored_users.entry(user.clone()).or_default();
    }
    list.ignored_users.len() != before
}

async fn block_all(client: &Client, users: &[OwnedUserId]) -> Result<(), matrix_sdk::Error> {
    let account = client.account();
    let mut list = account
        .account_data::<IgnoredUserListEventContent>()
        .await?
        .map(|raw| raw.deserialize())
        .transpose()?
        .unwrap_or_default();
    if add_ignored_users(&mut list, users) {
        account.set_account_data(list).await?;
    }
    Ok(())
}

pub(crate) async fn decline_all(client: &Client, invites: Vec<Room>, block: bool) -> Declined {
    let mut block_failed = false;
    let mut sender_unknown = 0;
    if block {
        let (inviter_ids, unknown) = inviters(&invites).await;
        sender_unknown = unknown;
        if let Err(error) = block_all(client, &inviter_ids).await {
            tracing::warn!(%error, "failed to block invite senders");
            block_failed = true;
        }
    }
    // An invite the homeserver no longer holds is dropped locally and counts as declined.
    let failed = super::bulk::each_paced(invites, super::bulk::PACING, |room| async move {
        super::room_settings::leave_room(&room)
            .await
            .map_err(|error| super::bulk::retry_of(&error))
    })
    .await;
    Declined {
        failed,
        block_failed,
        sender_unknown,
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_user_id, OwnedUserId};

    use super::*;

    #[test]
    fn listed_user_adds_no_write() {
        let alice: OwnedUserId = owned_user_id!("@alice:h");
        let bob: OwnedUserId = owned_user_id!("@bob:h");
        let mut list = IgnoredUserListEventContent::default();
        assert!(add_ignored_users(&mut list, &[alice.clone(), bob.clone()]));
        assert_eq!(list.ignored_users.len(), 2);
        assert!(!add_ignored_users(&mut list, &[alice]), "already blocked");
        assert!(!add_ignored_users(&mut list, &[]));
    }

    #[matrix_sdk_test::async_test]
    async fn test_block_writes_list_once() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use wiremock::matchers::{method, path_regex};
        use wiremock::{Mock, ResponseTemplate};
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        Mock::given(method("PUT"))
            .and(path_regex(r"/account_data/m\.ignored_user_list$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(server.server())
            .await;
        let users = [owned_user_id!("@alice:h"), owned_user_id!("@bob:h")];
        block_all(&client, &users).await.expect("one write");
    }
}
