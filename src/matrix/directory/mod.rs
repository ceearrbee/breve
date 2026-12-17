//! Public room directory search and joining by ID or alias. It is GTK-free, and only owned value
//! types cross the boundary.

mod join;
mod networks;
mod search;

pub(crate) use crate::domain::directory::{Kind, PublicRoom};
pub(crate) use join::{join, join_failure_message, knock, via_for, JoinFailure};
pub(crate) use networks::{networks, Network};
pub(crate) use search::search;

use matrix_sdk::ruma::OwnedServerName;

#[derive(Debug, thiserror::Error)]
pub(crate) enum DirectoryError {
    // A join URL names the alias. The text goes through `describe`.
    #[error("room directory request failed: {}", crate::support::net::describe_http(.0))]
    Http(#[from] matrix_sdk::HttpError),
    #[error("failed to join room: {}", crate::support::net::describe_sdk(.0))]
    Join(#[from] matrix_sdk::Error),
}

from_panicked!(DirectoryError, |panicked| Self::Join(panicked.into()));

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Query {
    /// Empty browses every public room.
    pub term: String,
    /// The `room_types` filter (MSC3827).
    pub kind: Kind,
    pub since: Option<String>,
    /// `None` is the user's homeserver directory.
    pub server: Option<OwnedServerName>,
    /// A bridged network on the user's homeserver, by its `instance_id`. `None` is Matrix.
    pub network: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PublicRoomsPage {
    pub rooms: Vec<PublicRoom>,
    /// Pass back as `since` for the next page; `None` means no more.
    pub next_batch: Option<String>,
    /// Approximate room count, where the homeserver says.
    pub total_estimate: Option<u64>,
}
