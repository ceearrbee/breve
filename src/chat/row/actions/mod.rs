//! Per-message actions of a [`ChatRow`]: reaction popover, poll widget and `fire_*` emitters.

use super::*;

mod media;
mod poll;
mod readers;
pub(in crate::chat) use poll::cap_poll_width;
#[cfg(test)]
pub(in crate::chat) use poll::{answer_button, Share};
use readers::readers_popover;
pub(in crate::chat) mod power;

impl super::ChatRow {
    pub(in crate::chat) fn ensure_reaction_popover(&self) {
        let button = &self.action_bar().react;
        if button.popover().is_none() {
            button.set_popover(Some(&self.reaction_popover()));
        }
    }

    pub(in crate::chat) fn ensure_row_menu(&self) {
        // The popup function runs at each open, so the model reads the current bot settings and
        // power.
        self.action_bar()
            .menu
            .set_menu_model(Some(&self.menu_model(false)));
    }

    pub(in crate::chat::row) fn ensure_send_error_parts(&self) {
        let imp = self.imp();
        if imp.send_error_label.borrow().is_some() {
            return;
        }
        let bar = imp.send_status_box.get();
        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        let label = gtk::Label::new(None);
        label.set_wrap(true);
        label.set_xalign(0.0);
        label.add_css_class("caption");
        let retry = gtk::Button::with_label(&gettextrs::gettext("Retry"));
        retry.add_css_class("flat");
        retry.add_css_class("caption");
        retry.connect_clicked(weak!(self as row, move |_| row.fire_retry_send()));
        let discard = gtk::Button::with_label(&gettextrs::gettext("Delete"));
        discard.add_css_class("flat");
        discard.add_css_class("caption");
        discard.connect_clicked(weak!(self as row, move |_| row.fire_discard_send()));
        bar.append(&icon);
        bar.append(&label);
        bar.append(&retry);
        bar.append(&discard);
        imp.send_error_label.replace(Some(label));
        imp.send_retry_button.replace(Some(retry));
        imp.send_discard_button.replace(Some(discard));
    }

    pub(super) fn reaction_popover(&self) -> gtk::Popover {
        let popover = gtk::Popover::new();
        let weak = popover.downgrade();
        let row = self.reaction_buttons(move || {
            if let Some(popover) = weak.upgrade() {
                popover.popdown();
            }
        });
        popover.set_child(Some(&row));
        popover
    }

