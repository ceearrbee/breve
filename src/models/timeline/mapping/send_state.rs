//! The send state of a local echo: its status, its failure and what the row shows for it.

use super::super::*;

/// Delivery state of a local echo. A remote event and a `Sent` echo are both [`SendStatus::None`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, glib::Enum)]
#[enum_type(name = "BreveSendStatus")]
pub enum SendStatus {
    /// Remote event, or a local echo that the homeserver accepted.
    #[default]
    None,
    Sending,
    /// A recoverable failure. The room's send queue stops, and a retry restarts it.
    FailedRecoverable,
    /// An unrecoverable failure: the request is parked, and the only option is to discard it.
    FailedPermanent,
}

pub(crate) fn classify_send_state(state: Option<&EventSendState>) -> SendStatus {
    match state {
        None | Some(EventSendState::Sent { .. }) => SendStatus::None,
        Some(EventSendState::NotSentYet { .. }) => SendStatus::Sending,
        Some(EventSendState::SendingFailed { is_recoverable, .. }) => {
            if *is_recoverable {
                SendStatus::FailedRecoverable
            } else {
                SendStatus::FailedPermanent
            }
        }
    }
}

/// Result of our edit or redaction, which the SDK tracks as
/// `edit_send_state` and `redaction_send_state`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, glib::Enum)]
#[enum_type(name = "BreveAuxSend")]
pub enum AuxSend {
    #[default]
    None,
    EditFailed,
    RedactionFailed,
}

/// Only a failure counts, and a failed redaction takes priority over a failed edit.
pub(crate) fn classify_aux_send(
    edit: Option<&EventSendState>,
    redaction: Option<&EventSendState>,
) -> AuxSend {
    let failed = |state: Option<&EventSendState>| {
        matches!(state, Some(EventSendState::SendingFailed { .. }))
    };
    if failed(redaction) {
        AuxSend::RedactionFailed
    } else if failed(edit) {
        AuxSend::EditFailed
    } else {
        AuxSend::None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, glib::Enum)]
#[enum_type(name = "BreveSendFailure")]
pub enum SendFailure {
    /// No failure, or one with no reason to show.
    #[default]
    None,
    Offline,
    /// A user in the room has a device or identity that isn't verified.
    Unverified,
    /// The attachment can't be read or has no known type.
    File,
    TooLarge,
    Refused,
    /// The homeserver didn't accept it right now (a 429 or 5xx). A retry can work.
    Busy,
    /// The homeserver rejected the access token. The SDK sends it once the session works.
    SignedOut,
}

pub(crate) fn classify_send_failure(state: Option<&EventSendState>) -> SendFailure {
    use matrix_sdk::QueueWedgeError as Wedge;
    let Some(EventSendState::SendingFailed {
        error,
        is_recoverable,
    }) = state
    else {
        return SendFailure::None;
    };
    let other = if *is_recoverable {
        SendFailure::Offline
    } else {
        SendFailure::Refused
    };
    match &**error {
        matrix_sdk::Error::SendQueueWedgeError(wedge) => match &**wedge {
            Wedge::InsecureDevices { .. }
            | Wedge::IdentityViolations { .. }
            | Wedge::CrossVerificationRequired => SendFailure::Unverified,
            Wedge::MissingMediaContent | Wedge::InvalidMimeType { .. } => SendFailure::File,
            Wedge::GenericApiError { .. } => other,
            Wedge::ExpiredAccessToken => SendFailure::SignedOut,
        },
        matrix_sdk::Error::Http(http) => match http.client_api_error_kind() {
            Some(matrix_sdk::ruma::api::error::ErrorKind::TooLarge) => SendFailure::TooLarge,
            Some(_) if *is_recoverable => SendFailure::Busy,
            Some(_) => SendFailure::Refused,
            None => SendFailure::Offline,
        },
        _ => other,
    }
}

