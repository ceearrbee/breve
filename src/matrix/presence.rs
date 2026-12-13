//! Classic Matrix presence. The `m.status` line lives in [`crate::matrix::extended_profile`].
//! [`publish`] runs at session start so the first sync carries `set_presence`.

use matrix_sdk::ruma::presence::PresenceState;
use matrix_sdk::Client;

fn state_for(choice: &str) -> PresenceState {
    match choice {
        "away" => PresenceState::Unavailable,
        crate::settings::HIDDEN_PRESENCE => PresenceState::Offline,
        _ => PresenceState::Online,
    }
}

pub(crate) async fn publish(client: &Client, choice: &str) {
    if let Err(error) = client.set_presence(state_for(choice), None, false).await {
        tracing::warn!(%error, "failed to set published presence");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_choice_publishes_its_state() {
        assert_eq!(state_for("online"), PresenceState::Online);
        assert_eq!(state_for("away"), PresenceState::Unavailable);
        assert_eq!(
            state_for(crate::settings::HIDDEN_PRESENCE),
            PresenceState::Offline
        );
    }

    // Busy is `m.status`, and Invisible is not `Offline`.
    #[test]
    fn pill_offers_two_presence_states() {
        assert_eq!(state_for("online"), PresenceState::Online);
        assert_eq!(state_for("away"), PresenceState::Unavailable);
    }

    #[test]
    fn unknown_choice_publishes_sdk_default() {
        for stored in ["busy", "", "anything"] {
            assert_eq!(state_for(stored), PresenceState::Online, "{stored}");
        }
    }
}