    /// Quick reactions plus a More button for the full picker. `close` shuts the parent popover.
    pub(in crate::chat::row) fn reaction_buttons(
        &self,
        close: impl Fn() + Clone + 'static,
    ) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        for emoji in QUICK_REACTIONS {
            let button = gtk::Button::with_label(emoji);
            button.add_css_class("flat");
            button.add_css_class("quick-reaction");
            let label = reaction_label(emoji);
            button.set_tooltip_text(Some(&label));
            button.update_property(&[gtk::accessible::Property::Label(&label)]);
            let close = close.clone();
            button.connect_clicked(weak!(self as chat_row, move |_| {
                chat_row.fire_reaction(emoji);
                close();
            }));
            row.append(&button);
        }
        let more = gtk::Button::from_icon_name("list-add-symbolic");
        more.add_css_class("flat");
        crate::support::widgets::name_control(&more, &gettextrs::gettext("More emoji…"));
        more.connect_clicked(weak!(self as chat_row, move |_| {
            close();
            let Some(id) = chat_row.imp().item_id.borrow().clone() else {
                return;
            };
            // Anchor the picker at the row. A popover parented to the closed popover doesn't
            // show, and it holds the window's input grab.
            chat_row.fire(RowAction::PickExpression(id, chat_row.clone().upcast()));
        }));
        row.append(&more);
        row
    }

    /// A predecessor-room row is read-only, so actions, row actions and the menu limit themselves.
    pub(in crate::chat) fn is_earlier(&self) -> bool {
        self.on_bound(TimelineItemObject::earlier)
            .unwrap_or_default()
    }

    pub(in crate::chat::row) fn fire_react(&self) {
        self.fire_on_item(|id| RowAction::PickExpression(id, self.clone().upcast()));
    }

    fn fire_on_item(&self, make: impl FnOnce(TimelineEventItemId) -> RowAction) {
        let id = self.imp().item_id.borrow().clone();
        if let Some(id) = id {
            self.fire(make(id));
        }
    }

    // Runs `f` on the bound item with the borrow held. `f` must not call GTK or emit.
    fn on_bound<R>(&self, f: impl FnOnce(&TimelineItemObject) -> R) -> Option<R> {
        self.imp().bound_item.borrow().as_ref().map(f)
    }

    // Returns false when the row has no event ID and nothing was sent.
    fn fire_on_event(&self, make: impl FnOnce(String) -> RowAction) -> bool {
        let id = self.imp().event_id.borrow().clone();
        id.map(|id| self.fire(make(id))).is_some()
    }

    pub(super) fn fire(&self, action: RowAction) {
        // The view sends to the new room, and a row from the earlier room is read-only.
        if self.is_earlier() && !super::earlier::passes_from_earlier(&action) {
            return;
        }
        if let Some(handler) = self.imp().on_action.borrow().as_ref() {
            handler(action);
        }
    }

    /// Redact, ban, pin and mute power, shared per room for 30 s. A known answer, a denial too,
    /// outlives recycling. Opening the menu rereads it, and a failed read is retried at the next bind.
    pub(super) fn fetch_moderation_power(
        &self,
        room: &matrix_sdk::Room,
        item: &TimelineItemObject,
    ) {
        let imp = self.imp();
        if imp.power.known() {
            return;
        }
        let item = item.clone();
        crate::support::widgets::when_ready(
            self,
            power::moderation_power(room),
            move |obj, power| {
                // A failed lookup stays unknown, and the next bind asks again. A row bound
                // to another message since then, maybe of another room, takes nothing.
                if let Some(power) = power.filter(|_| obj.is_bound_to(&item)) {
                    obj.adopt_power(power, &item);
                }
            },
        );
    }

    fn is_bound_to(&self, item: &TimelineItemObject) -> bool {
        self.imp().bound_item.borrow().as_ref() == Some(item)
    }

    pub(in crate::chat) fn adopt_power(
        &self,
        power: std::rc::Rc<power::Snapshot>,
        item: &TimelineItemObject,
    ) {
        let imp = self.imp();
        let redact_changed = imp.power.adopt(power);
        self.refresh_bot_ban_action(item);
        self.refresh_mute_action(item);
        self.refresh_pin_action(item);
        self.refresh_delete_action(item);
        if redact_changed && item.poll().is_some() {
            self.build_poll(item);
        }
    }

    pub(crate) fn fire_reaction(&self, emoji: &str) {
        self.fire_on_item(|id| RowAction::ToggleReaction(id, emoji.to_owned()));
    }

    pub(crate) fn fire_edit(&self) {
        self.fire_on_item(|id| {
            let body = self
                .on_bound(TimelineItemObject::edit_text)
                .unwrap_or_else(|| self.imp().body.borrow().clone());
            RowAction::Edit(id, body)
        });
    }

    pub(crate) fn fire_redact(&self) {
        self.fire_on_item(|id| {
            let own = self
                .on_bound(TimelineItemObject::is_own)
                .unwrap_or_default();
            RowAction::Redact(id, own)
        });
    }

    pub(crate) fn fire_open_thread(&self) {
        self.fire_on_event(RowAction::OpenThread);
    }

    pub(crate) fn fire_reply(&self) {
        self.fire_on_event(RowAction::Reply);
    }

    /// A stuck request blocks the ones after it. The retry names that request rather than the queue.
    pub(crate) fn fire_retry_send(&self) {
        self.fire_on_item(RowAction::RetrySend);
    }

    pub(crate) fn fire_discard_send(&self) {
        self.fire_on_item(|id| {
            let text = self
                .on_bound(|item| {
                    // A sent message whose edit or deletion failed keeps its text.
                    item.typed_message()
                        .filter(|_| item.send_status() != crate::models::SendStatus::None)
                })
                .flatten()
                .and_then(crate::chat::composer_line);
            RowAction::DiscardSend(id, text)
        });
    }

    pub(crate) fn fire_retry_decryption(&self) {
        let session_id = self.imp().utd_session_id.borrow().clone();
        if !session_id.is_empty() {
            self.fire(RowAction::RetryDecryption(session_id));
        }
    }

    pub(crate) fn toggle_saved(&self) {
        let imp = self.imp();
        let (Some(event_id), Some(room)) =
            (imp.event_id.borrow().clone(), imp.room.borrow().clone())
        else {
            return;
        };
        let was_saved = crate::saved::is_saved(&event_id);
        let drops_oldest = crate::saved::would_drop_oldest(&event_id);
        let words = if !crate::saved::toggle(
            room.room_id().as_str(),
            &event_id,
            crate::support::time::now_ms(),
        ) {
            gettextrs::gettext("Saved messages aren't loaded yet. Try again in a moment")
        } else if was_saved {
            gettextrs::gettext("Removed from saved messages")
        } else if drops_oldest {
            gettextrs::gettext(
                "Message saved. The list was full, so the oldest saved message was removed",
            )
        } else {
            gettextrs::gettext(
                "Message saved. Find it in Saved Messages in the menu under your name in the buddy list",
            )
        };
        crate::support::widgets::toast_near(self, &words);
        self.sync_save_actions(true);
    }

    pub(in crate::chat) fn sync_save_actions(&self, sent: bool) {
        let saved = self
            .imp()
            .event_id
            .borrow()
            .as_deref()
            .is_some_and(crate::saved::is_saved);
        let (save, unsave) = save_offers(sent, saved);
        self.set_row_action("save", save);
        self.set_row_action("unsave", unsave);
    }

    pub(crate) fn fire_mark_unread(&self) {
        if let Some(event_id) = self.imp().event_id.borrow().clone() {
            self.fire(RowAction::MarkUnreadFrom(event_id));
        }
    }

    pub(crate) fn fire_pin(&self) {
        if !self.fire_on_event(RowAction::Pin) {
            return;
        }
        // The room state on this device changes with the next sync. The row offers Unpin now.
        self.set_row_action("pin", false);
        self.set_row_action("unpin", true);
    }

    /// A homeserver refusal shows in a toast.
    pub(crate) fn fire_unpin(&self) {
        let event_id = self.imp().event_id.borrow().clone();
        let room = self.imp().room.borrow().clone();
        let (Some(event_id), Some(room)) = (event_id, room) else {
            return;
        };
        let bound = self.bound_weak();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::unpin(&room, &event_id).await },
            move |row, result| row.finish_unpin(&bound, result),
        );
    }

    pub(in crate::chat) fn finish_unpin(
        &self,
        bound: &glib::WeakRef<TimelineItemObject>,
        result: Result<(), crate::domain::error_text::Failure>,
    ) {
        match result {
            // The room state on this device changes with the next sync, and the row offers Pin
            // from the answer. A row that shows another message by now keeps its own state.
            Ok(()) if !self.is_bound_to_weak(bound) => {}
            Ok(()) => {
                self.set_row_action("unpin", false);
                self.set_row_action("pin", true);
            }
            Err(error) => {
                tracing::warn!(%error, "homeserver refused to unpin message");
                crate::support::widgets::toast_near(
                    self,
                    &error.words().map_or_else(
                        || gettextrs::gettext("Couldn't unpin message. Try again later."),
                        |_| error.after(&gettextrs::gettext("Couldn't unpin message")),
                    ),
                );
            }
        }
    }

    pub(crate) fn fire_report(&self) {
        self.fire_on_event(RowAction::Report);
    }

    /// Rereads the ban-bot switch and pins on menu open, as they can change while the row shows.
    pub(in crate::chat) fn sync_bot_ban_action(&self) {
        let item = self.imp().bound_item.borrow().clone();
        if let Some(item) = item {
            self.refresh_bot_ban_action(&item);
            self.refresh_pin_action(&item);
            self.sync_mute_action(item);
        }
    }

    // Rereads power for the mute items, as levels change while the row shows. Reads are shared.
    fn sync_mute_action(&self, item: TimelineItemObject) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        crate::support::widgets::when_ready(
            self,
            power::moderation_power(&room),
            move |obj, power| {
                if !obj.is_bound_to(&item) {
                    return;
                }
                if let Some(power) = power {
                    obj.adopt_power(power, &item);
                } else {
                    obj.refresh_mute_action(&item);
                    obj.refresh_pin_action(&item);
                }
            },
        );
    }

    pub(crate) fn fire_mute_sender(&self, to: crate::matrix::power::UserLevel) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let Some((sender_id, name)) = self.on_bound(|item| (item.sender_id(), item.sender()))
        else {
            return;
        };
        let Ok(user_id) = matrix_sdk::ruma::OwnedUserId::try_from(sender_id) else {
            return;
        };
        let change = crate::matrix::power::Change::Person { user_id, to };
        crate::moderation::change_power(self, room, &name, change, |_| {});
    }

    pub(in crate::chat::row) fn sender_target(
        &self,
    ) -> Option<(matrix_sdk::Room, crate::moderation::Target)> {
        let room = self.imp().room.borrow().clone()?;
        let (sender_id, name) = self.on_bound(|item| (item.sender_id(), item.sender()))?;
        let user_id = matrix_sdk::ruma::OwnedUserId::try_from(sender_id).ok()?;
        Some((room, crate::moderation::Target { user_id, name }))
    }

    /// Sends `action` to the moderation bot for the sender, and the bot path checks, previews and
    /// asks.
    pub(crate) fn fire_bot(&self, action: crate::moderation::bot::BotAction) {
        if let Some((room, target)) = self.sender_target() {
            crate::moderation::bot::begin(self, &room, target, action);
        }
    }

    pub(crate) fn fire_list_ban(&self) {
        if let Some((room, target)) = self.sender_target() {
            crate::moderation::bot::list::add(self, &room, target);
        }
    }

    /// A quote is plain text in the draft, not a reply relation. An action reads `* name action`.
    pub(crate) fn fire_quote(&self) {
        let quote = self.on_bound(|item| (item.sender(), item.body(), item.is_emote()));
        if let Some((sender, body, action)) = quote {
            let (sender, body) = crate::chat::quote_source(&sender, &body, action);
            self.fire(RowAction::Quote(sender, body));
        }
    }

    pub(crate) fn fire_forward(&self) {
        self.fire_on_event(|event_id| {
            let picture = self
                .on_bound(TimelineItemObject::is_croppable_image)
                .unwrap_or_default();
            RowAction::Forward(event_id, picture)
        });
    }

    pub(crate) fn fire_show_info(&self) {
        if let Some(info) = self.on_bound(TimelineItemObject::debug_info) {
            self.fire(RowAction::ShowInfo(info));
        }
    }

    pub(crate) fn fire_edit_history(&self) {
        let event_id = self
            .on_bound(TimelineItemObject::event_id)
            .unwrap_or_default();
        if !event_id.is_empty() {
            self.fire(RowAction::EditHistory(event_id));
        }
    }

    pub(crate) fn fire_jump_to_reply(&self) {
        let target = self.imp().reply_to_id.borrow().clone();
        if !target.is_empty() {
            self.fire(RowAction::JumpToEvent(target));
        }
    }

    pub(crate) fn reveal_spoilers(&self) {
        let imp = self.imp();
        let Some(item) = imp.bound_item.borrow().clone() else {
            return;
        };
        let revealed = item.rendered_markup_revealed();
        let quoted = item.rendered_quote_revealed();
        if revealed.is_empty() && quoted.is_empty() {
            return;
        }
        imp.spoilers_revealed.set(true);
        if !revealed.is_empty() {
            self.write_body(&item, revealed, true, true, quoted.is_empty());
        }
        // A spoiler inside a quote is in the block, which holds its own markup.
        if !quoted.is_empty() {
            imp.quote_label.set_markup(&quoted);
        }
    }

    pub(crate) fn show_full_message(&self) {
        let Some(item) = self.imp().bound_item.borrow().clone() else {
            return;
        };
        item.show_full_message();
        self.refresh_content(&item);
    }

    /// An action copies as `* name action`.
    pub(crate) fn fire_copy_text(&self) {
        let imp = self.imp();
        let item = imp.bound_item.borrow().clone();
        let text = match item {
            Some(item) => item.copy_text().map(|text| item.with_action(&text)),
            None => Some(imp.body.borrow().clone()).filter(|body| !body.is_empty()),
        };
        if let Some(text) = text {
            self.clipboard().set_text(&text);
            crate::support::widgets::toast_near(self, &gettextrs::gettext("Text copied"));
        }
    }

    /// Copies a `matrix.to` permalink with the `via` servers from the SDK's routing.
    pub(crate) fn fire_copy_link(&self) {
        let imp = self.imp();
        let event_id = imp
            .event_id
            .borrow()
            .as_deref()
            .and_then(|id| matrix_sdk::ruma::EventId::parse(id).ok());
        let room = imp.room.borrow().clone();
        let (Some(event_id), Some(room)) = (event_id, room) else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { message_link(&room, event_id).await },
            |row, link| {
                row.clipboard().set_text(&link);
                crate::support::widgets::toast_near(row, &gettextrs::gettext("Link copied"));
            },
        );
    }

    pub(crate) fn fire_toggle_technical(&self) {
        if let Some(key) = self.on_bound(TimelineItemObject::unique_key).flatten() {
            self.fire(RowAction::ToggleRoomEvents(key));
        }
    }

    /// Rebuilds the seen-by avatars unless the receipts match, which keeps a loaded avatar.
    pub(crate) fn rebuild_receipts(&self, receipts: &[String]) {
        let generation = crate::identity::index::generation();
        let unchanged = self.imp().receipts.is_showing(receipts, generation);
        match receipt_refresh_plan(unchanged, self.has_pending_avatar()) {
            ReceiptPlan::Skip => return,
            ReceiptPlan::RetryPending => {
                self.retry_pending_avatars();
                return;
            }
            ReceiptPlan::Rebuild => {}
        }
        self.imp().receipts.record(receipts, generation);
        let row = &self.imp().receipts_box;
        crate::support::widgets::empty_box(row);
        let own = self.imp().own_user_id.borrow();
        let readers: Vec<String> = receipts
            .iter()
            .filter(|id| id.as_str() != *own)
            .cloned()
            .collect();
        let room = self.imp().room.borrow().clone();
        // One avatar per linked identity, not per account.
        let room_id = room
            .as_ref()
            .map(|room| room.room_id().to_string())
            .unwrap_or_default();
        let people = crate::identity::group_by_identity(&readers, |user_id| {
            crate::identity::index::resolve(&room_id, user_id).0
        });
        let slots = self.imp().receipts.slots.get();
        let (avatars, overflow) = receipt_display(people.len(), slots);
        for person in people.iter().take(avatars) {
            let user_id = &person[0];
            let local = super::local_part(user_id);
            let avatar = adw::Avatar::new(
                crate::appearance::zoomed(
                    crate::appearance::metrics().avatar_receipt,
                    self.imp().avatar_zoom.get(),
                ),
                Some(local),
                true,
            );
            avatar.add_css_class("receipt-avatar");
            // The tooltip lists the user's IDs, one per line, and a retry reads the ID from it.
            avatar.set_tooltip_text(Some(&person.join("\n")));
            if let Some(room) = room.clone() {
                let user_id = user_id.clone();
                crate::support::widgets::make_activatable(
                    &avatar,
                    &profile_label(&user_id),
                    weak!(avatar, move || {
                        crate::new_conversation::present_profile(
                            &avatar,
                            &room.client(),
                            &user_id,
                            Some(room.clone()),
                        );
                    }),
                );
            }
            // After the role: GTK refuses a role change once a rooted parent has realized the
            // accessible context.
            row.append(&avatar);
            if let (Some(room), Ok(uid)) = (
                room.clone(),
                matrix_sdk::ruma::UserId::parse(user_id.as_str()),
            ) {
                start_receipt_avatar(&avatar, room, uid);
            }
        }
        if let Some(extra) = overflow {
            let avatar_size = crate::appearance::zoomed(
                crate::appearance::metrics().avatar_receipt,
                self.imp().avatar_zoom.get(),
            );
            let more = gtk::MenuButton::builder()
                .label(format!("+{extra}"))
                .build();
            more.set_size_request(avatar_size, avatar_size);
            more.set_css_classes(&["flat", "receipt-overflow"]);
            crate::support::widgets::name_control(&more, &ngettext_readers(extra));
            let rest: Vec<Vec<String>> = people.iter().skip(avatars).cloned().collect();
            let row_avatar_size = crate::appearance::zoomed(24, self.imp().avatar_zoom.get());
            more.set_create_popup_func(move |button| {
                button.set_popover(Some(&readers_popover(
                    &rest,
                    room.as_ref(),
                    row_avatar_size,
                )));
            });
            row.append(&more);
        }
    }

    // An avatar is pending when it has no image, no loop in flight and isn't settled.
    fn has_pending_avatar(&self) -> bool {
        receipt_avatars(&self.imp().receipts_box).any(|avatar| avatar_is_pending(&avatar))
    }

    // Retries avatars still on initials and keeps the rest, as a full rebuild would refetch
    // images.
    fn retry_pending_avatars(&self) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        for avatar in receipt_avatars(&self.imp().receipts_box) {
            if !avatar_is_pending(&avatar) {
                continue;
            }
            let Some(id) = avatar.tooltip_text() else {
                continue;
            };
            let Some(first) = id.lines().next() else {
                continue;
            };
            if let Ok(uid) = matrix_sdk::ruma::UserId::parse(first) {
                start_receipt_avatar(&avatar, room.clone(), uid);
            }
        }
    }
}

