//! Room image packs (MSC2545). The store holds the stable `m.room.image_pack`s from the room list.
//! `im.ponies.room_emotes` isn't in `required_state`, so reads come from the homeserver, cached.

use crate::support::generation::SharedGeneration;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use matrix_sdk::ruma::events::StaticEventContent;
use matrix_sdk::ruma::{OwnedRoomId, RoomId};
use matrix_sdk::Room;
use serde_json::value::RawValue;

use super::state_fetch::{fetch_key, Fetched};
use crate::domain::image_packs::{
    images_of, pack_name, PackImage, RoomImagePackEventContent, StableRoomPack,
};

pub(crate) type Images = BTreeMap<String, PackImage>;

#[derive(Clone, Debug, Default)]
pub(crate) struct Pack {
    pub name: Option<String>,
    pub images: Images,
}

#[derive(Clone, Debug)]
pub(crate) struct RoomPack {
    pub event_type: &'static str,
    pub state_key: String,
    pub pack: Pack,
}

impl RoomPack {
    pub(crate) fn is_ponies(&self) -> bool {
        self.event_type == RoomImagePackEventContent::TYPE
    }
}

type PackKey = (&'static str, String);

pub(crate) const PACK_TYPES: [&str; 2] = [RoomImagePackEventContent::TYPE, StableRoomPack::TYPE];

fn parse(event_type: &str, content: &str) -> Option<Pack> {
    if event_type == RoomImagePackEventContent::TYPE {
        serde_json::from_str::<RoomImagePackEventContent>(content)
            .ok()
            .map(|pack| ponies_pack(&pack))
    } else if event_type == StableRoomPack::TYPE {
        serde_json::from_str::<StableRoomPack>(content)
            .ok()
            .map(|pack| stable_pack_of(&pack))
    } else {
        None
    }
}

fn ponies_pack(pack: &RoomImagePackEventContent) -> Pack {
    Pack {
        name: pack_name(&pack.rest),
        images: pack.images.clone(),
    }
}

fn stable_pack_of(pack: &StableRoomPack) -> Pack {
    Pack {
        name: pack
            .pack
            .display_name
            .clone()
            .filter(|name| !name.trim().is_empty()),
        images: images_of(pack),
    }
}

async fn stored(room: &Room) -> Vec<(PackKey, Pack)> {
    let mut out = Vec::new();
    if let Ok(events) = room
        .get_state_events_static::<RoomImagePackEventContent>()
        .await
        .inspect_err(|error| tracing::debug!(%error, "failed to load room packs"))
    {
        for raw in events {
            if let Some(event) = raw
                .deserialize()
                .inspect_err(|error| tracing::debug!(%error, "room pack invalid"))
                .ok()
                .and_then(|state| state.as_sync().and_then(|sync| sync.as_original()).cloned())
            {
                out.push((
                    (RoomImagePackEventContent::TYPE, event.state_key),
                    ponies_pack(&event.content),
                ));
            }
        }
    }
    if let Ok(events) = room
        .get_state_events_static::<StableRoomPack>()
        .await
        .inspect_err(|error| tracing::debug!(%error, "failed to load stable room packs"))
    {
        for raw in events {
            if let Some(event) = raw
                .deserialize()
                .inspect_err(|error| tracing::debug!(%error, "room pack invalid"))
                .ok()
                .and_then(|state| state.as_sync().and_then(|sync| sync.as_original()).cloned())
            {
                out.push((
                    (StableRoomPack::TYPE, event.state_key.clone()),
                    stable_pack_of(&event.content),
                ));
            }
        }
    }
    out
}

// `stored` wins on a shared key. Sync wrote it after the read.
fn merge(stored: Vec<(PackKey, Pack)>, read: Vec<(PackKey, Pack)>) -> Vec<RoomPack> {
    let mut by_key: BTreeMap<PackKey, Pack> = read.into_iter().collect();
    by_key.extend(stored);
    by_key
        .into_iter()
        .map(|((event_type, state_key), pack)| RoomPack {
            event_type,
            state_key,
            pack,
        })
        .collect()
}

// Answers per pack key with the read time. `None` means no pack. Failed reads aren't stored.
type PackResponses = HashMap<(OwnedRoomId, &'static str, String), (Instant, Option<Pack>)>;

const RESPONSE_TTL: Duration = Duration::from_mins(10);

fn fresh(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) < RESPONSE_TTL
}

// Bumped by `forget`, so a read that started before a bump isn't memoized.
static FORGOTTEN: SharedGeneration = SharedGeneration::new();

fn response_still_fresh(started: u64) -> bool {
    FORGOTTEN.is_current(started)
}

// Memoizes answers so opening a room asks once per run.
static PACK_RESPONSES: Mutex<Option<PackResponses>> = Mutex::new(None);

const RESPONSE_LIMIT: usize = 4096;

// `None` for no pack and for a failed read.
async fn read_key<C>(room: &Room, key: &str, to_pack: fn(&C) -> Pack) -> Option<Pack>
where
    C: StaticEventContent + serde::de::DeserializeOwned,
{
    let memo_key = (room.room_id().to_owned(), C::TYPE, key.to_owned());
    let remembered = crate::support::locks::lock(&PACK_RESPONSES)
        .as_ref()
        .and_then(|memo| {
            let (at, answer) = memo.get(&memo_key)?;
            fresh(*at, Instant::now()).then(|| answer.clone())
        });
    if let Some(answer) = remembered {
        return answer;
    }
    let started = FORGOTTEN.current();
    let answer = match fetch_key::<C>(room, key).await {
        Fetched::Present(content) => Some(to_pack(&content)),
        Fetched::Absent => None,
        Fetched::Unknown => return None,
    };
    // A `forget` ran during the read. This answer may predate the change.
    if !response_still_fresh(started) {
        return answer;
    }
    {
        let mut memo = crate::support::locks::lock(&PACK_RESPONSES);
        let memo = memo.get_or_insert_with(HashMap::new);
        if memo.len() >= RESPONSE_LIMIT {
            memo.clear();
        }
        memo.insert(memo_key, (Instant::now(), answer.clone()));
    }
    answer
}

/// Called after our own import, while other changes show after the next start.
pub(crate) fn forget(room_id: &RoomId) {
    FORGOTTEN.bump();
    if let Some(memo) = crate::support::locks::lock(&PACK_RESPONSES).as_mut() {
        memo.retain(|(room, _, _), _| room != room_id);
    }
}

/// Called at session end so the next account doesn't read this one's packs.
pub(crate) fn forget_all() {
    FORGOTTEN.bump();
    crate::support::locks::lock(&PACK_RESPONSES).take();
}

/// Packs in the store plus the `im.ponies.room_emotes` pack under the empty key, read from the
/// homeserver. A ponies pack under another key that never changed during a sync is in neither, and
/// [`all_room_packs`] reads those.
pub(crate) async fn room_packs(room: &Room) -> Vec<RoomPack> {
    let mut read = Vec::new();
    if let Some(pack) = read_key(room, "", ponies_pack).await {
        read.push(((RoomImagePackEventContent::TYPE, String::new()), pack));
    }
    merge(stored(room).await, read)
}

/// Reads from the store, and a ponies pack falls back to the homeserver.
pub(crate) async fn pack_at(room: &Room, event_type: &str, key: &str) -> Option<Pack> {
    let from_store = stored(room)
        .await
        .into_iter()
        .find(|((kind, state_key), _)| *kind == event_type && state_key == key);
    match from_store {
        Some((_, pack)) => Some(pack),
        None if event_type == RoomImagePackEventContent::TYPE => {
            read_key(room, key, ponies_pack).await
        }
        None => None,
    }
}

/// Fetches the room's whole state from the homeserver, which is large in a big room, so only a
/// user-requested import calls it.
pub(crate) async fn all_room_packs(room: &Room) -> Result<Vec<RoomPack>, String> {
    let events = super::state_fetch::room_state_of(room, &PACK_TYPES)
        .await
        .map_err(|error| crate::support::net::describe_http(&error))?;
    let read = events
        .iter()
        .filter_map(|raw| {
            let event_type = raw.get_field::<String>("type").ok().flatten()?;
            let event_type = PACK_TYPES.into_iter().find(|kind| *kind == event_type)?;
            let state_key = raw.get_field::<String>("state_key").ok().flatten()?;
            let content = raw.get_field::<Box<RawValue>>("content").ok().flatten()?;
            let pack = parse(event_type, content.get())?;
            Some(((event_type, state_key), pack))
        })
        .collect();
    Ok(merge(stored(room).await, read))
}

#[cfg(test)]
mod tests {
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::async_test;
    use serde_json::json;
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    use super::{
        all_room_packs, forget, fresh, merge, room_packs, Images, Pack, PackImage, RoomPack,
        RESPONSE_TTL,
    };

    #[test]
    fn answer_holds_for_its_time() {
        let at = std::time::Instant::now();
        assert!(fresh(at, at));
        assert!(fresh(at, at + RESPONSE_TTL / 2));
        assert!(!fresh(at, at + RESPONSE_TTL));
    }

    fn images(codes: &[&str]) -> Pack {
        let images: Images = codes
            .iter()
            .map(|code| {
                let url = format!("mxc://localhost/{code}");
                ((*code).to_owned(), PackImage::new(url.as_str().into()))
            })
            .collect();
        Pack { name: None, images }
    }

    fn codes(packs: &[RoomPack]) -> Vec<Vec<String>> {
        packs
            .iter()
            .map(|pack| pack.pack.images.keys().cloned().collect())
            .collect()
    }

    #[test]
    fn store_wins_on_one_key() {
        let key = ("im.ponies.room_emotes", String::new());
        let merged = merge(
            vec![(key.clone(), images(&["new"]))],
            vec![(key, images(&["old"]))],
        );
        assert_eq!(codes(&merged), [["new"]]);
    }

    #[test]
    fn packs_under_other_keys_stay() {
        let merged = merge(
            vec![(("m.room.image_pack", "cats".to_owned()), images(&["cat"]))],
            vec![(("im.ponies.room_emotes", String::new()), images(&["dog"]))],
        );
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn empty_inputs_yield_no_pack() {
        assert!(merge(Vec::new(), Vec::new()).is_empty());
    }

    async fn state_answers(server: &MatrixMockServer, kind: &str, answer: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path_regex(format!(
                r"/state/{}/?$",
                kind.replace('.', r"\.")
            )))
            .respond_with(answer)
            .mount(server.server())
            .await;
    }

    fn not_found() -> ResponseTemplate {
        ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "Event not found"
        }))
    }

    // Sliding sync doesn't request ponies packs. The empty-key pack comes from the homeserver.
    #[async_test]
    async fn test_homeserver_pack_read_on_open() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::room_id!("!packs:localhost");
        let room = server.sync_joined_room(&client, room_id).await;
        forget(room_id);
        state_answers(
            &server,
            "im.ponies.room_emotes",
            ResponseTemplate::new(200).set_body_json(json!({
                "images": { "wave": { "url": "mxc://localhost/wave" } }
            })),
        )
        .await;
        state_answers(&server, "m.room.image_pack", not_found()).await;

        let packs = room_packs(&room).await;
        assert_eq!(codes(&packs), [["wave"]]);
        assert!(packs[0].is_ponies() && packs[0].state_key.is_empty());
    }

    #[async_test]
    async fn test_failed_read_is_not_held() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::room_id!("!fails:localhost");
        let room = server.sync_joined_room(&client, room_id).await;
        forget(room_id);
        Mock::given(method("GET"))
            .and(path_regex(r"/state/"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({
                "errcode": "M_FORBIDDEN",
                "error": "You are not in the room"
            })))
            .expect(2)
            .mount(server.server())
            .await;

        assert!(room_packs(&room).await.is_empty());
        assert!(room_packs(&room).await.is_empty());
        server.server().verify().await;
    }

    #[async_test]
    async fn test_import_reads_every_pack() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::room_id!("!import:localhost");
        let room = server.sync_joined_room(&client, room_id).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/[^/]+/state/?$"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {
                    "type": "im.ponies.room_emotes", "state_key": "",
                    "sender": "@alice:localhost", "event_id": "$1", "origin_server_ts": 1,
                    "content": { "images": { "wave": { "url": "mxc://localhost/wave" } } }
                },
                {
                    "type": "m.room.image_pack", "state_key": "cats",
                    "sender": "@alice:localhost", "event_id": "$2", "origin_server_ts": 1,
                    "content": {
                        "images": { "cat": { "url": "mxc://localhost/cat" } },
                        "pack": { "display_name": "Cats" }
                    }
                },
                {
                    "type": "m.room.member", "state_key": "@alice:localhost",
                    "sender": "@alice:localhost", "event_id": "$3", "origin_server_ts": 1,
                    "content": { "membership": "join" }
                }
            ])))
            .mount(server.server())
            .await;

        let packs = all_room_packs(&room).await.expect("the state is read");
        let mut found: Vec<String> = codes(&packs).into_iter().flatten().collect();
        found.sort();
        assert_eq!(found, ["cat", "wave"]);
        let cats = packs
            .iter()
            .find(|pack| pack.state_key == "cats")
            .expect("the pack under its key");
        assert_eq!(cats.pack.name.as_deref(), Some("Cats"));
        assert!(!cats.is_ponies());
    }

    #[async_test]
    async fn test_unreadable_state_fails_import() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(
            &server,
            matrix_sdk::ruma::room_id!("!nostate:localhost"),
        )
        .await;
        Mock::given(method("GET"))
            .and(path_regex(r"/rooms/[^/]+/state/?$"))
            .respond_with(ResponseTemplate::new(500))
            .mount(server.server())
            .await;

        assert!(all_room_packs(&room).await.is_err());
    }

    #[test]
    fn read_before_forget_not_kept() {
        let started = super::FORGOTTEN.current();
        assert!(super::response_still_fresh(started));
        super::forget(matrix_sdk::ruma::room_id!("!r:example.org"));
        assert!(!super::response_still_fresh(started));
    }

    // The room list syncs every `m.room.image_pack`. Opening a room requests none.
    #[async_test]
    async fn test_stable_pack_is_not_requested() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::room_id!("!stable:localhost");
        let room = server.sync_joined_room(&client, room_id).await;
        forget(room_id);
        state_answers(&server, "im.ponies.room_emotes", not_found()).await;
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.room\.image_pack/?$"))
            .respond_with(not_found())
            .expect(0)
            .mount(server.server())
            .await;

        assert!(room_packs(&room).await.is_empty());
        assert!(super::pack_at(&room, "m.room.image_pack", "cats")
            .await
            .is_none());
        server.server().verify().await;
    }

    #[async_test]
    async fn test_synced_stable_pack_from_store() {
        use matrix_sdk::ruma::events::AnySyncStateEvent;
        use matrix_sdk::ruma::serde::Raw;
        use matrix_sdk_test::JoinedRoomBuilder;

        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let room_id = matrix_sdk::ruma::room_id!("!synced:localhost");
        let event = json!({
            "type": "m.room.image_pack", "state_key": "cats",
            "sender": "@bob:localhost", "event_id": "$pack", "origin_server_ts": 1,
            "content": { "images": { "cat": { "url": "mxc://localhost/cat" } } },
        });
        let raw = Raw::<AnySyncStateEvent>::from_json_string(event.to_string()).expect("raw");
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id).add_state_event(raw),
            )
            .await;
        forget(room_id);
        state_answers(&server, "im.ponies.room_emotes", not_found()).await;

        let packs = room_packs(&room).await;
        assert_eq!(codes(&packs), [["cat"]]);
        assert!(!packs[0].is_ponies() && packs[0].state_key == "cats");
        let pack = super::pack_at(&room, "m.room.image_pack", "cats").await;
        assert!(pack.is_some_and(|pack| pack.images.contains_key("cat")));
    }
}
