//! The You Looked At section of Join a Room shows rooms whose details the user opened, newest
//! first, kept on this device. An entry keeps alias and routes. A v12 room ID has no server name.

use serde::{Deserialize, Serialize};

pub(crate) const KEPT: usize = 8;
pub(crate) const ROUTES: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Looked {
    #[serde(rename = "id")]
    pub room_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<String>,
}

impl Looked {
    /// Parses a stored entry, JSON or a bare room ID. Invalid fields are dropped. With no valid
    /// room ID it gives `None`.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let raw = if text.trim_start().starts_with('{') {
            serde_json::from_str::<Self>(text).ok()?
        } else {
            Self {
                room_id: text.trim().to_owned(),
                ..Self::default()
            }
        };
        matrix_sdk::ruma::RoomId::parse(&raw.room_id).ok()?;
        let alias = raw
            .alias
            .filter(|alias| matrix_sdk::ruma::RoomAliasId::parse(alias).is_ok());
        let mut via: Vec<String> = Vec::new();
        for server in raw.via {
            if matrix_sdk::ruma::ServerName::parse(&server).is_ok() && !via.contains(&server) {
                via.push(server);
            }
        }
        via.truncate(ROUTES);
        Some(Self {
            room_id: raw.room_id,
            alias,
            via,
        })
    }

    /// A bare room ID if the entry has nothing else.
    pub(crate) fn to_text(&self) -> String {
        if self.alias.is_none() && self.via.is_empty() {
            return self.room_id.clone();
        }
        serde_json::to_string(self).unwrap_or_else(|_| self.room_id.clone())
    }
}

/// The valid entries of `kept`, one per room, up to [`KEPT`].
pub(crate) fn entries(kept: &[String]) -> Vec<Looked> {
    let mut out: Vec<Looked> = Vec::new();
    for entry in kept.iter().filter_map(|text| Looked::parse(text)) {
        if !out.iter().any(|seen| seen.room_id == entry.room_id) {
            out.push(entry);
        }
    }
    out.truncate(KEPT);
    out
}

/// `kept` with `entry` first and without any other entry for the same room. An entry with no
/// valid room ID changes nothing.
pub(crate) fn remember(kept: &[String], entry: &Looked) -> Vec<String> {
    let Some(entry) = Looked::parse(&entry.to_text()) else {
        return clean(kept);
    };
    let mut out = vec![entry.clone()];
    out.extend(
        entries(kept)
            .into_iter()
            .filter(|seen| seen.room_id != entry.room_id),
    );
    out.truncate(KEPT);
    out.iter().map(Looked::to_text).collect()
}

/// `kept` with only valid stored entries. The settings can be edited by hand.
pub(crate) fn clean(kept: &[String]) -> Vec<String> {
    entries(kept).iter().map(Looked::to_text).collect()
}

#[cfg(test)]
mod tests {
    use super::{clean, entries, remember, Looked, KEPT, ROUTES};

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn bare(id: &str) -> Looked {
        Looked {
            room_id: id.to_owned(),
            ..Looked::default()
        }
    }

    #[test]
    fn new_room_goes_first() {
        assert_eq!(
            remember(&ids(&["!a:example.org"]), &bare("!b:example.org")),
            ids(&["!b:example.org", "!a:example.org"])
        );
        assert_eq!(
            remember(&[], &bare("!a:example.org")),
            ids(&["!a:example.org"])
        );
    }

    #[test]
    fn seen_room_moves_to_front() {
        let kept = ids(&["!a:example.org", "!b:example.org", "!c:example.org"]);
        assert_eq!(
            remember(&kept, &bare("!c:example.org")),
            ids(&["!c:example.org", "!a:example.org", "!b:example.org"])
        );
    }

    #[test]
    fn list_limit_drops_oldest() {
        let kept: Vec<String> = (0..KEPT).map(|n| format!("!r{n}:hs")).collect();
        let next = remember(&kept, &bare("!new:example.org"));
        assert_eq!(next.len(), KEPT);
        assert_eq!(next[0], "!new:example.org");
        assert!(!next.contains(&format!("!r{}:hs", KEPT - 1)));
    }

    #[test]
    fn non_id_text_ignored() {
        let kept = ids(&["!a:example.org"]);
        assert_eq!(remember(&kept, &bare("#alias:example.org")), kept);
        assert_eq!(remember(&kept, &bare("")), kept);
    }

    #[test]
    fn clean_drops_junk_and_duplicates() {
        let dirty = ids(&[
            "!a:example.org",
            "junk",
            "!a:example.org",
            "",
            "{bad json",
            "!b:example.org",
        ]);
        assert_eq!(clean(&dirty), ids(&["!a:example.org", "!b:example.org"]));
        let long: Vec<String> = (0..20).map(|n| format!("!r{n}:hs")).collect();
        assert_eq!(clean(&long).len(), KEPT);
    }

    #[test]
    fn v12_entry_has_alias_routes() {
        let entry = Looked {
            room_id: "!31hneApxJ_1o-63DmFrpeqnkFfWppnzWso1JvH3ogLM".to_owned(),
            alias: Some("#rust:example.org".to_owned()),
            via: ids(&["example.org", "other.org"]),
        };
        let kept = remember(&[], &entry);
        assert!(kept[0].starts_with('{'), "stored with routes");
        assert_eq!(entries(&kept), [entry]);
    }

    #[test]
    fn bad_alias_routes_dropped() {
        let text = r#"{"id": "!a:example.org", "alias": "not an alias", "via": ["a.org", "a.org", "bad server!", "b.org", "c.org", "d.org"]}"#;
        let entry = Looked::parse(text).expect("an entry");
        assert_eq!(entry.alias, None);
        assert_eq!(entry.via, ids(&["a.org", "b.org", "c.org"]));
        assert_eq!(entry.via.len(), ROUTES);
        assert_eq!(Looked::parse(r#"{"id": "nope"}"#), None);
    }

    #[test]
    fn old_entry_reads_as_id() {
        assert_eq!(entries(&ids(&["!a:example.org"])), [bare("!a:example.org")]);
        assert_eq!(bare("!a:example.org").to_text(), "!a:example.org");
    }
}
