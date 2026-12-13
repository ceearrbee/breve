//! Stickers and emoticons from MSC2545 image packs, personal, per room or enabled everywhere. It
//! reads `im.ponies.*` and stable Matrix 1.19 events, and writes `im.ponies`, which others read.

mod pending;
mod personal;
mod room;

use crate::support::generation::SharedGeneration;
use std::collections::BTreeMap;

pub(crate) use pending::clear as clear_pending_removals;
pub(crate) use personal::{
    add_personal_sticker, edit_personal, export_zip, fetch_personal_pack, import_pack, import_zip,
    remove_personal_sticker, Imported,
};
pub(crate) use room::{add_room_sticker, remove_room_sticker, set_pack_everywhere};

use crate::domain::image_packs::{pack_name, AccountImagePackEventContent, PackImage, PackUsage};
use matrix_sdk::ruma::events::room::{ImageInfo, MediaSource};
use matrix_sdk::ruma::{OwnedMxcUri, OwnedRoomId, UInt};
use matrix_sdk::{Client, Room};

#[derive(Clone)]
pub(crate) struct Sticker {
    pub body: String,
    pub url: OwnedMxcUri,
    pub info: ImageInfo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PackSource {
    Personal,
    /// Pack of the open room under `state_key`. `editable` is an `im.ponies` pack the user can
    /// write; `everywhere` is a pack the user turned on in every room.
    Room {
        state_key: String,
        editable: bool,
        everywhere: bool,
    },
    Elsewhere {
        room_id: OwnedRoomId,
        state_key: String,
    },
}

#[derive(Clone)]
pub(crate) struct StickerPack {
    pub name: Option<String>,
    pub source: PackSource,
    pub stickers: Vec<Sticker>,
    /// True for an `im.ponies` pack or the personal pack, and false for a stable
    /// `m.room.image_pack`.
    pub ponies: bool,
}

struct VisiblePack {
    name: Option<String>,
    source: PackSource,
    images: BTreeMap<String, PackImage>,
    // A pack Breve writes (personal or `im.ponies`), so only removals from it wait for the store.
    ponies: bool,
}

async fn personal_pack(client: &Client) -> Option<VisiblePack> {
    let raw = client
        .account()
        .account_data::<AccountImagePackEventContent>()
        .await
        .inspect_err(|error| tracing::warn!(%error, "failed to load personal sticker pack"))
        .ok()??;
    let content = raw
        .deserialize()
        .inspect_err(|error| tracing::warn!(%error, "personal sticker pack invalid"))
        .ok()?;
    Some(VisiblePack {
        ponies: true,
        name: pack_name(&content.rest),
        source: PackSource::Personal,
        images: content.images,
    })
}

async fn visible_packs(client: &Client, room: &Room) -> Vec<VisiblePack> {
    let mut out = Vec::new();
    out.push(personal_pack(client).await.unwrap_or(VisiblePack {
        ponies: true,
        name: None,
        source: PackSource::Personal,
        images: BTreeMap::new(),
    }));
    let editable = crate::matrix::can_edit_room_pack(room).await;
    let everywhere = crate::matrix::packs_on_everywhere(client).await;
    let here = room.room_id();
    let is_on = |key: &str| {
        everywhere
            .iter()
            .any(|(room_id, state_key)| room_id == here && state_key == key)
    };
    let room_packs = crate::matrix::room_image_packs(room).await;
    // A user who can write a room's pack but has none gets an empty one for the first sticker.
    let needs_empty = editable && !room_packs.iter().any(crate::matrix::RoomPack::is_ponies);
    for pack in room_packs {
        let ponies = pack.is_ponies();
        out.push(VisiblePack {
            ponies,
            source: PackSource::Room {
                editable: editable && ponies,
                everywhere: is_on(&pack.state_key),
                state_key: pack.state_key,
            },
            name: pack.pack.name,
            images: pack.pack.images,
        });
    }
    if needs_empty {
        out.push(VisiblePack {
            ponies: true,
            name: None,
            source: PackSource::Room {
                state_key: String::new(),
                editable: true,
                everywhere: is_on(""),
            },
            images: BTreeMap::new(),
        });
    }
    out.extend(packs_from_elsewhere(client, here, &everywhere).await);
    pending::apply(&mut out, &here.to_owned());
    out
}

// Packs of the other rooms in `everywhere`. Skips `here`, which the room packs already include,
// and rooms the user isn't in.
async fn packs_from_elsewhere(
    client: &Client,
    here: &matrix_sdk::ruma::RoomId,
    everywhere: &[(OwnedRoomId, String)],
) -> Vec<VisiblePack> {
    let mut out = Vec::new();
    for (room_id, state_key) in everywhere {
        if room_id == here {
            continue;
        }
        let Some(room) = client.get_room(room_id) else {
            continue;
        };
        for event_type in crate::matrix::ROOM_PACK_TYPES {
            if let Some(pack) = crate::matrix::room_pack_at(&room, event_type, state_key).await {
                out.push(VisiblePack {
                    ponies: event_type == crate::matrix::ROOM_PACK_TYPES[0],
                    name: pack.name.or_else(|| room.name()),
                    source: PackSource::Elsewhere {
                        room_id: room_id.clone(),
                        state_key: state_key.clone(),
                    },
                    images: pack.images,
                });
            }
        }
    }
    out
}

// Up to [`STICKER_LIMIT`] stickers in all. An empty pack is dropped, except the personal pack
// and a room pack the user can write, which keep their Add button.
fn sticker_packs(visible: Vec<VisiblePack>) -> Vec<StickerPack> {
    let mut out = Vec::new();
    let mut total = 0usize;
    for pack in visible {
        let mut stickers = Vec::new();
        collect(&pack.images, STICKER_LIMIT - total, &mut stickers);
        total += stickers.len();
        let keeps_empty = matches!(
            pack.source,
            PackSource::Personal | PackSource::Room { editable: true, .. }
        );
        if stickers.is_empty() && !keeps_empty {
            continue;
        }
        out.push(StickerPack {
            name: pack.name,
            source: pack.source,
            stickers,
            ponies: pack.ponies,
        });
    }
    out
}

pub(crate) async fn packs(client: &Client, room: &Room) -> Vec<StickerPack> {
    sticker_packs(visible_packs(client, room).await)
}

/// A room admin writes the room packs, and each sticker is a widget and a download.
pub(crate) const STICKER_LIMIT: usize = 500;

/// Anyone who can write a pack can add images, and each key press in a `:shortcode` reads them all.
pub(crate) const EMOTICON_LIMIT: usize = 2000;

// Adds the images of a pack whose usage matches `want` to `out` until it holds `limit` entries.
// `make` builds one entry from the shortcode and the image.
fn collect_images<T>(
    images: &BTreeMap<String, PackImage>,
    want: &PackUsage,
    limit: usize,
    out: &mut Vec<T>,
    make: impl Fn(&str, &PackImage) -> T,
) {
    for (shortcode, image) in images {
        if out.len() >= limit {
            return;
        }
        if serves(&image.usage, want) {
            out.push(make(shortcode, image));
        }
    }
}

fn collect(images: &BTreeMap<String, PackImage>, limit: usize, out: &mut Vec<Sticker>) {
    collect_images(images, &PackUsage::Sticker, limit, out, |code, image| {
        Sticker {
            body: image.body.clone().unwrap_or_else(|| code.to_owned()),
            url: image.url.clone(),
            info: image.info.clone().unwrap_or_else(ImageInfo::new),
        }
    });
}

fn serves(usage: &std::collections::BTreeSet<PackUsage>, want: &PackUsage) -> bool {
    usage.is_empty() || usage.contains(want)
}

#[derive(Clone, Debug)]
pub(crate) struct Emoticon {
    pub shortcode: String,
    pub body: String,
    pub url: OwnedMxcUri,
    pub info: ImageInfo,
}

pub(crate) async fn emoticons(client: &Client, room: &Room) -> Vec<Emoticon> {
    let mut out = Vec::new();
    for pack in visible_packs(client, room).await {
        collect_emoticons(&pack.images, &mut out);
    }
    out
}

fn collect_emoticons(images: &BTreeMap<String, PackImage>, out: &mut Vec<Emoticon>) {
    collect_images(
        images,
        &PackUsage::Emoticon,
        EMOTICON_LIMIT,
        out,
        |code, image| Emoticon {
            shortcode: code.to_owned(),
            body: image.body.clone().unwrap_or_else(|| code.to_owned()),
            url: image.url.clone(),
            info: image.info.clone().unwrap_or_else(ImageInfo::new),
        },
    );
}

/// Emoticons whose shortcode or body matches `query`, best first: exact shortcode, case-only
/// difference, shortcode prefix, then shortcode substring.
pub(crate) fn emoticon_matches<'a>(
    emoticons: &'a [Emoticon],
    query: &str,
    limit: usize,
) -> Vec<&'a Emoticon> {
    let typed = query.trim();
    let query = crate::support::casefold::key(query);
    let mut ranked: Vec<(u8, &Emoticon)> = emoticons
        .iter()
        .filter_map(|emoticon| {
            let shortcode = emoticon.shortcode.as_str();
            let rank = if shortcode == typed {
                0
            } else if crate::support::casefold::key(shortcode) == query {
                1
            } else if crate::support::casefold::starts_with(shortcode, &query) {
                2
            } else if crate::support::casefold::any_contains(
                [shortcode, emoticon.body.as_str()],
                &query,
            ) {
                3
            } else {
                return None;
            };
            Some((rank, emoticon))
        })
        .collect();
    // Stable sort, so two emoticons with the same rank keep their packs' order.
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked
        .into_iter()
        .take(limit)
        .map(|(_, emoticon)| emoticon)
        .collect()
}

