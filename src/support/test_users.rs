//! Fixture users that matrix-sdk-test 0.19 exported and 0.20 dropped, with the same IDs.

use std::sync::LazyLock;

use matrix_sdk::ruma::{user_id, UserId};

pub(crate) static ALICE: LazyLock<&UserId> = LazyLock::new(|| user_id!("@alice:server.name"));
pub(crate) static BOB: LazyLock<&UserId> = LazyLock::new(|| user_id!("@bob:other.server"));
