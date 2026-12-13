use std::collections::BTreeMap;

use matrix_sdk::ruma::owned_room_id;

use super::*;
use crate::domain::image_packs::{PackImage, PackUsage};

fn pack(source: PackSource, urls: &[&str]) -> VisiblePack {
    let images = urls
        .iter()
        .enumerate()
        .map(|(at, url)| {
            let mut image = PackImage::new(OwnedMxcUri::from(*url));
            image.usage = std::iter::once(PackUsage::Sticker).collect();
            (format!("s{at}"), image)
        })
        .collect::<BTreeMap<_, _>>();
    VisiblePack {
        ponies: true,
        name: None,
        source,
        images,
    }
}

fn removal(pack: PackKey, url: &str, at: Instant) -> Removal {
    Removal {
        pack,
        url: OwnedMxcUri::from(url),
        at,
    }
}

fn urls(pack: &VisiblePack) -> Vec<String> {
    pack.images.values().map(|i| i.url.to_string()).collect()
}

#[test]
fn removed_sticker_waits_for_store() {
    let room = owned_room_id!("!r:example.org");
    let now = Instant::now();
    let mut pending = vec![removal(PackKey::Personal, "mxc://localhost/a", now)];
    let mut packs = vec![pack(
        PackSource::Personal,
        &["mxc://localhost/a", "mxc://localhost/b"],
    )];
    apply_at(&mut pending, &mut packs, &room, now);
    assert_eq!(urls(&packs[0]), ["mxc://localhost/b"]);
    assert_eq!(pending.len(), 1, "store not agreed");
}

#[test]
fn removal_goes_when_store_agrees() {
    let room = owned_room_id!("!r:example.org");
    let now = Instant::now();
    let mut pending = vec![removal(PackKey::Personal, "mxc://localhost/a", now)];
    let mut packs = vec![pack(PackSource::Personal, &["mxc://localhost/b"])];
    apply_at(&mut pending, &mut packs, &room, now);
    assert!(pending.is_empty());
    assert_eq!(urls(&packs[0]), ["mxc://localhost/b"]);
}

#[test]
fn room_removal_limited_to_room() {
    let room = owned_room_id!("!r:example.org");
    let now = Instant::now();
    let url = "mxc://localhost/a";
    let mut pending = vec![removal(
        PackKey::Room(room.clone(), String::new()),
        url,
        now,
    )];
    let here = PackSource::Room {
        state_key: String::new(),
        editable: true,
        everywhere: false,
    };
    let other = PackSource::Elsewhere {
        room_id: owned_room_id!("!other:example.org"),
        state_key: String::new(),
    };
    let mut packs = vec![
        pack(PackSource::Personal, &[url]),
        pack(here, &[url]),
        pack(other, &[url]),
    ];
    apply_at(&mut pending, &mut packs, &room, now);
    assert_eq!(urls(&packs[0]), [url], "personal pack keeps url");
    assert!(urls(&packs[1]).is_empty());
    assert_eq!(urls(&packs[2]), [url], "another room lost it");
}

#[test]
fn removal_ends_after_hold() {
    let room = owned_room_id!("!r:example.org");
    let then = Instant::now();
    let mut pending = vec![removal(PackKey::Personal, "mxc://localhost/a", then)];
    let mut packs = vec![pack(PackSource::Personal, &["mxc://localhost/a"])];
    apply_at(&mut pending, &mut packs, &room, then + HOLD);
    assert!(pending.is_empty());
    assert_eq!(urls(&packs[0]), ["mxc://localhost/a"]);
}

#[test]
fn removal_waits_for_unread_pack() {
    let room = owned_room_id!("!r:example.org");
    let now = Instant::now();
    let mut pending = vec![removal(PackKey::Personal, "mxc://localhost/a", now)];
    apply_at(&mut pending, &mut [], &room, now);
    assert_eq!(pending.len(), 1);
}

#[test]
fn sticker_added_again_ends_removal() {
    let now = Instant::now();
    let url = OwnedMxcUri::from("mxc://localhost/a");
    let other = owned_room_id!("!r:example.org");
    let mut pending = vec![
        removal(PackKey::Personal, "mxc://localhost/a", now),
        removal(PackKey::Personal, "mxc://localhost/b", now),
        removal(
            PackKey::Room(other, String::new()),
            "mxc://localhost/a",
            now,
        ),
    ];
    end_removals(&mut pending, &PackKey::Personal, &[url]);
    let left: Vec<(PackKey, String)> = pending
        .iter()
        .map(|r| (r.pack.clone(), r.url.to_string()))
        .collect();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left
        .iter()
        .all(|(pack, url)| *pack != PackKey::Personal || url != "mxc://localhost/a"));
}

// A room can have an `im.ponies` pack and a stable `m.room.image_pack` pack under
// one state key; Breve writes only the first.
#[test]
fn removal_pends_until_stable_pack_agrees() {
    let room = owned_room_id!("!r:example.org");
    let now = Instant::now();
    let url = "mxc://localhost/a";
    let source = || PackSource::Room {
        state_key: String::new(),
        editable: true,
        everywhere: false,
    };
    let mut pending = vec![removal(
        PackKey::Room(room.clone(), String::new()),
        url,
        now,
    )];
    let mut stable = pack(source(), &[url]);
    stable.ponies = false;
    let mut packs = vec![pack(source(), &[url]), stable];
    apply_at(&mut pending, &mut packs, &room, now);
    assert!(urls(&packs[0]).is_empty(), "written pack empty");
    assert_eq!(urls(&packs[1]), [url], "stable pack keeps url");
    assert_eq!(pending.len(), 1, "removal stays pending");

    // The stable pack lacks it and comes last, and the removal still waits.
    let mut stable = pack(source(), &[]);
    stable.ponies = false;
    let mut packs = vec![pack(source(), &[url]), stable];
    apply_at(&mut pending, &mut packs, &room, now);
    assert!(urls(&packs[0]).is_empty());
    assert_eq!(pending.len(), 1, "stable pack ends removal");
}

#[test]
fn session_end_forgets_removals() {
    note_removed(PackKey::Personal, OwnedMxcUri::from("mxc://localhost/a"));
    clear();
    assert!(PENDING.lock().expect("the lock").is_empty());
}