pub(crate) fn find_emoticon<'a>(
    emoticons: &'a [Emoticon],
    shortcode: &str,
) -> Option<&'a Emoticon> {
    emoticons
        .iter()
        .find(|emoticon| emoticon.shortcode == shortcode)
        .or_else(|| {
            let wanted = crate::support::casefold::key(shortcode);
            emoticons
                .iter()
                .find(|emoticon| crate::support::casefold::key(&emoticon.shortcode) == wanted)
        })
}

pub(super) fn unique_shortcode(images: &BTreeMap<String, PackImage>, body: &str) -> String {
    let base: String = body
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let base = base.trim_matches('_').to_lowercase();
    let base = if base.is_empty() {
        "sticker".to_owned()
    } else {
        base
    };
    if !images.contains_key(&base) {
        return base;
    }
    let mut n = 1u32;
    loop {
        let code = format!("{base}_{n}");
        if !images.contains_key(&code) {
            return code;
        }
        n += 1;
    }
}

pub(super) fn image_info(mime: &mime::Mime, len: usize, dims: Option<(u32, u32)>) -> ImageInfo {
    let mut info = ImageInfo::new();
    info.mimetype = Some(mime.to_string());
    info.size = UInt::try_from(len).ok();
    if let Some((width, height)) = dims {
        info.width = Some(UInt::from(width));
        info.height = Some(UInt::from(height));
    }
    info
}

