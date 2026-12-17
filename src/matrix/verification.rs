//! Device verification by SAS emoji or QR code. A tokio task owns the SDK request and its SAS or QR
//! verification, and the UI gets [`VerificationUpdate`]s and sends [`VerificationControl`]s.

use std::pin::Pin;

use futures_util::{Stream, StreamExt};
use matrix_sdk::encryption::verification::{
    Emoji, QrVerification, QrVerificationState, SasState, SasVerification, Verification,
    VerificationRequest, VerificationRequestState,
};
use matrix_sdk::ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent;
use matrix_sdk::ruma::events::room::message::{MessageType, OriginalSyncRoomMessageEvent};
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::{Client, Room};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::encryption::EncryptionError;

#[derive(Debug, Clone)]
pub(crate) enum VerificationUpdate {
    Requested {
        other_device: String,
    },
    Asked,
    Ready,
    /// QR code: `width` modules per row, `true` for dark. Emoji remain available.
    Qr {
        width: usize,
        modules: Vec<bool>,
    },
    /// The other device scanned the code. The user must confirm.
    QrScanned,
    /// The other device can't compare emoji, so only the QR code remains.
    NoEmoji,
    Sas {
        emojis: Vec<(String, String)>,
    },
    /// `own` is true when the verified device belongs to this account, not another user.
    Done {
        own: bool,
    },
    Cancelled {
        reason: String,
    },
    Failed {
        error: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerificationControl {
    Accept,
    UseEmoji,
    Confirm,
    Mismatch,
    Cancel,
}

pub(crate) type VerificationUpdateReceiver = UnboundedReceiver<VerificationUpdate>;
pub(crate) type VerificationControlSender = UnboundedSender<VerificationControl>;

/// Incoming request from [`listen_incoming`]: another device of this account, or another user in a
/// room.
#[derive(Debug, Clone)]
pub(crate) struct IncomingVerification {
    pub user_id: OwnedUserId,
    pub flow_id: String,
    /// The request comes from this account. It verifies a device.
    pub own: bool,
    pub name: Option<String>,
}

// Only requests the other side started that are still open go to the user.
fn worth_asking(we_started: bool, finished: bool) -> bool {
    !we_started && !finished
}

fn addressed_to(to: &matrix_sdk::ruma::UserId, own: Option<&matrix_sdk::ruma::UserId>) -> bool {
    own == Some(to)
}

pub(crate) type IncomingReceiver = UnboundedReceiver<IncomingVerification>;

/// Forwards to-device (other device) and in-room (other user) requests to the UI for the session.
pub(crate) fn listen_incoming(client: &Client) -> IncomingReceiver {
    let (tx, rx) = mpsc::unbounded_channel();
    let to_device_tx = tx.clone();
    client.add_event_handler(
        move |ev: ToDeviceKeyVerificationRequestEvent, client: Client| {
            let tx = to_device_tx.clone();
            async move {
                // A to-device request verifies a device of this account. Other users ask in a room.
                if client.user_id() != Some(&*ev.sender) {
                    // No user ID is logged. A support log shows the drop but not the sender.
                    tracing::debug!("dropped to-device verification request from another account");
                    return;
                }
                let flow_id = ev.content.transaction_id.to_string();
                forward(&client, &tx, ev.sender, flow_id, None).await;
            }
        },
    );
    client.add_event_handler(
        move |ev: OriginalSyncRoomMessageEvent, room: Room, client: Client| {
            let tx = tx.clone();
            async move {
                let MessageType::VerificationRequest(content) = &ev.content.msgtype else {
                    return;
                };
                if !addressed_to(&content.to, client.user_id()) {
                    return;
                }
                let name = room
                    .get_member_no_sync(&ev.sender)
                    .await
                    .ok()
                    .flatten()
                    // The name goes into a title and a notification, so strip direction marks
                    // and hidden characters.
                    .and_then(|member| super::names::shown_name(member.display_name()));
                forward(&client, &tx, ev.sender, ev.event_id.to_string(), name).await;
            }
        },
    );
    rx
}

async fn forward(
    client: &Client,
    tx: &UnboundedSender<IncomingVerification>,
    user_id: OwnedUserId,
    flow_id: String,
    name: Option<String>,
) {
    let Some(request) = client
        .encryption()
        .get_verification_request(&user_id, &flow_id)
        .await
    else {
        return;
    };
    let finished = request.is_done() || request.is_cancelled() || request.is_passive();
    if !worth_asking(request.we_started(), finished) {
        return;
    }
    let own = client.user_id() == Some(user_id.as_ref());
    let _ = tx.send(IncomingVerification {
        user_id,
        flow_id,
        own,
        name,
    });
}

pub(crate) async fn start_self_verification(
    client: Client,
) -> Result<(VerificationUpdateReceiver, VerificationControlSender), EncryptionError> {
    let user_id = client
        .user_id()
        .ok_or_else(|| EncryptionError::new("not logged in"))?;
    // Request it from the homeserver. The store can lack it right after sign-in.
    let identity = client
        .encryption()
        .request_user_identity(user_id)
        .await
        .map_err(EncryptionError::new)?
        .ok_or_else(|| EncryptionError::new("no cross-signing identity for this account"))?;
    let request = identity
        .request_verification()
        .await
        .map_err(EncryptionError::new)?;
    Ok(spawn_driver(request))
}

pub(crate) async fn start_device_verification(
    client: Client,
    device_id: String,
) -> Result<(VerificationUpdateReceiver, VerificationControlSender), EncryptionError> {
    let user_id = client
        .user_id()
        .ok_or_else(|| EncryptionError::new("not logged in"))?;
    let device = client
        .encryption()
        .get_device(user_id, device_id.as_str().into())
        .await
        .map_err(EncryptionError::new)?
        .ok_or_else(|| EncryptionError::new("this session has no encryption keys"))?;
    let request = device
        .request_verification()
        .await
        .map_err(EncryptionError::new)?;
    Ok(spawn_driver(request))
}

pub(crate) async fn start_user_verification(
    client: Client,
    user_id: OwnedUserId,
) -> Result<(VerificationUpdateReceiver, VerificationControlSender), EncryptionError> {
    // Fetch it from the homeserver. The store lacks users who share no encrypted room.
    let identity = client
        .encryption()
        .request_user_identity(&user_id)
        .await
        .map_err(EncryptionError::new)?
        .ok_or_else(|| EncryptionError::new("this user has no cross-signing identity"))?;
    let request = identity
        .request_verification()
        .await
        .map_err(EncryptionError::new)?;
    Ok(spawn_driver(request))
}

pub(crate) async fn accept_incoming(
    client: Client,
    user_id: OwnedUserId,
    flow_id: String,
) -> Result<(VerificationUpdateReceiver, VerificationControlSender), EncryptionError> {
    let request = client
        .encryption()
        .get_verification_request(&user_id, &flow_id)
        .await
        .ok_or_else(|| EncryptionError::new("the verification request has expired"))?;
    // A request that waited for a window can already be over, so its driver would hear no
    // further change.
    if request.is_done() || request.is_cancelled() {
        return Err(EncryptionError::new("the verification request has expired"));
    }
    Ok(spawn_driver(request))
}

fn spawn_driver(
    request: VerificationRequest,
) -> (VerificationUpdateReceiver, VerificationControlSender) {
    let (update_tx, update_rx) = mpsc::unbounded_channel();
    let (control_tx, control_rx) = mpsc::unbounded_channel();
    crate::support::runtime::spawn_detached(drive(request, update_tx, control_rx));
    (update_rx, control_tx)
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Go,
    Stop,
}

type States<T> = Option<Pin<Box<dyn Stream<Item = T> + Send>>>;

struct Flow {
    request: VerificationRequest,
    updates: UnboundedSender<VerificationUpdate>,
    sas: Option<SasVerification>,
    sas_changes: States<SasState>,
    qr: Option<QrVerification>,
    qr_changes: States<QrVerificationState>,
}

async fn drive(
    request: VerificationRequest,
    updates: UnboundedSender<VerificationUpdate>,
    mut control_rx: UnboundedReceiver<VerificationControl>,
) {
    let changes = request.changes();
    futures_util::pin_mut!(changes);
    let mut flow = Flow {
        request,
        updates,
        sas: None,
        sas_changes: None,
        qr: None,
        qr_changes: None,
    };
    // Our own request is `Created`. Any other first state goes through the same steps as a change;
    // a request that is already over ends here.
    let first = match flow.request.state() {
        VerificationRequestState::Created { .. } => {
            flow.send(VerificationUpdate::Asked);
            Next::Go
        }
        state => flow.on_request(state).await,
    };
    if first == Next::Stop {
        return;
    }
    loop {
        let next = tokio::select! {
            Some(state) = changes.next() => flow.on_request(state).await,
            state = next_of(&mut flow.sas_changes) => flow.on_sas(state),
            state = next_of(&mut flow.qr_changes) => flow.on_qr(state),
            control = control_rx.recv() => flow.on_control(control).await,
        };
        if next == Next::Stop {
            break;
        }
    }
}

impl Flow {
    fn send(&self, update: VerificationUpdate) {
        let _ = self.updates.send(update);
    }

    fn finish(&self) -> Next {
        self.send(VerificationUpdate::Done {
            own: self.request.is_self_verification(),
        });
        Next::Stop
    }

    fn cancelled(&self, reason: &str) -> Next {
        self.send(VerificationUpdate::Cancelled {
            reason: reason.to_owned(),
        });
        Next::Stop
    }

    async fn on_request(&mut self, state: VerificationRequestState) -> Next {
        match state {
            VerificationRequestState::Requested {
                other_device_data, ..
            } => self.send(VerificationUpdate::Requested {
                other_device: other_device_data.device_id().to_string(),
            }),
            VerificationRequestState::Ready { .. } => {
                self.send(VerificationUpdate::Ready);
                if self.sas.is_none() && self.qr.is_none() {
                    return self.try_qr_then_sas().await;
                }
            }
            // A flow holds one of each. The one held is the echo of our own step, and its own
            // changes already reach us.
            VerificationRequestState::Transitioned { verification } => match verification {
                Verification::SasV1(started) if self.sas.is_none() => self.adopt_sas(started),
                Verification::QrV1(qr) if self.qr.is_none() => self.adopt_qr(qr),
                _ => {}
            },
            VerificationRequestState::Done => return self.finish(),
            VerificationRequestState::Cancelled(info) => return self.cancelled(info.reason()),
            VerificationRequestState::Created { .. } => {}
        }
        Next::Go
    }

    async fn try_qr_then_sas(&mut self) -> Next {
        match self.request.generate_qr_code().await {
            Ok(Some(qr)) => {
                self.adopt_qr(qr);
                Next::Go
            }
            Ok(None) => self.start_sas().await,
            Err(error) => {
                tracing::debug!(%error, "no QR code for verification; comparing emoji");
                self.start_sas().await
            }
        }
    }

    async fn start_sas(&mut self) -> Next {
        match self.request.start_sas().await {
            Ok(Some(started)) => {
                self.adopt_sas(started);
                Next::Go
            }
            // The request ended during the call. Its own state change follows.
            Ok(None) if self.request.is_done() || self.request.is_cancelled() => Next::Go,
            // The other side offers no emoji. With no code either, nothing is left.
            Ok(None) if self.qr.is_some() => {
                self.send(VerificationUpdate::NoEmoji);
                Next::Go
            }
            Ok(None) => {
                crate::logging::warn_err(
                    "failed to cancel verification with no common method",
                    self.request.cancel().await,
                );
                self.send(VerificationUpdate::Cancelled {
                    reason: gettextrs::gettext(
                        "The other device can't compare emoji or scan a code from this device.",
                    ),
                });
                Next::Stop
            }
            Err(error) => {
                fail(&self.request, &self.updates, &error).await;
                Next::Stop
            }
        }
    }

    fn adopt_sas(&mut self, started: SasVerification) {
        send_sas(&self.updates, &started);
        self.sas_changes = Some(Box::pin(started.changes()));
        self.sas = Some(started);
    }

    fn adopt_qr(&mut self, qr: QrVerification) {
        if qr.has_been_scanned() {
            self.send(VerificationUpdate::QrScanned);
        } else {
            match qr.to_qr_code() {
                Ok(code) => {
                    let modules = code
                        .to_colors()
                        .into_iter()
                        .map(|color| color.select(true, false))
                        .collect();
                    self.send(VerificationUpdate::Qr {
                        width: code.width(),
                        modules,
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to encode verification QR code");
                }
            }
        }
        self.qr_changes = Some(Box::pin(qr.changes()));
        self.qr = Some(qr);
    }

    fn on_sas(&mut self, state: Option<SasState>) -> Next {
        match state {
            Some(SasState::KeysExchanged { .. }) => {
                if let Some(sas) = &self.sas {
                    send_sas(&self.updates, sas);
                }
            }
            Some(SasState::Done { .. }) => return self.finish(),
            Some(SasState::Cancelled(info)) => return self.cancelled(info.reason()),
            Some(_) => {}
            // The stream ended, so stop polling it and await the request instead.
            None => self.sas_changes = None,
        }
        Next::Go
    }

    fn on_qr(&mut self, state: Option<QrVerificationState>) -> Next {
        match state {
            Some(QrVerificationState::Scanned) => self.send(VerificationUpdate::QrScanned),
            Some(QrVerificationState::Done { .. }) => return self.finish(),
            Some(QrVerificationState::Cancelled(info)) => return self.cancelled(info.reason()),
            Some(_) => {}
            None => self.qr_changes = None,
        }
        Next::Go
    }

    async fn on_control(&mut self, control: Option<VerificationControl>) -> Next {
        if control == Some(VerificationControl::UseEmoji) {
            return if self.sas.is_none() {
                self.start_sas().await
            } else {
                Next::Go
            };
        }
        let qr = self.qr.as_ref().filter(|qr| qr.has_been_scanned());
        match answer(control, &self.request, self.sas.as_ref(), qr).await {
            Ok(true) => Next::Go,
            Ok(false) => Next::Stop,
            Err(error) => {
                fail(&self.request, &self.updates, &error).await;
                Next::Stop
            }
        }
    }
}

// `Ok(false)` ends the flow: the user canceled or the dialog went away. After a QR scan the
// answer applies to the code before the emoji, and the dialog then asks about the scan.
async fn answer(
    control: Option<VerificationControl>,
    request: &VerificationRequest,
    sas: Option<&SasVerification>,
    scanned: Option<&QrVerification>,
) -> Result<bool, matrix_sdk::Error> {
    match (control, scanned, sas) {
        (Some(VerificationControl::Accept), _, _) => request.accept().await.map(|()| true),
        (Some(VerificationControl::Confirm), Some(qr), _) => qr.confirm().await.map(|()| true),
        // The cancel comes back on the stream of the code, and ends the flow there.
        (Some(VerificationControl::Mismatch), Some(qr), _) => qr.cancel().await.map(|()| true),
        (Some(VerificationControl::Confirm), None, Some(sas)) => sas.confirm().await.map(|()| true),
        (Some(VerificationControl::Mismatch), None, Some(sas)) => {
            sas.mismatch().await.map(|()| true)
        }
        (
            Some(
                VerificationControl::Confirm
                | VerificationControl::Mismatch
                | VerificationControl::UseEmoji,
            ),
            _,
            _,
        ) => Ok(true),
        (Some(VerificationControl::Cancel) | None, _, _) => request.cancel().await.map(|()| false),
    }
}

// Cancels the flow for the other side too and reports the failure to the dialog.
async fn fail(
    request: &VerificationRequest,
    update_tx: &UnboundedSender<VerificationUpdate>,
    error: &matrix_sdk::Error,
) {
    tracing::warn!(%error, "verification step failed");
    crate::logging::warn_err(
        "failed to cancel failed verification",
        request.cancel().await,
    );
    let error = error.to_string();
    // The SDK keeps the type of this error private, so only its text tells it apart.
    let update = if error.contains("private cross-signing keys don't match") {
        VerificationUpdate::Cancelled {
            reason: gettextrs::gettext(
                "This device's keys don't match your account. Enter your recovery key, then verify again.",
            ),
        }
    } else {
        VerificationUpdate::Failed { error }
    };
    let _ = update_tx.send(update);
}

async fn next_of<T>(stream: &mut States<T>) -> Option<T> {
    match stream.as_mut() {
        Some(stream) => stream.next().await,
        None => std::future::pending().await,
    }
}

fn send_sas(update_tx: &UnboundedSender<VerificationUpdate>, sas: &SasVerification) {
    let emojis = if let Some(emojis) = sas.emoji() {
        emojis_to_pairs(&emojis)
    } else if let Some((a, b, c)) = sas.decimals() {
        vec![
            (a.to_string(), String::new()),
            (b.to_string(), String::new()),
            (c.to_string(), String::new()),
        ]
    } else {
        return;
    };
    let _ = update_tx.send(VerificationUpdate::Sas { emojis });
}

fn emojis_to_pairs(emojis: &[Emoji; 7]) -> Vec<(String, String)> {
    emojis
        .iter()
        .map(|emoji| (emoji.symbol.to_owned(), emoji.description.to_owned()))
        .collect()
}

#[cfg(test)]
mod qr_flow;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_asks_only_named_user() {
        use matrix_sdk::ruma::user_id;
        let me = user_id!("@me:example.org");
        assert!(addressed_to(user_id!("@me:example.org"), Some(me)));
        assert!(!addressed_to(user_id!("@someone:example.org"), Some(me)));
        assert!(!addressed_to(me, None), "no session");
    }

    #[test]
    fn emojis_to_pairs_maps_all_seven() {
        let emojis: [Emoji; 7] = std::array::from_fn(|i| Emoji {
            symbol: ["🐶", "🐱", "🦁", "🐎", "🦄", "🐷", "🐘"][i],
            description: "animal",
        });
        let pairs = emojis_to_pairs(&emojis);
        assert_eq!(pairs.len(), 7);
        assert_eq!(pairs[0], ("🐶".to_owned(), "animal".to_owned()));
        assert_eq!(pairs[6].0, "🐘");
    }

    // An in-room request stays in the history and a sync replays it, so echoes and ended
    // requests must not ask.
    #[test]
    fn only_open_incoming_request_asks() {
        assert!(worth_asking(false, false));
        assert!(!worth_asking(true, false));
        assert!(!worth_asking(false, true));
    }
}
