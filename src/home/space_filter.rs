//! Space filter of the catch-up page. Each space with unread messages gets a chip with its count.
//! Order and badge rule match the icon strip's, from [`crate::domain::spaces_store`].

use std::collections::{HashMap, HashSet};

use adw::prelude::*;

use super::digest::{self, FeedRoom};
use crate::models::{RoomObject, Roster};

const CHIP_CHARS: i32 = 16;

// Max characters of a space name in a chip's accessible text.
const NAME_CHARS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpaceTile {
    pub id: String,
    pub name: String,
    pub rooms: usize,
    pub unread: u32,
    pub mention: bool,
}

fn tile_description(rooms: usize, unread: u32, mention: bool) -> String {
    let mut parts = vec![crate::domain::counts::rooms(rooms)];
    if mention {
        parts.push(gettextrs::gettext("A message here mentions you."));
    }
    if unread > 0 {
        parts.push(crate::support::i18n::ngettext(
            "{n} unread message.",
            "{n} unread messages.",
            unread,
        ));
    }
    crate::domain::announce::sentences(parts)
}

/// In the icon strip's order. `children` is the cache the icon strip badges read.
pub(crate) fn tiles(
    roster: &Roster,
    children: &HashMap<String, HashSet<String>>,
    candidates: &[FeedRoom],
) -> Vec<SpaceTile> {
    let spaces: HashMap<String, String> =
        crate::support::list_model::items::<RoomObject>(&roster.spaces)
            .map(|space| (space.room_id(), space.display_name()))
            .collect();
    // A flat filter makes each space a root. Pinned and muted spaces keep the icon strip's order.
    let hierarchy: Vec<(String, usize)> =
        crate::support::list_model::items::<RoomObject>(&roster.spaces)
            .map(|space| (space.room_id(), 0))
            .collect();
    crate::domain::spaces_store::ordered_spaces(
        &hierarchy,
        &crate::domain::spaces_store::order(),
        &crate::domain::spaces_store::pinned(),
        &crate::domain::spaces_store::muted(),
    )
    .into_iter()
    .filter_map(|(id, _)| {
        let name = spaces.get(&id)?.clone();
        let ids = children.get(&id).cloned().unwrap_or_default();
        let rooms: Vec<FeedRoom> = candidates
            .iter()
            .filter(|room| ids.contains(&room.id) && !room.direct)
            .cloned()
            .collect();
        let (unread, mention) = digest::space_unread(&rooms);
        Some(SpaceTile {
            id,
            name,
            rooms: ids.len(),
            unread,
            mention,
        })
    })
    .filter(|tile| tile.unread > 0)
    .collect()
}

/// `None` is the chip for all spaces.
pub(crate) fn chip(tile: Option<&SpaceTile>) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .css_classes(["space-chip-filter"])
        .build();
    match tile {
        Some(tile) => style_chip(&button, tile),
        None => button.set_child(Some(&gtk::Label::new(Some(&gettextrs::gettext("All"))))),
    }
    button
}

pub(crate) fn same_spaces(shown: &[SpaceTile], tiles: &[SpaceTile]) -> bool {
    shown.len() == tiles.len() && shown.iter().zip(tiles).all(|(a, b)| a.id == b.id)
}

pub(crate) fn style_chip(button: &gtk::ToggleButton, tile: &SpaceTile) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(
        &gtk::Box::builder()
            .valign(gtk::Align::Center)
            .css_classes([
                "space-dot",
                crate::domain::space_color::space_color_class(&tile.id),
            ])
            .build(),
    );
    row.append(
        &gtk::Label::builder()
            .label(&tile.name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(CHIP_CHARS)
            .build(),
    );
    let badge: &[&str] = if tile.mention {
        &["unread-badge", "numeric", "mention"]
    } else {
        &["unread-badge", "numeric"]
    };
    row.append(
        &gtk::Label::builder()
            .label(crate::roster::row::badge_text(tile.unread))
            .css_classes(badge.to_vec())
            .build(),
    );
    button.set_child(Some(&row));
    button.set_tooltip_text(Some(&tile.name));
    button.update_property(&[
        gtk::accessible::Property::Label(crate::support::chars::prefix(&tile.name, NAME_CHARS)),
        gtk::accessible::Property::Description(&tile_description(
            tile.rooms,
            tile.unread,
            tile.mention,
        )),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(id: &str, unread: u32, mention: bool) -> SpaceTile {
        SpaceTile {
            id: id.to_owned(),
            name: id.to_owned(),
            rooms: 3,
            unread,
            mention,
        }
    }

    #[test]
    fn chip_describes_badge_in_words() {
        assert_eq!(
            tile_description(4, 3, true),
            "4 rooms. A message here mentions you. 3 unread messages."
        );
        assert_eq!(tile_description(2, 0, false), "2 rooms.");
    }

    #[test]
    fn space_chips_update_in_place() {
        let shown = [tile("!a", 1, false), tile("!b", 2, false)];
        assert!(same_spaces(
            &shown,
            &[tile("!a", 5, true), tile("!b", 0, false)]
        ));
        assert!(!same_spaces(
            &shown,
            &[tile("!b", 2, false), tile("!a", 1, false)]
        ));
        assert!(!same_spaces(&shown, &[tile("!a", 1, false)]));
    }

    #[test]
    fn chip_skips_direct_messages() {
        skip_without_gtk!();
        let roster = Roster::new();
        let space: RoomObject = glib::Object::new();
        space.set_room_id("!s:example.org");
        space.set_is_space(true);
        roster.insert_synthetic(&space);
        let feed = |id: &str, direct| FeedRoom {
            id: id.to_owned(),
            direct,
            unread: 5,
            has_mention: direct,
            ..FeedRoom::default()
        };
        let candidates = [feed("!g:example.org", false), feed("!d:example.org", true)];
        let ids = candidates.iter().map(|room| room.id.clone()).collect();
        let children = HashMap::from([("!s:example.org".to_owned(), ids)]);
        let tiles = tiles(&roster, &children, &candidates);
        assert_eq!(tiles.len(), 1);
        assert_eq!((tiles[0].unread, tiles[0].mention), (5, false));
    }

    #[test]
    fn chip_shows_given_rollup() {
        skip_without_gtk!();
        let loud = chip(Some(&tile("!b:example.org", 5, true)));
        assert_eq!(loud.tooltip_text().as_deref(), Some("!b:example.org"));
        let every = chip(None);
        assert!(every.has_css_class("space-chip-filter"));
    }
}
