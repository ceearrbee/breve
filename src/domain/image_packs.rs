//! The `im.ponies` image-pack events (MSC2545). Other clients use them, and ruma models only the
//! stable form. `im.ponies` keeps usage per image, the stable event per pack, so [`images_of`]
//! copies the pack's usage to each image. Unmodeled fields stay in `rest`, so a write keeps them.

use std::collections::{BTreeMap, BTreeSet};

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::ruma::events::room::ImageInfo;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomId};
use serde::{Deserialize, Serialize};

/// What a pack or one of its images is for. Both events use the same two names.
pub(crate) use matrix_sdk::ruma::events::room::image_pack::PackUsage;

/// One image of an `im.ponies` pack. An image needs a URL, so it has no `Default`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct PackImage {
    pub url: OwnedMxcUri,
    /// Text for a client to show. The shortcode stands in if it's missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info: Option<ImageInfo>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub usage: BTreeSet<PackUsage>,
    /// All other fields in the event, kept so a write preserves them.
    #[serde(default, flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

impl PackImage {
    pub(crate) fn new(url: OwnedMxcUri) -> Self {
        Self {
            url,
            body: None,
            info: None,
            usage: BTreeSet::new(),
            rest: BTreeMap::new(),
        }
    }
}

/// ruma's stable room pack, renamed so it doesn't clash with the `RoomImagePackEventContent`
/// of `im.ponies.room_emotes`.
pub(crate) use matrix_sdk::ruma::events::room::image_pack::RoomImagePackEventContent as StableRoomPack;

/// The stable `m.image_pack.rooms` account data, holding the room packs a user turned on for
/// every room.
pub(crate) use matrix_sdk::ruma::events::image_pack::rooms::ImagePackRoomsEventContent;

/// Converts a stable pack to images, each with the pack's usage. An empty usage set stays
/// empty, and `stickers::serves` reads that as both usages.
pub(crate) fn images_of(pack: &StableRoomPack) -> BTreeMap<String, PackImage> {
    pack.images
        .iter()
        .map(|(shortcode, image)| {
            (
                shortcode.clone(),
                PackImage {
                    url: image.url.clone(),
                    body: image.body.clone(),
                    info: image.info.clone(),
                    usage: pack.pack.usage.clone(),
                    rest: BTreeMap::new(),
                },
            )
        })
        .collect()
}