// Counts this app's changes to a sticker pack. A picker with an earlier count must refetch.
static EPOCH: SharedGeneration = SharedGeneration::new();

pub(crate) fn epoch() -> u64 {
    EPOCH.current()
}

pub(super) fn mark_changed() {
    EPOCH.bump();
}

pub(crate) async fn fetch_bytes(client: &Client, url: &OwnedMxcUri) -> Result<Vec<u8>, String> {
    crate::chat::fetch_file(client, MediaSource::Plain(url.clone())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::mxc_uri;

    #[test]
    fn packs_stop_at_limit() {
        let image: PackImage = serde_json::from_value(serde_json::json!({
            "url": "mxc://example.org/a"
        }))
        .expect("an image");
        let images: BTreeMap<String, PackImage> = (0..STICKER_LIMIT + 100)
            .map(|n| (format!("s{n}"), image.clone()))
            .collect();
        let pack = |source| VisiblePack {
            ponies: true,
            name: None,
            source,
            images: images.clone(),
        };
        let packs = sticker_packs(vec![
            pack(PackSource::Personal),
            pack(PackSource::Room {
                state_key: String::new(),
                editable: false,
                everywhere: false,
            }),
        ]);
        let total: usize = packs.iter().map(|pack| pack.stickers.len()).sum();
        assert_eq!(total, STICKER_LIMIT);
    }

    #[test]
    fn emoticons_stop_at_their_limit() {
        let image = pack_image(&[], None);
        let images: BTreeMap<String, PackImage> = (0..EMOTICON_LIMIT + 100)
            .map(|n| (format!("e{n}"), image.clone()))
            .collect();
        let mut out = Vec::new();
        collect_emoticons(&images, &mut out);
        collect_emoticons(&images, &mut out);
        assert_eq!(out.len(), EMOTICON_LIMIT);
    }

    fn emoticon(shortcode: &str, body: &str) -> Emoticon {
        Emoticon {
            shortcode: shortcode.to_owned(),
            body: body.to_owned(),
            url: mxc_uri!("mxc://example.org/abc").to_owned(),
            info: ImageInfo::new(),
        }
    }

    fn pack_image(usage: &[PackUsage], body: Option<&str>) -> PackImage {
        let mut image = PackImage::new(mxc_uri!("mxc://example.org/abc").to_owned());
        image.usage = usage.iter().cloned().collect();
        image.body = body.map(ToOwned::to_owned);
        image
    }

    #[test]
    fn empty_pack_kept_where_addable() {
        let empty = |source| VisiblePack {
            ponies: true,
            name: Some("Pack".to_owned()),
            source,
            images: BTreeMap::new(),
        };
        let room = |editable| PackSource::Room {
            state_key: String::new(),
            editable,
            everywhere: false,
        };
        let packs = sticker_packs(vec![
            empty(PackSource::Personal),
            empty(room(true)),
            empty(room(false)),
            empty(PackSource::Elsewhere {
                room_id: matrix_sdk::ruma::owned_room_id!("!b:example.org"),
                state_key: String::new(),
            }),
        ]);
        let sources: Vec<PackSource> = packs.into_iter().map(|pack| pack.source).collect();
        assert_eq!(sources, [PackSource::Personal, room(true)]);
    }

    #[test]
    fn pack_retains_name_and_stickers() {
        let mut images = BTreeMap::new();
        images.insert("party".to_owned(), pack_image(&[PackUsage::Sticker], None));
        images.insert("smile".to_owned(), pack_image(&[PackUsage::Emoticon], None));
        let packs = sticker_packs(vec![
            VisiblePack {
                ponies: true,
                name: None,
                source: PackSource::Personal,
                images: images.clone(),
            },
            VisiblePack {
                ponies: true,
                name: Some("Cats".to_owned()),
                source: PackSource::Room {
                    state_key: "cats".to_owned(),
                    editable: false,
                    everywhere: true,
                },
                images,
            },
        ]);
        assert_eq!(packs.len(), 2);
        assert_eq!(packs[1].name.as_deref(), Some("Cats"));
        assert_eq!(packs[1].stickers.len(), 1);
        assert_eq!(packs[1].stickers[0].body, "party");
    }

    #[test]
    fn collect_dual_use_images() {
        let mut images = BTreeMap::new();
        images.insert("party".to_owned(), pack_image(&[PackUsage::Sticker], None));
        images.insert("wave".to_owned(), pack_image(&[], None));
        let mut out = Vec::new();
        collect(&images, STICKER_LIMIT, &mut out);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn collect_drops_emoji_only_images() {
        let mut images = BTreeMap::new();
        images.insert("smile".to_owned(), pack_image(&[PackUsage::Emoticon], None));
        let mut out = Vec::new();
        collect(&images, STICKER_LIMIT, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn emoticon_only_image_not_sticker() {
        let mut images = BTreeMap::new();
        images.insert("smile".to_owned(), pack_image(&[PackUsage::Emoticon], None));
        images.insert("party".to_owned(), pack_image(&[PackUsage::Sticker], None));
        images.insert("wave".to_owned(), pack_image(&[], None));

        let mut stickers = Vec::new();
        collect(&images, STICKER_LIMIT, &mut stickers);
        let sticker_codes: Vec<&str> = stickers.iter().map(|s| s.body.as_str()).collect();
        assert_eq!(sticker_codes, ["party", "wave"]);

        let mut emoticons = Vec::new();
        collect_emoticons(&images, &mut emoticons);
        let codes: Vec<&str> = emoticons.iter().map(|e| e.shortcode.as_str()).collect();
        assert_eq!(codes, ["smile", "wave"]);
    }

    #[test]
    fn emoticon_body_uses_shortcode() {
        let mut images = BTreeMap::new();
        images.insert("hi".to_owned(), pack_image(&[], Some("Hello there")));
        images.insert("bye".to_owned(), pack_image(&[], None));
        let mut out = Vec::new();
        collect_emoticons(&images, &mut out);
        assert_eq!(out[0].body, "bye", "no body: the shortcode stands in");
        assert_eq!(out[1].body, "Hello there");
    }

    #[test]
    fn exact_shortcode_ranks_first() {
        let emoticons = vec![
            emoticon("partying", "Partying face"),
            emoticon("party", "Party"),
            emoticon("after_party", "The one after"),
        ];
        let found = emoticon_matches(&emoticons, "party", 8);
        let codes: Vec<&str> = found.iter().map(|e| e.shortcode.as_str()).collect();
        assert_eq!(codes, ["party", "partying", "after_party"]);
        let accented = vec![emoticon("élanx", "y"), emoticon("Élan", "x")];
        let found = emoticon_matches(&accented, "élan", 8);
        assert_eq!(found[0].shortcode, "Élan", "exact match folds case");
    }

    #[test]
    fn exact_case_ranks_first() {
        let emoticons = vec![emoticon("Party", "Big"), emoticon("party", "Small")];
        let codes = |query: &str| -> Vec<String> {
            emoticon_matches(&emoticons, query, 8)
                .iter()
                .map(|e| e.shortcode.clone())
                .collect()
        };
        assert_eq!(codes("party"), ["party", "Party"]);
        assert_eq!(codes("Party"), ["Party", "party"]);
        assert_eq!(codes("PARTY"), ["Party", "party"], "pack order fallback");
    }

    #[test]
    fn find_emoticon_prefers_exact_case() {
        let emoticons = vec![emoticon("Party", "Big"), emoticon("party", "Small")];
        let body = |code: &str| find_emoticon(&emoticons, code).map(|e| e.body.as_str());
        assert_eq!(body("party"), Some("Small"));
        assert_eq!(body("Party"), Some("Big"));
        assert_eq!(body("PARTY"), Some("Big"), "fold fallback");
        assert_eq!(body("zebra"), None);
    }

    #[test]
    fn emoticon_query_body_and_bounds() {
        let emoticons = vec![
            emoticon("pp", "Party parrot"),
            emoticon("nope", "Nothing like it"),
        ];
        let found = emoticon_matches(&emoticons, "parrot", 8);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].shortcode, "pp");
        assert!(emoticon_matches(&emoticons, "zebra", 8).is_empty());
        let many: Vec<Emoticon> = (0..20).map(|n| emoticon(&format!("p{n}"), "p")).collect();
        assert_eq!(emoticon_matches(&many, "p", 8).len(), 8);
        assert_eq!(emoticon_matches(&emoticons, "", 8).len(), 2);
    }

    #[test]
    fn unique_shortcode_sanitizes_and_dedupes() {
        let mut images = BTreeMap::new();
        assert_eq!(unique_shortcode(&images, "Party Time!"), "party_time");
        images.insert(
            "party_time".to_owned(),
            PackImage::new(mxc_uri!("mxc://example.org/a").to_owned()),
        );
        assert_eq!(unique_shortcode(&images, "Party Time!"), "party_time_1");
        assert_eq!(unique_shortcode(&images, "***"), "sticker");
    }

    #[test]
    fn collect_body_uses_shortcode() {
        let mut images = BTreeMap::new();
        images.insert("party".to_owned(), pack_image(&[PackUsage::Sticker], None));
        images.insert(
            "hi".to_owned(),
            pack_image(&[PackUsage::Sticker], Some("Hello there")),
        );
        let mut out = Vec::new();
        collect(&images, STICKER_LIMIT, &mut out);
        let bodies: Vec<&str> = out.iter().map(|sticker| sticker.body.as_str()).collect();
        assert!(bodies.contains(&"party"));
        assert!(bodies.contains(&"Hello there"));
    }
}
