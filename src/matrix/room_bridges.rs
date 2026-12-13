//! Reads the bridges (MSC2346) of a joined room for Room Settings, from store state first and
//! else from the history search that Join a Room uses.

use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::Room;

/// With `ask_homeserver` off (`directory-find-bridges`) only the store is read.
pub(crate) async fn room_bridges(room: &Room, ask_homeserver: bool) -> Vec<String> {
    let stored = stored(room).await;
    if !stored.is_empty() || !ask_homeserver {
        return stored;
    }
    match super::room_preview::bridges(&room.client(), room.room_id().to_owned()).await {
        super::room_preview::Preview::Read(found) => found,
        _ => Vec::new(),
    }
}

async fn stored(room: &Room) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for kind in ["m.bridge", "uk.half-shot.bridge"] {
        let Ok(events) = room.get_state_events(StateEventType::from(kind)).await else {
            continue;
        };
        for event in events {
            let json = match &event {
                RawAnySyncOrStrippedState::Sync(raw) => raw.json().get(),
                RawAnySyncOrStrippedState::Stripped(raw) => raw.json().get(),
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
                continue;
            };
            if let Some(name) = super::room_preview::bridge_name(&value) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

pub(crate) fn bridges_line(names: &[String]) -> String {
    names.join(", ")
}

#[cfg(test)]
mod tests {
    #[test]
    fn line_names_each_network() {
        let names = ["Telegram".to_owned(), "IRC".to_owned()];
        assert_eq!(super::bridges_line(&names), "Telegram, IRC");
        assert_eq!(super::bridges_line(&[]), "");
    }
}