fn receipt_avatars(row: &gtk::Box) -> impl Iterator<Item = adw::Avatar> {
    let mut next = row.first_child();
    std::iter::from_fn(move || {
        while let Some(child) = next.clone() {
            next = child.next_sibling();
            if let Ok(avatar) = child.downcast::<adw::Avatar>() {
                return Some(avatar);
            }
        }
        None
    })
}

fn avatar_is_pending(avatar: &adw::Avatar) -> bool {
    avatar.custom_image().is_none()
        && !avatar.has_css_class(AVATAR_BUSY)
        && !avatar.has_css_class(AVATAR_SETTLED)
}

const AVATAR_BUSY: &str = "receipt-avatar-busy";

// Set when the avatar spent its rounds or the reader has none, so a refresh won't ask again.
const AVATAR_SETTLED: &str = "receipt-avatar-settled";

fn start_receipt_avatar(
    avatar: &adw::Avatar,
    room: matrix_sdk::Room,
    uid: matrix_sdk::ruma::OwnedUserId,
) {
    avatar.add_css_class(AVATAR_BUSY);
    // Plain `WeakRef`, upgraded each round, as an async `#[weak]` would hold the avatar for the
    // loop.
    glib::spawn_future_local(load_receipt_avatar(avatar.downgrade(), room, uid));
}

