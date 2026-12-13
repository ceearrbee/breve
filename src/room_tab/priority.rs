//! Favorite and Low Priority in a tab's room menu, sharing [`crate::shell::room_prefs`] with the
//! roster row menu. Sync keeps the check marks current, as another device can change a tag.

use super::*;
use crate::shell::room_prefs::{self, Tag, Tags};

const TAG_ACTIONS: [(&str, Tag); 2] = [
    ("favourite", Tag::Favourite),
    ("low-priority", Tag::LowPriority),
];

impl RoomTab {
    pub(super) fn add_priority_actions(actions: &gio::SimpleActionGroup, tab: &Self) {
        for (name, tag) in TAG_ACTIONS {
            let action = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
            action.connect_change_state(weak!(tab as tab, move |_, state| {
                if let Some(on) = state.and_then(glib::Variant::get::<bool>) {
                    tab.set_priority(tag, on);
                }
            }));
            actions.add_action(&action);
        }
    }

    pub(super) fn follow_priority(&self, room: &RoomObject) {
        self.show_priority(tags_of(room));
        let tab = self.downgrade();
        let follow = move |room: &RoomObject| {
            if let Some(tab) = tab.upgrade() {
                tab.show_priority(tags_of(room));
            }
        };
        self.hold_badge_handler(room.connect_is_favourite_notify(follow.clone()));
        self.hold_badge_handler(room.connect_is_low_priority_notify(follow));
    }

    fn show_priority(&self, (favourite, low): Tags) {
        let Some(actions) = self.imp().room_actions.get() else {
            return;
        };
        for (name, on) in [("favourite", favourite), ("low-priority", low)] {
            if let Some(action) = crate::support::actions::simple_action(actions, name) {
                action.set_state(&on.to_variant());
            }
        }
    }

    // Updates the menu items immediately. If the homeserver refuses, restores the room's real
    // tags.
    fn set_priority(&self, tag: Tag, on: bool) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let Some(sdk_room) = room.room() else {
            return;
        };
        self.show_priority(room_prefs::tags_after(tags_of(&room), tag, on));
        room_prefs::set_tag(self, sdk_room, tag, on, |tab, held| {
            tab.show_priority(held);
        });
    }
}

fn tags_of(room: &RoomObject) -> Tags {
    (room.is_favourite(), room.is_low_priority())
}
