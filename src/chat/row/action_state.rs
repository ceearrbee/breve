//! Enables the `row.*` actions a bound row offers: delete, moderation bot, mute, pin.

use super::*;
use crate::chat::helpers::{can_bot_ban, can_delete_message, mute_offer, pin_offer};

impl ChatRow {
    /// Offered for a message the user can redact, and a moderator also gets it on others' messages.
    pub(super) fn refresh_delete_action(&self, item: &TimelineItemObject) {
        let delete = can_delete_message(
            item.kind(),
            item.can_delete(),
            self.imp().power.can_redact_others(),
            !item.event_id().is_empty(),
        );
        if item.earlier() {
            self.set_offers(super::Offers::earlier(item.kind()));
            return;
        }
        self.set_offers(super::Offers::of(item.kind(), item.can_edit(), delete));
    }

    /// Enables the Moderation Bot submenu for other users' messages. It needs ban power and a bot
    /// that accepts the command. The switch can change while the row shows, so each menu open
    /// rechecks.
    pub(in crate::chat) fn refresh_bot_ban_action(&self, item: &TimelineItemObject) {
        use crate::moderation::bot::{list, offers, BotAction};
        let imp = self.imp();
        let can_ban = imp.power.can_ban();
        let room_id = imp
            .room
            .borrow()
            .as_ref()
            .map(|room| room.room_id().to_string());
        let on = |takes: &dyn Fn(&str) -> bool| {
            let enabled = can_ban && room_id.as_deref().is_some_and(takes);
            can_bot_ban(
                item.kind(),
                &item.sender_id(),
                &imp.own_user_id.borrow(),
                can_ban,
                !item.event_id().is_empty(),
                enabled,
            )
        };
        self.set_row_action("bot-ban", on(&|id| offers(id, BotAction::Ban)));
        self.set_row_action("bot-kick", on(&|id| offers(id, BotAction::Kick)));
        self.set_row_action("list-ban", on(&list::has_list));
    }

    pub(in crate::chat) fn refresh_mute_action(&self, item: &TimelineItemObject) {
        let state = self.imp().power.mute_of(&item.sender_id());
        let (mute, unmute) = mute_offer(item.kind(), !item.event_id().is_empty(), state);
        self.set_row_action("mute-sender", mute);
        self.set_row_action("unmute-sender", unmute);
    }

    /// The pin list is room state read from this device.
    pub(in crate::chat) fn refresh_pin_action(&self, item: &TimelineItemObject) {
        let event_id = item.event_id();
        let can_pin = self.imp().power.can_pin();
        let pinned = self.imp().room.borrow().as_ref().is_some_and(|room| {
            room.pinned_event_ids()
                .unwrap_or_default()
                .iter()
                .any(|id| id.as_str() == event_id)
        });
        let (pin, unpin) = pin_offer(!event_id.is_empty(), can_pin, pinned);
        self.set_row_action("pin", pin);
        self.set_row_action("unpin", unpin);
    }

    /// A menu hides items whose action is off. `action_set_enabled` skips the inserted `row` group.
    pub(in crate::chat) fn set_row_action(&self, name: &str, enabled: bool) {
        if let Some(action) = self
            .imp()
            .row_actions
            .get()
            .and_then(|group| crate::support::actions::simple_action(group, name))
        {
            action.set_enabled(enabled);
        }
    }
}
