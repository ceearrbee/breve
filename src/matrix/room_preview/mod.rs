//! State and recent messages of an unjoined room, read only where the homeserver holds a copy.
//! Federation has no peeking (MSC2444). No `Room` exists, so the SDK store gets nothing.

mod bridges;
mod history;
mod state;

pub(crate) use bridges::bridges;
pub(crate) use history::bridge_name;
pub(crate) use history::{recent_messages, Peek};
pub(crate) use state::{room_state, PreviewState};

use matrix_sdk::ruma::api::error::ErrorKind;

const RETRY_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Preview<T> {
    Read(T),
    NoCopy,
    NotReadable,
    /// Any other failure, after which the next selection asks again.
    Unavailable,
}

impl<T> Preview<T> {
    /// Where the directory marks the room readable, a refusal means this homeserver has no copy.
    pub(crate) fn for_readable(self, world_readable: bool) -> Self {
        match self {
            Self::NotReadable if world_readable => Self::NoCopy,
            other => other,
        }
    }

    #[cfg(test)]
    pub(crate) fn read(self) -> Option<T> {
        match self {
            Self::Read(value) => Some(value),
            _ => None,
        }
    }
}

fn failure<T>(error: &matrix_sdk::HttpError) -> Preview<T> {
    match error.client_api_error_kind() {
        Some(ErrorKind::Forbidden) => Preview::NotReadable,
        Some(ErrorKind::NotFound) => Preview::NoCopy,
        _ => Preview::Unavailable,
    }
}

async fn with_one_retry<T, F, Fut>(request: F) -> Result<T, matrix_sdk::HttpError>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<T, matrix_sdk::HttpError>>,
{
    match request().await {
        Err(error)
            if matches!(
                error.client_api_error_kind(),
                Some(ErrorKind::LimitExceeded(_))
            ) =>
        {
            tokio::time::sleep(RETRY_WAIT).await;
            request().await
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::Preview;

    #[test]
    fn readable_room_refusal_no_copy() {
        assert_eq!(
            Preview::<()>::NotReadable.for_readable(true),
            Preview::NoCopy
        );
        assert_eq!(
            Preview::<()>::NotReadable.for_readable(false),
            Preview::NotReadable
        );
        assert_eq!(Preview::Read(1).for_readable(true), Preview::Read(1));
        assert_eq!(
            Preview::<()>::Unavailable.for_readable(true),
            Preview::Unavailable
        );
        assert_eq!(Preview::Read(3).read(), Some(3));
        assert_eq!(Preview::<u8>::NoCopy.read(), None);
    }
}
