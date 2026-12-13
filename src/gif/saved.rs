//! Recent and favorite GIFs in account data, one event per provider, read from an in-memory copy.
//! GIPHY forbids copying its media URLs, so its event holds IDs and a view looks them up again.

use std::cell::RefCell;

use matrix_sdk::ruma::events::macros::EventContent;
use matrix_sdk::Client;
use serde::{Deserialize, Serialize};

use crate::support::account_data::{self, Synced};

use super::provider::{Provider, GIPHY};
use super::Gif;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedGif {
    pub title: String,
    pub preview_url: String,
    pub full_url: String,
}

impl From<&Gif> for SavedGif {
    fn from(gif: &Gif) -> Self {
        Self {
            title: gif.title.clone(),
            preview_url: gif.preview_url.clone(),
            full_url: gif.full_url.clone(),
        }
    }
}

impl From<SavedGif> for Gif {
    fn from(saved: SavedGif) -> Self {
        Self {
            id: String::new(),
            title: saved.title,
            preview_url: saved.preview_url,
            full_url: saved.full_url,
            creator: None,
        }
    }
}

const RECENT_CAP: usize = 24;
// Recents and favorites share one event, and a homeserver rejects one over about 64 KB.
const FAVOURITE_CAP: usize = 100;

/// 0.1.91 reads every field and rewrites the whole event, so no other provider's data can go in it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "io.github.ceearrbee.recent_gifs", kind = GlobalAccountData)]
pub(crate) struct RecentGifsEventContent {
    #[serde(default)]
    recent: Vec<SavedGif>,
    #[serde(default)]
    favourites: Vec<SavedGif>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, EventContent)]