pub(crate) fn send_failure_line(
    affordance: &SendAffordance,
    failure: SendFailure,
) -> Option<String> {
    if !affordance.show_error() {
        return None;
    }
    let reason = match failure {
        SendFailure::Offline => gettextrs::gettext("Not sent. Make sure you're online."),
        SendFailure::Unverified => gettextrs::gettext(
            "Not sent. Someone in this room has a device or identity that isn't verified.",
        ),
        SendFailure::File => gettextrs::gettext("Not sent. Couldn't read this file."),
        SendFailure::TooLarge => {
            gettextrs::gettext("Not sent. The file is too large for your homeserver.")
        }
        SendFailure::Refused => gettextrs::gettext("Not sent. The homeserver refused it."),
        SendFailure::Busy => gettextrs::gettext("Not sent. The homeserver is busy. Try again."),
        SendFailure::SignedOut => {
            gettextrs::gettext("Not sent yet. Will send once you sign in again.")
        }
        SendFailure::None => affordance.tooltip.clone(),
    };
    Some(reason)
}

/// The send indicator of a row: nothing, or an error button with Discard and, if recoverable,
/// Retry. A normal send shows nothing.
/// An indicator would change the row height and make the timeline jump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SendIndicator {
    Hidden,
    Error { can_retry: bool, can_discard: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SendAffordance {
    pub indicator: SendIndicator,
    pub tooltip: String,
}

impl SendAffordance {
    pub(crate) fn show_error(&self) -> bool {
        matches!(self.indicator, SendIndicator::Error { .. })
    }

    pub(crate) fn show_retry(&self) -> bool {
        matches!(
            self.indicator,
            SendIndicator::Error {
                can_retry: true,
                ..
            }
        )
    }

    pub(crate) fn show_discard(&self) -> bool {
        matches!(
            self.indicator,
            SendIndicator::Error {
                can_discard: true,
                ..
            }
        )
    }
}

/// How long in ms one of our sends can be in flight before the row offers to discard it.
/// A failed dependent request in the send queue can leave the echo in flight forever:
/// `matrix-sdk-sqlite` writes a media rename as a bare `UPDATE` that can collide.
pub(crate) const STALL_AFTER_MS: u64 = 30_000;

/// A stall persists only while the send stays in flight, and a retry sends nothing it waits on.
pub(crate) fn stall_persists(was: SendStatus, now: SendStatus) -> bool {
    was == SendStatus::Sending && now == SendStatus::Sending
}

pub(crate) fn send_has_stalled(status: SendStatus, in_flight_ms: u64) -> bool {
    status == SendStatus::Sending && in_flight_ms >= STALL_AFTER_MS
}

pub(crate) fn send_status_affordance(
    status: SendStatus,
    stalled: bool,
    aux: AuxSend,
) -> SendAffordance {
    // `None` and a recent `Sending` show nothing. A stalled send can't be told from
    // a failed one, so it gets the same Discard option.
    if stalled && status == SendStatus::Sending {
        return SendAffordance {
            indicator: SendIndicator::Error {
                can_retry: true,
                can_discard: true,
            },
            tooltip: gettextrs::gettext("Not sent yet. Retry or discard"),
        };
    }
    let (indicator, tooltip) = match status {
        SendStatus::FailedRecoverable => (
            SendIndicator::Error {
                can_retry: true,
                can_discard: true,
            },
            gettextrs::gettext("Not sent. Retry or discard"),
        ),
        SendStatus::FailedPermanent => (
            SendIndicator::Error {
                can_retry: false,
                can_discard: true,
            },
            gettextrs::gettext("Not sent. Discard message"),
        ),
        // The message is sent. A failed edit or redaction blocks the room's queue until it is
        // retried or discarded.
        SendStatus::None | SendStatus::Sending => match aux {
            AuxSend::None => (SendIndicator::Hidden, String::new()),
            AuxSend::EditFailed => (
                SendIndicator::Error {
                    can_retry: true,
                    can_discard: true,
                },
                gettextrs::gettext("Edit wasn't sent. Retry or discard"),
            ),
            AuxSend::RedactionFailed => (
                SendIndicator::Error {
                    can_retry: true,
                    can_discard: true,
                },
                gettextrs::gettext("Deletion wasn't sent. Retry or discard"),
            ),
        },
    };
    SendAffordance { indicator, tooltip }
}