// Loads a reader's avatar, waiting for an origin server that defers. A deferral is not a missing
// avatar, and one refusal must not leave initials. `weak` upgrades each round, which lets a
// recycled row end the loop.
async fn load_receipt_avatar(
    weak: glib::WeakRef<adw::Avatar>,
    room: matrix_sdk::Room,
    uid: matrix_sdk::ruma::OwnedUserId,
) {
    const MAX_ROUNDS: u8 = 8;

    for _ in 0..MAX_ROUNDS {
        let (room, uid) = (room.clone(), uid.clone());
        let outcome = crate::support::runtime::spawn_tokio(async move {
            crate::models::member_avatar_synced_outcome(&room, &uid).await
        })
        .await
        .unwrap_or(crate::models::ImageFetch::Failed);
        // Upgrade before the next await. A row rebuilt during the fetch has nothing to paint.
        if weak.upgrade().is_none() {
            return;
        }
        match outcome {
            crate::models::ImageFetch::Loaded(bytes) => {
                let paintable = crate::models::decode_avatar(bytes).await;
                if let (Some(avatar), Some(paintable)) = (weak.upgrade(), paintable) {
                    avatar.set_custom_image(Some(&paintable));
                }
                settle_avatar(&weak);
                return;
            }
            crate::models::ImageFetch::Deferred(deferral) => {
                glib::timeout_future(deferral.retry_after).await;
            }
            crate::models::ImageFetch::Failed => {
                settle_avatar(&weak);
                return;
            }
        }
    }
    settle_avatar(&weak);
}

