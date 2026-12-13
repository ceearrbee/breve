//! Profile of the signed-in account, for the identity header and the account window.

use matrix_sdk::Client;

/// Display name (else localpart), user ID and a small avatar thumbnail. On error the caller
/// keeps what it shows.
pub(crate) async fn account_profile(client: &Client) -> Result<AccountProfile, matrix_sdk::Error> {
    let chosen = super::super::account::account_name(client)
        .await?
        .filter(|name| !name.is_empty());
    let format =
        matrix_sdk::media::MediaFormat::Thumbnail(matrix_sdk::media::MediaThumbnailSettings::new(
            matrix_sdk::ruma::UInt::from(64u32),
            matrix_sdk::ruma::UInt::from(64u32),
        ));
    let avatar = client
        .account()
        .get_avatar(format)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "failed to load account picture");
            None
        });
    let mut profile = AccountProfile::bare(client);
    if let Some(name) = chosen {
        profile.display_name = name;
    }
    profile.avatar = avatar;
    Ok(profile)
}

impl AccountProfile {
    /// Uses the localpart as the name, with no avatar, until the homeserver answers.
    pub(crate) fn bare(client: &Client) -> Self {
        Self {
            display_name: client
                .user_id()
                .map(|id| id.localpart().to_owned())
                .unwrap_or_default(),
            user_id: client
                .user_id()
                .map(matrix_sdk::ruma::UserId::to_string)
                .unwrap_or_default(),
            avatar: None,
        }
    }
}

pub(crate) struct AccountProfile {
    pub display_name: String,
    pub user_id: String,
    pub avatar: Option<Vec<u8>>,
}