/// The pack a user owns, in the `im.ponies.user_emotes` account data.
#[derive(Clone, Debug, Default, Deserialize, Serialize, EventContent)]
#[ruma_event(type = "im.ponies.user_emotes", kind = GlobalAccountData)]
pub(crate) struct AccountImagePackEventContent {
    /// Keyed by shortcode.
    #[serde(default)]
    pub images: BTreeMap<String, PackImage>,
    /// The description of the pack, and anything else it holds.
    #[serde(default, flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

/// One pack of a room, in the `im.ponies.room_emotes` state event keyed by its state key.
#[derive(Clone, Debug, Default, Deserialize, Serialize, EventContent)]
#[ruma_event(type = "im.ponies.room_emotes", kind = State, state_key_type = String)]
pub(crate) struct RoomImagePackEventContent {
    /// Keyed by shortcode.
    #[serde(default)]
    pub images: BTreeMap<String, PackImage>,
    /// The description of the pack, and anything else it holds.
    #[serde(default, flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

/// The name in the `pack` object of an `im.ponies` pack, read from the `rest` fields of a
/// pack type. `None` if there is no name or it's empty.
pub(crate) fn pack_name(rest: &BTreeMap<String, serde_json::Value>) -> Option<String> {
    rest.get("pack")?
        .get("display_name")?
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
}

/// The room packs a user turned on for every room, as `rooms[room ID][state key]` in
/// `im.ponies.emote_rooms`. The stable `m.image_pack.rooms` has the same shape, but other clients
/// read this one.
#[derive(Clone, Debug, Default, Deserialize, Serialize, EventContent)]
#[ruma_event(type = "im.ponies.emote_rooms", kind = GlobalAccountData)]
pub(crate) struct EmoteRoomsEventContent {
    /// State keys of each room's packs, each with an object a client can fill.
    #[serde(default)]
    pub rooms: BTreeMap<OwnedRoomId, BTreeMap<String, serde_json::Value>>,
    /// Everything else the event holds, kept so a write returns it.
    #[serde(default, flatten)]
    pub rest: BTreeMap<String, serde_json::Value>,
}

impl EmoteRoomsEventContent {
    /// Turns the pack with `state_key` in `room_id` on or off. An object that another client
    /// wrote for a pack that stays on is kept.
    pub(crate) fn set(&mut self, room_id: &OwnedRoomId, state_key: &str, on: bool) {
        if on {
            self.rooms
                .entry(room_id.clone())
                .or_default()
                .entry(state_key.to_owned())
                .or_insert_with(|| serde_json::json!({}));
            return;
        }
        if let Some(keys) = self.rooms.get_mut(room_id) {
            keys.remove(state_key);
            if keys.is_empty() {
                self.rooms.remove(room_id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::StaticEventContent;

    use super::*;

    #[test]
    fn event_types_match_other_clients() {
        assert_eq!(AccountImagePackEventContent::TYPE, "im.ponies.user_emotes");
        assert_eq!(RoomImagePackEventContent::TYPE, "im.ponies.room_emotes");
        assert_eq!(EmoteRoomsEventContent::TYPE, "im.ponies.emote_rooms");
    }

    #[test]
    fn pack_reads_its_name() {
        let named: RoomImagePackEventContent = serde_json::from_value(serde_json::json!({
            "images": {}, "pack": { "display_name": " Cats " }
        }))
        .expect("the pack reads");
        assert_eq!(pack_name(&named.rest).as_deref(), Some("Cats"));
        let blank: RoomImagePackEventContent = serde_json::from_value(serde_json::json!({
            "pack": { "display_name": "" }
        }))
        .expect("the pack reads");
        assert_eq!(pack_name(&blank.rest), None);
        assert_eq!(pack_name(&BTreeMap::new()), None);
    }

    // Turning a pack on adds an empty object. Turning it off removes it, and a room with no
    // packs left is removed too. What another client wrote stays.
    #[test]
    fn pack_toggles_per_room_key() {
        let mut rooms: EmoteRoomsEventContent = serde_json::from_value(serde_json::json!({
            "rooms": { "!a:example.org": { "": { "net.example": 1 } } },
            "net.example.other": true
        }))
        .expect("the event reads");
        let a = matrix_sdk::ruma::owned_room_id!("!a:example.org");
        let b = matrix_sdk::ruma::owned_room_id!("!b:example.org");
        rooms.set(&a, "", true);
        rooms.set(&b, "cats", true);
        let is_on = |rooms: &EmoteRoomsEventContent, id: &OwnedRoomId, key: &str| {
            rooms
                .rooms
                .get(id)
                .is_some_and(|keys| keys.contains_key(key))
        };
        assert!(is_on(&rooms, &a, "") && is_on(&rooms, &b, "cats"));
        let written = serde_json::to_value(&rooms).expect("the event writes");
        assert_eq!(written["rooms"]["!a:example.org"][""]["net.example"], 1);
        assert_eq!(
            written["rooms"]["!b:example.org"]["cats"],
            serde_json::json!({})
        );
        assert_eq!(written["net.example.other"], true);
        rooms.set(&b, "cats", false);
        assert!(!is_on(&rooms, &b, "cats"));
        assert!(!rooms.rooms.contains_key(&b));
        rooms.set(&b, "dogs", false);
        assert!(is_on(&rooms, &a, ""));
    }

    #[test]
    fn unmodeled_field_survives_rewrite() {
        let json = serde_json::json!({
            "images": {
                "party": {
                    "url": "mxc://example.org/abc",
                    "usage": ["sticker"],
                    "net.example.wobble": 7
                }
            },
            "pack": { "display_name": "Mine" }
        });
        let content: AccountImagePackEventContent =
            serde_json::from_value(json).expect("the pack reads");
        let image = content.images.get("party").expect("the image is there");
        assert!(image.usage.contains(&PackUsage::Sticker));

        let written = serde_json::to_value(&content).expect("the pack writes");
        assert_eq!(
            written["pack"]["display_name"], "Mine",
            "pack description kept"
        );
        assert_eq!(
            written["images"]["party"]["net.example.wobble"], 7,
            "other client's field kept"
        );
    }

    #[test]
    fn pack_usage_applies_to_images() {
        let json = serde_json::json!({
            "images": {
                "party": { "url": "mxc://example.org/abc", "body": "Party" },
                "plain": { "url": "mxc://example.org/def" }
            },
            "pack": { "display_name": "Theirs", "usage": ["sticker"] }
        });
        let pack: StableRoomPack = serde_json::from_value(json).expect("the pack reads");
        let images = images_of(&pack);
        assert_eq!(images.len(), 2);
        for (shortcode, image) in &images {
            assert!(
                image.usage.contains(&PackUsage::Sticker),
                "{shortcode} lacks pack usage"
            );
            assert!(!image.usage.contains(&PackUsage::Emoticon));
        }
        assert_eq!(images["party"].body.as_deref(), Some("Party"));
        assert!(images["plain"].body.is_none());
    }

    #[test]
    fn stable_pack_without_usage_none() {
        let json = serde_json::json!({
            "images": { "party": { "url": "mxc://example.org/abc" } }
        });
        let pack: StableRoomPack = serde_json::from_value(json).expect("the pack reads");
        assert!(images_of(&pack)["party"].usage.is_empty());
    }

    #[test]
    fn new_image_no_usage_body() {
        let image = PackImage::new(matrix_sdk::ruma::mxc_uri!("mxc://example.org/abc").to_owned());
        assert!(image.usage.is_empty());
        assert!(image.body.is_none());
        assert!(image.info.is_none());
    }
}
