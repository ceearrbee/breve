//! Room objects outside the buddy list store, such as a tab restored at startup before the list
//! held its room. The list writes the parent space onto them so the tab header shows it.

use std::cell::RefCell;
use std::collections::HashMap;

use glib::prelude::*;

use super::RoomObject;

thread_local! {
    static STANDALONE: RefCell<Vec<glib::WeakRef<RoomObject>>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn track(room: &RoomObject) {
    STANDALONE.with(|tracked| {
        let mut tracked = tracked.borrow_mut();
        tracked.retain(|weak| weak.upgrade().is_some());
        tracked.push(room.downgrade());
    });
}

pub(super) fn live() -> Vec<RoomObject> {
    STANDALONE.with(|tracked| {
        tracked
            .borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    })
}

/// Clears the parent if `index` has none. Returns whether the parent ID changed.
pub(super) fn write_parent(room: &RoomObject, index: &HashMap<String, (String, String)>) -> bool {
    let (id, name) = index
        .get(&room.room_id())
        .cloned()
        .unwrap_or_else(|| (String::new(), String::new()));
    let changed = room.parent_space_id() != id;
    if changed {
        room.set_parent_space_id(id);
    }
    if room.parent_space_name() != name {
        room.set_parent_space_name(name);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Roster;

    #[test]
    fn tracked_room_gets_parent_space() {
        skip_without_gtk!();
        let roster = Roster::new();
        let tab: RoomObject = glib::Object::new();
        tab.set_room_id("!tab:example.org");
        track(&tab);
        let index = HashMap::from([(
            "!tab:example.org".to_owned(),
            ("!space:example.org".to_owned(), "Space".to_owned()),
        )]);
        // A tab outside the store doesn't change the grouping. No change is reported.
        assert!(!roster.set_parent_index(&index));
        assert_eq!(tab.parent_space_id(), "!space:example.org");
        assert_eq!(tab.parent_space_name(), "Space");
    }
}
