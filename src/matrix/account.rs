//! Profile and password edits for the signed-in account. They are thin wrappers over
//! `matrix_sdk::Account`.

use matrix_sdk::ruma::api::client::uiaa;
use matrix_sdk::ruma::{MxcUri, OwnedMxcUri};
use matrix_sdk::Client;

#[derive(Debug, thiserror::Error)]
pub(crate) enum AccountError {
    #[error(transparent)]
    Sdk(#[from] matrix_sdk::Error),
    #[error(transparent)]
    Http(#[from] matrix_sdk::HttpError),
    #[error("unrecognized image type")]
    Mime,
    #[error("could not read the file")]
    BadInput,
}

from_panicked!(AccountError, |panicked| Self::Sdk(panicked.into()));

/// `None` if unset or empty. Homeservers answer an unset name with `M_NOT_FOUND` or `null`,
/// and the SDK's profile-field read fails on `null`.
pub(crate) async fn account_name(client: &Client) -> matrix_sdk::Result<Option<String>> {
    use matrix_sdk::ruma::api::client::profile::get_display_name;
    let user_id = client
        .user_id()
        .ok_or(matrix_sdk::Error::AuthenticationRequired)?;
    #[expect(deprecated)]
    let request = get_display_name::v3::Request::new(user_id.to_owned());
    let read = client
        .send(request)
        .with_request_config(matrix_sdk::config::RequestConfig::short_retry().force_auth())
        .await
        .map(|response| response.displayname.filter(|name| !name.is_empty()))
        .map_err(Into::into);
    unset_is_none(read)
}

pub(crate) async fn account_avatar_url(client: &Client) -> matrix_sdk::Result<Option<OwnedMxcUri>> {
    unset_is_none(client.account().get_avatar_url().await)
}

/// Maps `M_NOT_FOUND` (an unset profile field) to `None` and leaves other errors as errors.
pub(crate) fn unset_is_none<T>(
    read: matrix_sdk::Result<Option<T>>,
) -> matrix_sdk::Result<Option<T>> {
    use matrix_sdk::ruma::api::error::ErrorKind;
    match read {
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            Ok(None)
        }
        other => other,
    }
}

/// Answers the server's password UIAA by resubmitting with the current password.
pub(crate) async fn change_password(
    client: &Client,
    current_password: String,
    new_password: &str,
) -> Result<(), AccountError> {
    let account = client.account();
    // Unauthenticated first try, to get the UIAA session token.
    let Err(error) = account.change_password(new_password, None).await else {
        return Ok(());
    };
    let Some(info) = error.as_uiaa_response() else {
        return Err(error.into());
    };
    let user = client
        .user_id()
        .map(matrix_sdk::ruma::UserId::to_string)
        .unwrap_or_default();
    let mut auth = uiaa::Password::new(
        uiaa::UserIdentifier::from(uiaa::MatrixUserIdentifier::new(user)),
        current_password,
    );
    auth.session = info.session.clone();
    account
        .change_password(new_password, Some(uiaa::AuthData::Password(auth)))
        .await?;
    Ok(())
}

/// An empty name clears it.
pub(crate) async fn set_display_name(client: &Client, name: &str) -> Result<(), AccountError> {
    let name = name.trim();
    client
        .account()
        .set_display_name((!name.is_empty()).then_some(name))
        .await?;
    Ok(())
}

pub(crate) async fn set_avatar(
    client: &Client,
    mime: &str,
    data: Vec<u8>,
) -> Result<(), AccountError> {
    let mime: mime::Mime = mime.parse().map_err(|_| AccountError::Mime)?;
    let uploaded = super::media::upload_media(client, &mime, data).await?;
    client
        .account()
        .set_avatar_url(Some(&uploaded.content_uri))
        .await?;
    Ok(())
}

const AVATAR_FILE_MAX: u64 = 20 * 1024 * 1024;

// Guards against a slash command uploading a key or document by mistake.
fn avatar_upload_check(mime: &str, len: u64) -> Result<(), AccountError> {
    if len > AVATAR_FILE_MAX {
        return Err(AccountError::BadInput);
    }
    if !mime.starts_with("image/") {
        return Err(AccountError::Mime);
    }
    Ok(())
}

pub(crate) async fn read_avatar_file(
    path: &std::path::Path,
) -> Result<(String, Vec<u8>), AccountError> {
    use std::io::Read;
    let owned = path.to_owned();
    let data = crate::support::runtime::spawn_blocking_tokio(move || {
        let mut data = Vec::new();
        std::fs::File::open(owned)?
            .take(AVATAR_FILE_MAX + 1)
            .read_to_end(&mut data)?;
        Ok::<_, std::io::Error>(data)
    })
    .await
    .unwrap_or_else(|panicked| Err(std::io::Error::other(panicked)))
    .map_err(|_| AccountError::BadInput)?;
    let mime = super::media::mime_of(path, &data);
    avatar_upload_check(&mime, data.len() as u64)?;
    Ok((mime, data))
}

/// Unlike `Account::upload_avatar`, it doesn't set the account avatar.
pub(crate) async fn upload_avatar_file(
    client: &Client,
    path: &std::path::Path,
) -> Result<OwnedMxcUri, AccountError> {
    let (mime, data) = read_avatar_file(path).await?;
    let mime = mime.parse().map_err(|_| AccountError::Mime)?;
    Ok(super::media::upload_media(client, &mime, data)
        .await?
        .content_uri)
}

pub(crate) async fn set_avatar_mxc(client: &Client, mxc: &MxcUri) -> Result<(), AccountError> {
    client.account().set_avatar_url(Some(mxc)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{avatar_upload_check, AccountError, AVATAR_FILE_MAX};

    #[test]
    fn avatar_upload_checks_type_size() {
        assert!(avatar_upload_check("image/png", 1024).is_ok());
        assert!(matches!(
            avatar_upload_check("text/plain", 10),
            Err(AccountError::Mime)
        ));
        assert!(matches!(
            avatar_upload_check("application/octet-stream", 10),
            Err(AccountError::Mime)
        ));
        assert!(matches!(
            avatar_upload_check("image/png", AVATAR_FILE_MAX + 1),
            Err(AccountError::BadInput)
        ));
    }
}