#[ruma_event(type = "io.github.ceearrbee.giphy_gifs", kind = GlobalAccountData)]
pub(crate) struct GiphyGifsEventContent {
    #[serde(default)]
    recent: Vec<String>,
    #[serde(default)]
    favourites: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum List {
    Recent,
    Favourites,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Saved {
    Gifs(Vec<Gif>),
    Ids(Vec<String>),
}

fn push_recent<T>(list: &mut Vec<T>, item: T, key: impl Fn(&T) -> &str) {
    list.retain(|saved| key(saved) != key(&item));
    list.insert(0, item);
    list.truncate(RECENT_CAP);
}

// Returns true if the list changed.
fn mark<T>(list: &mut Vec<T>, item: T, on: bool, key: impl Fn(&T) -> &str) -> bool {
    let pos = list.iter().position(|saved| key(saved) == key(&item));
    match (on, pos) {
        (true, None) => {
            list.insert(0, item);
            // Drop the oldest favorite, or the homeserver rejects the whole event.
            list.truncate(FAVOURITE_CAP);
        }
        (false, Some(pos)) => {
            list.remove(pos);
        }
        _ => return false,
    }
    true
}

fn by_url(gif: &SavedGif) -> &str {
    &gif.full_url
}

thread_local! {
    static KLIPY_STORE: RefCell<Synced<RecentGifsEventContent>> = RefCell::default();
    static GIPHY_STORE: RefCell<Synced<GiphyGifsEventContent>> = RefCell::default();
}

fn is_giphy(provider: &Provider) -> bool {
    provider.id == GIPHY.id
}

/// Drops the client and every list on logout, so no recent GIF leaks to the next account.
pub(crate) fn clear_client() {
    account_data::detach(&KLIPY_STORE);
    account_data::detach(&GIPHY_STORE);
}

pub(crate) fn set_client(client: Client) {
    account_data::attach(&KLIPY_STORE, client.clone(), || {});
    account_data::attach(&GIPHY_STORE, client, || {});
}

const NOT_SAVED: &str = "GIF lists";

pub(crate) fn record_recent(provider: &Provider, gif: &Gif) {
    if is_giphy(provider) {
        account_data::edit(&GIPHY_STORE, NOT_SAVED, |s| {
            push_recent(&mut s.recent, gif.id.clone(), String::as_str);
        });
    } else {
        account_data::edit(&KLIPY_STORE, NOT_SAVED, |s| {
            push_recent(&mut s.recent, gif.into(), by_url);
        });
    }
}

pub(crate) fn list(provider: &Provider, which: List) -> Saved {
    if is_giphy(provider) {
        let store = account_data::read(&GIPHY_STORE, Clone::clone);
        Saved::Ids(match which {
            List::Recent => store.recent,
            List::Favourites => store.favourites,
        })
    } else {
        let store = account_data::read(&KLIPY_STORE, Clone::clone);
        let list = match which {
            List::Recent => store.recent,
            List::Favourites => store.favourites,
        };
        Saved::Gifs(list.into_iter().map(Gif::from).collect())
    }
}

pub(crate) fn clear(provider: &Provider, which: List) {
    if is_giphy(provider) {
        account_data::edit(&GIPHY_STORE, NOT_SAVED, |s| match which {
            List::Recent => s.recent.clear(),
            List::Favourites => s.favourites.clear(),
        });
    } else {
        account_data::edit(&KLIPY_STORE, NOT_SAVED, |s| match which {
            List::Recent => s.recent.clear(),
            List::Favourites => s.favourites.clear(),
        });
    }
}

pub(crate) fn is_favourite(provider: &Provider, gif: &Gif) -> bool {
    if is_giphy(provider) {
        account_data::read(&GIPHY_STORE, |s| s.favourites.contains(&gif.id))
    } else {
        account_data::read(&KLIPY_STORE, |s| {
            s.favourites
                .iter()
                .any(|saved| saved.full_url == gif.full_url)
        })
    }
}

/// Returns false while the list isn't loaded.
#[must_use]
pub(crate) fn set_favourite(provider: &Provider, gif: &Gif, on: bool) -> bool {
    if is_favourite(provider, gif) == on {
        return true;
    }
    if is_giphy(provider) {
        account_data::edit(&GIPHY_STORE, NOT_SAVED, |s| {
            mark(&mut s.favourites, gif.id.clone(), on, String::as_str);
        })
    } else {
        account_data::edit(&KLIPY_STORE, NOT_SAVED, |s| {
            mark(&mut s.favourites, gif.into(), on, by_url);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::provider::KLIPY;

    fn saved(n: usize) -> SavedGif {
        SavedGif {
            title: format!("GIF {n}"),
            preview_url: format!("sm-{n}"),
            full_url: format!("md-{n}"),
        }
    }

    fn giphy_gif(n: usize) -> Gif {
        Gif {
            id: format!("id-{n}"),
            title: format!("GIF {n}"),
            preview_url: format!("fw-{n}"),
            full_url: format!("original-{n}"),
            creator: Some("Some Studio".to_owned()),
        }
    }

    #[test]
    fn resent_gif_moves_to_front() {
        let mut list = vec![saved(1), saved(2), saved(3)];
        push_recent(&mut list, saved(3), by_url);
        assert_eq!(list, [saved(3), saved(1), saved(2)]);
    }

    #[test]
    fn recent_list_is_capped() {
        let mut list = Vec::new();
        for n in 0..30 {
            push_recent(&mut list, format!("id-{n}"), String::as_str);
        }
        assert_eq!(list.len(), RECENT_CAP);
        assert_eq!(list[0], "id-29");
        assert_eq!(list[RECENT_CAP - 1], "id-6");
    }

    #[test]
    fn favorite_is_set_once() {
        let mut list = Vec::new();
        assert!(mark(&mut list, saved(1), true, by_url));
        assert!(!mark(&mut list, saved(1), true, by_url));
        let mut many = Vec::new();
        for n in 0..=FAVOURITE_CAP {
            mark(&mut many, n.to_string(), true, String::as_str);
        }
        assert_eq!(many.len(), FAVOURITE_CAP, "favorites capped");
        assert_eq!(many[0], FAVOURITE_CAP.to_string(), "the newest stays");
        assert_eq!(list, [saved(1)]);
        assert!(!mark(&mut list, saved(2), false, by_url));
        assert!(mark(&mut list, saved(1), false, by_url));
        assert!(list.is_empty());
    }

    #[test]
    fn event_missing_one_list_parses() {
        let json = r#"{"recent":[{"title":"Cat","preview_url":"sm-1","full_url":"md-1"}]}"#;
        let store: RecentGifsEventContent = serde_json::from_str(json).expect("the event parses");
        assert_eq!(store.recent.len(), 1);
        assert!(store.favourites.is_empty());
    }

    #[test]
    fn event_round_trips() {
        let store = RecentGifsEventContent {
            recent: vec![saved(1), saved(2)],
            favourites: vec![saved(3)],
        };
        let json = serde_json::to_string(&store).expect("it writes");
        let back: RecentGifsEventContent = serde_json::from_str(&json).expect("it reads");
        assert_eq!(back, store);
    }

    #[test]
    fn old_store_reads_klipy() {
        #[derive(Deserialize)]
        #[expect(dead_code, reason = "the fields only have to parse")]
        struct Old {
            title: String,
            preview_url: String,
            full_url: String,
        }
        #[derive(Deserialize)]
        struct OldEvent {
            #[serde(default)]
            recent: Vec<Old>,
            #[serde(default)]
            favourites: Vec<Old>,
        }
        let store = RecentGifsEventContent {
            recent: vec![saved(1)],
            favourites: vec![saved(2), saved(3)],
        };
        let json = serde_json::to_string(&store).expect("it writes");
        let old: OldEvent = serde_json::from_str(&json).expect("0.1.91 reads it");
        assert_eq!((old.recent.len(), old.favourites.len()), (1, 2));
    }

    #[test]
    fn giphy_lists_hold_only_ids() {
        clear_client();
        record_recent(&GIPHY, &giphy_gif(1));
        assert!(set_favourite(&GIPHY, &giphy_gif(2), true));
        let json = account_data::read(&GIPHY_STORE, |s| {
            serde_json::to_value(s).expect("it writes")
        });
        assert_eq!(
            json,
            serde_json::json!({"recent": ["id-1"], "favourites": ["id-2"]})
        );
        assert!(is_favourite(&GIPHY, &giphy_gif(2)));
        assert_eq!(
            list(&GIPHY, List::Recent),
            Saved::Ids(vec!["id-1".to_owned()])
        );
        clear_client();
    }

    #[test]
    fn each_provider_keeps_own_lists() {
        clear_client();
        record_recent(&GIPHY, &giphy_gif(1));
        record_recent(&KLIPY, &Gif::from(saved(1)));
        assert!(set_favourite(&KLIPY, &Gif::from(saved(2)), true));
        assert!(!is_favourite(&GIPHY, &Gif::from(saved(2))));
        clear(&KLIPY, List::Recent);
        assert_eq!(list(&KLIPY, List::Recent), Saved::Gifs(Vec::new()));
        assert_eq!(
            list(&KLIPY, List::Favourites),
            Saved::Gifs(vec![Gif::from(saved(2))])
        );
        assert_eq!(
            list(&GIPHY, List::Recent),
            Saved::Ids(vec!["id-1".to_owned()])
        );
        clear_client();
        assert_eq!(list(&GIPHY, List::Recent), Saved::Ids(Vec::new()));
    }
}
