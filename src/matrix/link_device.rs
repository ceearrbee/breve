//! Links a new device with a QR code (MSC4108). This device shows it, the new device scans it and
//! shows two digits to type here. [`start`] sends each step as a [`LinkUpdate`].

use futures_util::StreamExt;
use matrix_sdk::authentication::oauth::qrcode::{
    CheckCodeSender, ContinuationMessageSender, GeneratedQrProgress, GrantLoginProgress,
    QRCodeGrantLoginError,
};
use matrix_sdk::Client;
use tokio::sync::mpsc::UnboundedSender;

use crate::domain::link_device::Failure;

#[derive(Clone, Debug)]
pub(crate) enum LinkUpdate {
    /// `modules` holds `width` per side, row by row, and `true` is dark.
    Qr {
        width: usize,
        modules: Vec<bool>,
    },
    /// The new device scanned the code. The user types its two digits.
    AskCode(CheckCodeSender),
    /// The homeserver asks the user to approve the new device on this page.
    Approve {
        url: String,
        go_on: ContinuationMessageSender,
    },
    Sending,
    Done,
    Failed(Failure),
}

pub(crate) fn available(client: &Client) -> bool {
    client.oauth().full_session().is_some()
}

/// Ends when the receiver drops or the task aborts.
pub(crate) async fn start(client: Client, updates: UnboundedSender<LinkUpdate>) {
    let oauth = client.oauth();
    // The new device supplies the approval page URL. Only issuer hosts may open.
    let issuer = match oauth.server_metadata().await {
        Ok(metadata) => {
            let mut hosts = vec![metadata.issuer];
            hosts.extend(metadata.device_authorization_endpoint);
            hosts
        }
        Err(error) => {
            tracing::warn!(%error, "failed to read homeserver OAuth issuer");
            let _ = updates.send(LinkUpdate::Failed(Failure::Unsupported));
            return;
        }
    };
    let grant = oauth.grant_login_with_qr_code().generate();
    let mut progress = grant.subscribe_to_progress();
    let forward = updates.clone();
    let steps = async move {
        while let Some(step) = progress.next().await {
            let update = match update_of(step) {
                Some(LinkUpdate::Approve { url, go_on }) if !page_of_issuer(&url, &issuer) => {
                    tracing::warn!("new device approval page not on issuer");
                    let _ = go_on.cancel().await;
                    LinkUpdate::Failed(Failure::Other)
                }
                Some(update) => update,
                None => continue,
            };
            if forward.send(update).is_err() {
                break;
            }
        }
    };
    let result = tokio::select! {
        result = std::future::IntoFuture::into_future(grant) => result,
        () = steps => return,
    };
    let _ = updates.send(match result {
        Ok(()) => LinkUpdate::Done,
        Err(error) => {
            tracing::warn!(%error, "linking new device did not finish");
            LinkUpdate::Failed(failure_of(&error))
        }
    });
}

fn update_of(step: GrantLoginProgress<GeneratedQrProgress>) -> Option<LinkUpdate> {
    match step {
        GrantLoginProgress::Starting | GrantLoginProgress::Done => None,
        GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrReady(data)) => {
            qr_of(&data.to_bytes())
        }
        GrantLoginProgress::EstablishingSecureChannel(GeneratedQrProgress::QrScanned(sender)) => {
            Some(LinkUpdate::AskCode(sender))
        }
        GrantLoginProgress::WaitingForAuth {
            verification_uri,
            continuation_sender,
        } => Some(LinkUpdate::Approve {
            url: verification_uri.to_string(),
            go_on: continuation_sender,
        }),
        GrantLoginProgress::SyncingSecrets => Some(LinkUpdate::Sending),
    }
}

// `https` on one of the issuer hosts (the issuer and the OAuth device endpoint).
fn page_of_issuer(page: &str, issuer: &[url::Url]) -> bool {
    url::Url::parse(page).is_ok_and(|page| {
        page.scheme() == "https"
            && page.host_str().is_some()
            && issuer
                .iter()
                .any(|known| page.host_str() == known.host_str())
    })
}

fn qr_of(bytes: &[u8]) -> Option<LinkUpdate> {
    use matrix_sdk_base::crypto::matrix_sdk_qrcode::qrcode::QrCode;
    let code = QrCode::new(bytes)
        .inspect_err(|error| tracing::warn!(%error, "failed to encode the link code"))
        .ok()?;
    let modules = code
        .to_colors()
        .into_iter()
        .map(|color| color.select(true, false))
        .collect();
    Some(LinkUpdate::Qr {
        width: code.width(),
        modules,
    })
}

fn failure_of(error: &QRCodeGrantLoginError) -> Failure {
    match error {
        QRCodeGrantLoginError::MissingSecretsBackup(_) => Failure::NoRecovery,
        QRCodeGrantLoginError::InvalidCheckCode => Failure::WrongCode,
        QRCodeGrantLoginError::NotFound => Failure::Expired,
        QRCodeGrantLoginError::UnsupportedProtocol(_) => Failure::Unsupported,
        QRCodeGrantLoginError::DeviceIDAlreadyInUse => Failure::DeviceInUse,
        _ => Failure::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_issuer_page_opens() {
        let issuer = [
            url::Url::parse("https://auth.example.org/").expect("a URL"),
            url::Url::parse("https://mas.example.org/oauth2/device").expect("a URL"),
        ];
        assert!(
            page_of_issuer("https://mas.example.org/link", &issuer),
            "the device endpoint"
        );
        assert!(page_of_issuer(
            "https://auth.example.org/link?code=1",
            &issuer
        ));
        assert!(!page_of_issuer("http://auth.example.org/link", &issuer));
        assert!(!page_of_issuer("https://evil.example/link", &issuer));
        assert!(!page_of_issuer("file:///etc/passwd", &issuer));
        assert!(!page_of_issuer("not a url", &issuer));
    }

    #[test]
    fn sdk_refusal_has_own_kind() {
        assert_eq!(
            failure_of(&QRCodeGrantLoginError::InvalidCheckCode),
            Failure::WrongCode
        );
        assert_eq!(
            failure_of(&QRCodeGrantLoginError::NotFound),
            Failure::Expired
        );
        assert_eq!(
            failure_of(&QRCodeGrantLoginError::DeviceIDAlreadyInUse),
            Failure::DeviceInUse
        );
        assert_eq!(
            failure_of(&QRCodeGrantLoginError::MissingSecretsBackup(None)),
            Failure::NoRecovery
        );
        assert_eq!(
            failure_of(&QRCodeGrantLoginError::Unknown("x".to_owned())),
            Failure::Other
        );
    }

    #[test]
    fn link_code_is_square() {
        let Some(LinkUpdate::Qr { width, modules }) = qr_of(b"MATRIX\x02\x03 a link") else {
            panic!("a code");
        };
        assert_eq!(modules.len(), width * width);
        assert!(modules.iter().any(|dark| *dark));
    }

    #[matrix_sdk_test::async_test]
    async fn test_only_oauth_session_can_link() {
        let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        assert!(!available(&client));
    }
}