fn settle_avatar(weak: &glib::WeakRef<adw::Avatar>) {
    if let Some(avatar) = weak.upgrade() {
        avatar.remove_css_class(AVATAR_BUSY);
        avatar.add_css_class(AVATAR_SETTLED);
    }
}

pub(crate) fn reaction_label(emoji: &str) -> String {
    let name = emojis::get(emoji).map_or(emoji, emojis::Emoji::name);
    gettextrs::gettext("React with {emoji}").replace("{emoji}", name)
}

pub(super) fn profile_label(user_id: &str) -> String {
    gettextrs::gettext("Open {user}'s profile")
        .replace("{user}", crate::support::chars::prefix(user_id, 255))
}

fn ngettext_readers(count: usize) -> String {
    gettextrs::ngettext(
        "{count} more person read up to here",
        "{count} more people read up to here",
        u32::try_from(count).unwrap_or(u32::MAX),
    )
    .replace("{count}", &count.to_string())
}

/// `via` servers follow the spec's routing rules. With no route the link names no server.
pub(crate) async fn message_link(
    room: &matrix_sdk::Room,
    event_id: matrix_sdk::ruma::OwnedEventId,
) -> String {
    match room.matrix_to_event_permalink(event_id.clone()).await {
        Ok(link) => link.to_string(),
        Err(error) => {
            tracing::warn!(%error, "no route to room; link has no server");
            room.room_id().matrix_to_event_uri(event_id).to_string()
        }
    }
}

#[cfg(test)]
mod link_tests {
    use matrix_sdk::ruma::{event_id, room_id, user_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, JoinedRoomBuilder};

    #[async_test]
    async fn test_message_link_carries_room_servers() {
        let room_id = room_id!("!room:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let f = EventFactory::new().room(room_id);
        let room = server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(room_id)
                    .add_state_event(f.member(user_id!("@a:one.example")))
                    .add_state_event(f.member(user_id!("@b:two.example")))
                    .add_state_event(f.member(user_id!("@c:two.example"))),
            )
            .await;

        let link = super::message_link(&room, event_id!("$message").to_owned()).await;

        assert!(
            link.starts_with("https://matrix.to/#/!room:localhost/$message"),
            "{link}"
        );
        assert!(link.contains("via=two.example"), "{link}");
        assert!(link.contains("via=one.example"), "{link}");
    }
}

fn save_offers(sent: bool, saved: bool) -> (bool, bool) {
    (sent && !saved, sent && saved)
}

#[cfg(test)]
mod save_tests {
    #[test]
    fn saved_message_offers_remove() {
        assert_eq!(super::save_offers(true, false), (true, false));
        assert_eq!(super::save_offers(true, true), (false, true));
        assert_eq!(super::save_offers(false, true), (false, false));
        assert_eq!(super::save_offers(false, false), (false, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unbound_row_ignores_late_reply() {
        skip_without_gtk!();
        let row = ChatRow::default();
        let item: TimelineItemObject = glib::Object::new();
        row.imp().bound_item.replace(Some(item.clone()));
        assert!(row.is_bound_to(&item));
        row.imp()
            .link_video_url
            .replace("https://v.example/a.mp4".to_owned());
        row.unbind_item(&item);
        assert!(!row.is_bound_to(&item));
        assert!(row.imp().link_video_url.borrow().is_empty());
    }

    #[test]
    fn quick_reactions_carry_emoji_class() {
        skip_without_gtk!();
        let row = ChatRow::default();
        let buttons = row.reaction_buttons(|| {});
        let mut child = buttons.first_child();
        let mut sized = 0;
        while let Some(widget) = child {
            if widget.has_css_class("quick-reaction") {
                sized += 1;
            }
            child = widget.next_sibling();
        }
        assert_eq!(sized, crate::chat::QUICK_REACTIONS.len());
    }
}
