//! Composer text, drafts, send/edit/reply and formatting, plus the per-message actions
//! routed from a `ChatRow` (redact, report, forward, thread).

use super::*;
use crate::matrix::ReplyBody;

pub(in crate::chat) mod avatars;
pub(in crate::chat) mod field;
pub(in crate::chat) mod row;
mod state;
pub(crate) use state::ComposerState;

impl super::ChatView {
    pub(super) fn composer_text(&self) -> String {
        let buffer = self.imp().message_entry.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .to_string()
    }

    pub(super) fn set_composer_text(&self, text: &str) {
        self.imp().message_entry.buffer().set_text(text);
    }

    pub(super) fn draft_key(&self) -> Option<String> {
        let room_id = self.imp().room.borrow().as_ref().map(RoomObject::room_id)?;
        let root = self
            .imp()
            .thread_root
            .borrow()
            .as_ref()
            .map(ToString::to_string);
        Some(drafts::key(&room_id, root.as_deref()))
    }

    /// Saves the room's draft, or the thread's in a thread. Clearing on send removes the draft
    /// through here. Skipped during an edit, whose text is the old message.
    pub(super) fn save_draft(&self) {
        self.save_draft_with(&self.composer_text(), drafts::set_and_share);
    }

    /// [`Self::save_draft`] for a keystroke. The caller already read `text`.
    pub(super) fn save_typed_draft(&self, text: &str) {
        self.save_draft_with(text, drafts::set_while_typing);
    }

    fn save_draft_with(&self, text: &str, store: fn(&str, &str) -> bool) {
        // Skip restores. Saving one would overwrite the draft it shows.
        if !self.imp().composer.saves_draft_now() {
            return;
        }
        if let Some(key) = self.draft_key() {
            store(&key, text);
        }
    }

    /// Shows the draft another view saved. A later save here then can't overwrite it with older text.
    pub(super) fn mirror_draft(&self) {
        let composer = &self.imp().composer;
        if !composer.save_drafts.get() {
            return;
        }
        if let Some(key) = self.draft_key() {
            self.show_saved_draft(&key);
        }
    }

    /// While editing, the field holds the old message and the draft waits until the edit ends.
    pub(super) fn show_saved_draft(&self, key: &str) {
        let draft = drafts::get(key);
        if self.imp().composer.park_under_edit(draft.clone()) {
            return;
        }
        if draft != self.composer_text() {
            self.restore_draft(&draft);
        }
    }

    /// Covers a draft that loaded after the room opened and fills only an empty composer.
    pub(super) fn take_loaded_draft(&self) {
        if !self.imp().composer.save_drafts.get() || !self.composer_text().is_empty() {
            return;
        }
        let Some(key) = self.draft_key() else {
            return;
        };
        let draft = drafts::get(&key);
        if !draft.is_empty() {
            self.restore_draft(&draft);
        }
    }

    pub(super) fn restore_draft(&self, text: &str) {
        self.imp().composer.restoring_draft.set(true);
        self.set_composer_text(text);
        self.imp().composer.restoring_draft.set(false);
    }

    /// [`Self::restore_draft`] for an opened conversation. Also brings back a voice message kept
    /// by an expiry, but an edit or a text-only restore brings none back.
    pub(super) fn restore_opened_draft(&self, text: &str) {
        self.restore_draft(text);
        self.restore_kept_recording_soon();
    }

    pub(super) fn send_message(&self) {
        // Clone so no `RefCell` borrow is held while `cancel_compose()` borrows it mutably.
        let editing = self.imp().composer.editing.borrow().clone();
        let raw = self.composer_text();
        let Some(outcome) = compose_outcome(editing, &raw) else {
            return;
        };
        let body = match outcome {
            ComposeOutcome::Edit(..) if !self.timeline_open() => {
                self.toast_not_open();
                return;
            }
            ComposeOutcome::Edit(id, body) => {
                // An edit with no change would only add the edited mark.
                if self.edit_has_changes() {
                    self.send_command(TimelineCommand::Edit(id, body));
                }
                self.cancel_compose();
                return;
            }
            ComposeOutcome::Send(body) => body,
        };
        // `s/old/new` and `+:emoji:` act on the last message, with no reply.
        if self.imp().composer.replying.borrow().is_none() {
            if let Some(quick) = super::quick::quick_action(&body) {
                if self.run_quick(quick, &body) {
                    self.set_composer_text("");
                }
                return;
            }
        }
        let message = match parse_slash(&body) {
            Some(SlashResult::Emote(text)) => ReplyBody::Emote(text),
            Some(SlashResult::Text(text)) => ReplyBody::Markdown(text),
            Some(SlashResult::Plain(text)) => ReplyBody::Plain(text),
            Some(SlashResult::Html { plain, html }) => ReplyBody::Html {
                plain,
                html,
                emote: slash::sends_an_action(&body),
            },
            Some(SlashResult::Usage(usage)) => {
                self.imp()
                    .toasts
                    .add_toast(crate::support::widgets::plain_toast(usage));
                return; // leave the composer text intact for correction
            }
            Some(SlashResult::Action(action)) => {
                self.execute_slash_action(action);
                self.set_composer_text("");
                return;
            }
            None => {
                // Don't send an unknown command, as the room would show "/call" as plain text.
                if let Some(name) = slash::unknown_command(&body) {
                    let message = slash::unknown_command_message(name);
                    self.imp()
                        .toasts
                        .add_toast(crate::support::widgets::plain_toast(&message));
                    return;
                }
                ReplyBody::Markdown(body)
            }
        };
        if !self.timeline_open() {
            self.toast_not_open();
            return;
        }
        let mention = self.imp().reply_mention_toggle.is_active();
        let reply = self.take_reply();
        self.send_command(super::reply::message_command(message, reply, mention));
        self.set_composer_text("");
        after_send();
        self.stop_walk();
        self.scroll_to_bottom();
    }

    pub(super) fn handle_row_action(&self, action: RowAction) {
        match action {
            RowAction::ToggleReaction(id, key) => {
                self.send_command(TimelineCommand::ToggleReaction(id, key));
            }
            RowAction::PickExpression(id, anchor) => {
                self.present_expression_picker(&anchor, id);
            }
            RowAction::Edit(id, body) => {
                self.after_leaving_edit(move |view| view.enter_edit(id.clone(), &body));
            }
            RowAction::Reply(event_id) => self.enter_reply_by_id(&event_id),
            RowAction::Redact(id, own) => self.confirm_redact(id, own),
            RowAction::OpenThread(root) => self.request_open_thread(&root),
            RowAction::RetryDecryption(session_id) => {
                self.send_command(TimelineCommand::RetryDecryption(vec![session_id]));
            }
            RowAction::RetrySend(id) => self.send_command(TimelineCommand::RetrySend(id)),
            RowAction::DiscardSend(id, text) => self.discard_send(id, text.as_deref()),
            RowAction::ToggleRoomEvents(leader) => self.toggle_room_events(&leader),
            RowAction::Vote(poll_id, answers, stable) => {
                self.send_command(TimelineCommand::SendPollResponse {
                    poll_id,
                    answers,
                    stable,
                });
            }
            RowAction::EndPoll(poll_id, stable) => self.confirm_end_poll(poll_id, stable),
            RowAction::Pin(event_id) => self.send_command(TimelineCommand::Pin(event_id)),
            RowAction::MarkUnreadFrom(event_id) => {
                // Unread markers apply to the main timeline only.
                if self.imp().thread_root.borrow().is_some() {
                    self.toast(&gettextrs::gettext(
                        "Mark Unread isn't available in threads",
                    ));
                    return;
                }
                // Hold back the read receipt for this open, or it would clear the mark. The next
                // open reads the room again.
                self.imp().read.hold_receipts.set(true);
                self.imp().read.drop_receipt();
                self.send_command(TimelineCommand::MarkUnreadFrom(event_id));
            }
            RowAction::Report(event_id) => self.confirm_report(event_id),
            RowAction::Forward(event_id, picture) => self.pick_forward_target(&event_id, picture),
            RowAction::Quote(sender, body) => self.insert_quote(&sender, &body),
            RowAction::JumpToEvent(event_id) => {
                // Jumping to a quote moves the view and makes any earlier open stale.
                crate::support::generation::start_open();
                self.open_at_message(&event_id);
            }
            // The list's `upper` change already keeps the view at the bottom when needed.
            RowAction::MediaLoaded => {}
            RowAction::ShowInfo(info) => self.show_message_info(&info),
            RowAction::EditHistory(event_id) => {
                if let Some(commands) = self.imp().command.borrow().as_ref() {
                    crate::chat::edit_history::present_edit_history(self, commands, &event_id);
                }
            }
            RowAction::OpenEarlierRoom(room) => {
                crate::dialogs::earlier_room::follow(self.upcast_ref(), room, |_| {});
            }
        }
    }

    fn show_message_info(&self, info: &str) {
        let view = gtk::TextView::builder()
            .editable(false)
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(12)
            .right_margin(12)
            .top_margin(12)
            .bottom_margin(12)
            .build();
        view.buffer().set_text(info);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .min_content_height(360)
            .build();
        let dialog = adw::Dialog::builder()
            .title(gettextrs::gettext("View Source"))
            .content_width(crate::support::dialog::FORM_WIDTH)
            .content_height(560)
            .build();
        crate::support::dialog::close_on_ctrl_w(&dialog);
        let copy = gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .build();
        crate::support::widgets::name_control(&copy, &gettextrs::gettext("Copy"));
        copy.add_css_class("flat");
        let info_owned = info.to_owned();
        copy.connect_clicked(move |button| {
            button.clipboard().set_text(&info_owned);
        });
        let header = adw::HeaderBar::new();
        header.pack_end(&copy);
        let toolbar = adw::ToolbarView::builder().content(&scroller).build();
        toolbar.add_top_bar(&header);
        dialog.set_child(Some(&toolbar));
        dialog.present(Some(self));
    }

    fn enter_reply_by_id(&self, event_id: &str) {
        if let Ok(id) = OwnedEventId::try_from(event_id) {
            self.enter_reply(id);
        } else {
            tracing::warn!(event = %crate::logging::scoped(event_id), "invalid reply target event id");
        }
    }

    pub(super) fn request_open_thread(&self, root_event_id: &str) {
        let Ok(root_id) = OwnedEventId::try_from(root_event_id) else {
            tracing::warn!(
                root = %crate::logging::scoped(root_event_id),
                "invalid thread root event id"
            );
            return;
        };
        if let Some(handler) = self.imp().on_open_thread.borrow().as_ref() {
            handler(root_id);
        }
    }

    fn toggle_room_events(&self, leader: &str) {
        if self.imp().show_technical.get() {
            self.set_technical(false);
        } else {
            // The leader row can belong to the earlier room, so a timeline without it ignores the
            // key.
            let imp = self.imp();
            for log in [imp.earlier.log.get(), imp.log.get()].into_iter().flatten() {
                log.toggle_run(leader);
            }
            self.after_log_updated(crate::models::BatchShape::full());
        }
    }

    /// Only stores the setting, and the settings-changed handler updates this view.
    pub(super) fn set_technical(&self, show: bool) {
        if let Some(room) = self.imp().room.borrow().as_ref() {
            crate::settings::set_room_events_open(&room.room_id(), show);
        }
    }

    fn enter_edit(&self, id: TimelineEventItemId, body: &str) {
        let imp = self.imp();
        self.drop_reply();
        imp.composer.begin_edit(id, &self.composer_text(), body);
        self.show_edit_banner();
        self.name_send_button();
        // Goes through the restore path, so opening an edit sends no typing notice.
        self.restore_draft(body);
        let buffer = imp.message_entry.buffer();
        buffer.place_cursor(&buffer.end_iter());
        imp.message_entry.grab_focus();
        imp.editing_banner.set_reveal_child(true);
    }

    pub(super) fn in_compose_context(&self) -> bool {
        self.imp().composer.in_context()
    }

    pub(super) fn apply_spellcheck_setting(&self) {
        if let Some(adapter) = self.imp().composer.spell_adapter.borrow().as_ref() {
            adapter.set_enabled(crate::settings::SPELLCHECK_ENABLED.get());
        }
    }

    pub(super) fn composer_is_empty(&self) -> bool {
        let buffer = self.imp().message_entry.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), true)
            .trim()
            .is_empty()
    }

    pub(super) fn edit_last_own_message(&self) -> bool {
        let Some(filtered) = self.imp().filtered.get() else {
            return false;
        };
        for i in (0..filtered.n_items()).rev() {
            let Some(item) = filtered.item(i).and_downcast::<TimelineItemObject>() else {
                continue;
            };
            if item.kind() == ItemKind::Message && item.can_edit() {
                if let Some(id) = item.identifier() {
                    self.enter_edit(id, &item.edit_text());
                    return true;
                }
            }
        }
        false
    }

    /// Leaving an edit restores the previous text, but leaving a reply keeps the typed text.
    pub(super) fn cancel_compose(&self) {
        self.end_edit();
        self.drop_reply();
        self.imp().editing_banner.set_reveal_child(false);
    }

    pub(super) fn end_edit(&self) {
        if let Some(text) = self.imp().composer.finish_edit() {
            self.name_send_button();
            self.restore_draft(&text);
            // The restore sends no typing notice, so the stop-typing notice for the edit goes
            // here.
            if crate::settings::sends_typing_notices() {
                self.send_command(TimelineCommand::Typing(false));
            }
        }
    }

    fn name_send_button(&self) {
        let words = if self.imp().composer.is_editing() {
            gettextrs::gettext("Save")
        } else {
            gettextrs::gettext("Send")
        };
        crate::support::widgets::name_control(&*self.imp().send_button, &words);
    }

    /// Saves a changed edit as the conversation's draft. On return it's a plain draft, not an edit.
    pub(super) fn keep_edit_as_draft(&self) {
        let composer = &self.imp().composer;
        if !composer.save_drafts.get() {
            return;
        }
        let Some(text) = composer.draft_after_leaving_edit(&self.composer_text()) else {
            return;
        };
        if let Some(key) = self.draft_key() {
            drafts::set_and_share(&key, &text);
        }
    }

    /// Drops the edit and reply but keeps the text, which is then the next conversation's draft.
    pub(super) fn leave_compose(&self) {
        let imp = self.imp();
        self.keep_edit_as_draft();
        imp.composer.leave_edit();
        self.name_send_button();
        self.drop_reply();
        imp.editing_banner.set_reveal_child(false);
    }

    pub(super) fn edit_has_changes(&self) -> bool {
        self.imp().composer.edit_changed(&self.composer_text())
    }

    /// Runs `then` now, or after a confirmation if it would discard a changed edit. A room change
    /// dismisses the question, so `then` never acts on another room.
    pub(super) fn after_leaving_edit(&self, then: impl Fn(&Self) + 'static) {
        if !self.edit_has_changes() {
            then(self);
            return;
        }
        let stamp = self.imp().compose_generation.current();
        crate::support::widgets::confirm(
            self,
            &gettextrs::gettext("Discard Changes?"),
            &gettextrs::gettext("Your edits to this message will be discarded."),
            &gettextrs::gettext("Discard"),
            weak!(self as view, move || {
                if view.imp().compose_generation.is_current(stamp) {
                    then(&view);
                }
            }),
        );
    }

    // Restores the discarded text to the field if it's free, and otherwise asks first.
    fn discard_send(&self, id: TimelineEventItemId, text: Option<&str>) {
        // An active reply would send the restored text as a reply to another message.
        let field_free = self.imp().composer.field_free(&self.composer_text());
        match discard_route(text.is_some(), field_free) {
            DiscardRoute::Plain => self.send_command(TimelineCommand::DiscardSend(id)),
            DiscardRoute::GiveBack => {
                self.send_command(TimelineCommand::DiscardSend(id));
                // Restoring saves nothing and sends no typing notice. Save the draft afterwards.
                self.restore_draft(text.unwrap_or_default());
                self.save_draft();
                self.imp().message_entry.grab_focus();
            }
            DiscardRoute::Ask => {
                let stamp = self.imp().compose_generation.current();
                crate::support::widgets::confirm(
                    self,
                    &gettextrs::gettext("Delete Unsent Message?"),
                    &gettextrs::gettext("The message text will be lost."),
                    &gettextrs::gettext("Delete"),
                    weak!(self as view, move || {
                        if view.imp().compose_generation.is_current(stamp) {
                            view.send_command(TimelineCommand::DiscardSend(id.clone()));
                        }
                    }),
                );
            }
        }
    }

    // Another user's message reads as a moderator redaction, and the reason goes to the homeserver.
    fn confirm_redact(&self, id: TimelineEventItemId, own: bool) {
        let body = redact_wording(own);
        let reason = gtk::Entry::builder()
            .placeholder_text(gettextrs::gettext("Reason (optional)"))
            .input_hints(crate::support::widgets::PROSE)
            .build();
        let dialog = crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Delete This Message?"),
            &body,
            &gettextrs::gettext("Delete"),
            adw::ResponseAppearance::Destructive,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[strong]
                reason,
                move || {
                    let text = reason.text().trim().to_owned();
                    view.send_command(TimelineCommand::Redact {
                        id: id.clone(),
                        reason: (!text.is_empty()).then_some(text),
                    });
                }
            ),
        );
        dialog.set_extra_child(Some(&reason));
        dialog.present(Some(self));
    }

    fn confirm_end_poll(&self, poll_id: String, stable: bool) {
        crate::support::widgets::confirm(
            self,
            &gettextrs::gettext("End This Poll?"),
            &gettextrs::gettext("No more votes can be cast once the poll ends."),
            &gettextrs::gettext("End"),
            weak!(self as view, move || {
                view.send_command(TimelineCommand::EndPoll {
                    poll_id: poll_id.clone(),
                    stable,
                });
            }),
        );
    }

    fn confirm_report(&self, event_id: String) {
        let room = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::display_name)
            .unwrap_or_default();
        let view = self.downgrade();
        let send = Box::new(move |reason: Option<String>| {
            if let Some(view) = view.upgrade() {
                view.send_command(TimelineCommand::Report {
                    event_id: event_id.clone(),
                    reason,
                });
            }
        });
        crate::moderation::report::report(
            self,
            crate::moderation::report::Target::Message { send },
            &room,
        );
    }

    fn pick_forward_target(&self, event_id: &str, picture: bool) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        crate::dialogs::forward_message::present(
            self,
            room.client(),
            room.room_id().to_string(),
            event_id.to_owned(),
            picture,
        );
    }

    pub(crate) fn focus_composer(&self) {
        self.imp().message_entry.grab_focus();
    }

    pub(crate) fn focus_composer_when_ready(&self) {
        let imp = self.imp();
        let now = imp.message_entry.is_mapped() && imp.message_entry.grab_focus();
        imp.composer.focus_on_show.set(!now);
    }

    pub(super) fn insert_into_composer(&self, text: &str) {
        let buffer = self.imp().message_entry.buffer();
        buffer.delete_selection(false, true);
        buffer.insert_at_cursor(text);
        self.imp().message_entry.grab_focus();
    }

    fn selection_range(&self) -> (usize, usize) {
        let buffer = self.imp().message_entry.buffer();
        let (start, end) = buffer.selection_bounds().map_or_else(
            || {
                let caret = buffer.cursor_position();
                (caret, caret)
            },
            |(s, e)| (s.offset(), e.offset()),
        );
        (
            usize::try_from(start).unwrap_or(0),
            usize::try_from(end).unwrap_or(0),
        )
    }

    fn apply_edit(&self, new_text: &str, cursor: usize) {
        let buffer = self.imp().message_entry.buffer();
        buffer.set_text(new_text);
        buffer.place_cursor(&buffer.iter_at_offset(i32::try_from(cursor).unwrap_or(-1)));
        self.imp().message_entry.grab_focus();
    }

    pub(super) fn apply_formatting(&self, prefix: &str, suffix: &str) {
        let (start, end) = self.selection_range();
        let (new_text, cursor) = wrap_selection(&self.composer_text(), start, end, prefix, suffix);
        self.apply_edit(&new_text, cursor);
    }

    /// Wraps the selection in `<font color>`, as Markdown has no color.
    pub(super) fn build_color_popover(&self) -> gtk::Popover {
        let grid = gtk::FlowBox::builder()
            .max_children_per_line(4)
            .min_children_per_line(4)
            .selection_mode(gtk::SelectionMode::None)
            .row_spacing(4)
            .column_spacing(4)
            .build();
        let names = super::text_color_names();
        for (index, hex) in super::TEXT_COLORS.iter().enumerate() {
            let swatch = gtk::Button::builder()
                .width_request(28)
                // The smallest target WCAG 2.5.8 permits.
                .height_request(24)
                .css_classes(["color-swatch", super::TEXT_COLOR_CLASSES[index]])
                .build();
            crate::support::widgets::name_control(&swatch, &names[index]);
            swatch.update_property(&[gtk::accessible::Property::Label(&names[index])]);
            swatch.connect_clicked(weak!(self as view, move |button| {
                view.apply_formatting(&format!("<font color=\"{hex}\">"), "</font>");
                Self::close_containing_popover(button);
            }));
            grid.insert(&swatch, -1);
        }
        gtk::Popover::builder().child(&grid).build()
    }

    pub(super) fn apply_code(&self) {
        let (start, end) = self.selection_range();
        let (new_text, cursor) = wrap_code(&self.composer_text(), start, end);
        self.apply_edit(&new_text, cursor);
    }

    pub(super) fn apply_quote(&self) {
        let (start, end) = self.selection_range();
        let (new_text, cursor) = quote_lines(&self.composer_text(), start, end);
        self.apply_edit(&new_text, cursor);
    }

    pub(crate) fn insert_quote(&self, sender: &str, body: &str) {
        let text = super::helpers::quote_into(&self.composer_text(), sender, body);
        let cursor = text.chars().count();
        self.apply_edit(&text, cursor);
    }

    /// Appends the mention pill, with a space before it where one is missing.
    pub(crate) fn insert_mention(&self, name: &str, user_id: &str) {
        let link = super::helpers::mention_link("", name, user_id);
        let text = super::helpers::with_mention(&self.composer_text(), &link);
        let cursor = text.chars().count();
        self.apply_edit(&text, cursor);
    }

    pub(crate) fn set_encrypted(&self, encrypted: Option<bool>) {
        self.imp()
            .composer_placeholder
            .set_label(&composer_prompt(encrypted));
    }

    pub(super) fn apply_formatting_shortcut(&self, format: super::helpers::Formatting) {
        use super::helpers::Formatting;
        match format {
            Formatting::Wrap(prefix, suffix) => self.apply_formatting(prefix, suffix),
            Formatting::Code => self.apply_code(),
            Formatting::Quote => self.apply_quote(),
        }
    }
}

/// Plays the sent-message sound if enabled and ticks the first-steps card.
pub(super) fn after_send() {
    if crate::settings::SENT_SOUND.get() {
        crate::shell::sound::play(crate::shell::sound::Event::MessageSent);
    }
    crate::onboarding::checklist_card::record(crate::onboarding::checklist::Item::Message);
}

/// Only a known plain room says it isn't encrypted, and an unknown state makes no claim.
pub(super) fn composer_prompt(encrypted: Option<bool>) -> String {
    match encrypted {
        Some(true) => gettextrs::gettext("Write an encrypted message…"),
        Some(false) => gettextrs::gettext("Write a message (not encrypted)…"),
        None => gettextrs::gettext("Write a message…"),
    }
}

/// Redaction removes one message, so the wording claims no wider scope.
pub(super) fn redact_wording(own: bool) -> String {
    if own {
        gettextrs::gettext("This deletes the message for everyone in the room.")
    } else {
        gettextrs::gettext("This deletes another person's message for everyone in the room.")
    }
}

#[derive(Debug, PartialEq, Eq)]
enum DiscardRoute {
    // No text to keep, such as an attachment.
    Plain,
    // Restore the text to the empty message field.
    GiveBack,
    // Field has text, or an edit or reply is active, so ask before discarding.
    Ask,
}

/// Text that starts with a slash is escaped so it doesn't run as a command.
pub(crate) fn composer_line(message: crate::models::TypedMessage) -> Option<String> {
    use crate::models::TypedMessage;
    let line = match message {
        TypedMessage::Text(text) if text.starts_with('/') => format!("/{text}"),
        TypedMessage::Text(text) => text,
        TypedMessage::Emote(text) => format!("/me {text}"),
    };
    (!line.trim().is_empty()).then_some(line)
}

fn discard_route(has_text: bool, field_free: bool) -> DiscardRoute {
    match (has_text, field_free) {
        (false, _) => DiscardRoute::Plain,
        (true, true) => DiscardRoute::GiveBack,
        (true, false) => DiscardRoute::Ask,
    }
}

#[cfg(test)]
mod discard_tests {
    use super::{composer_line, discard_route, DiscardRoute};
    use crate::models::TypedMessage;

    #[test]
    fn restored_message_resends_same_kind() {
        assert_eq!(
            composer_line(TypedMessage::Text("hi".into())).as_deref(),
            Some("hi")
        );
        assert_eq!(
            composer_line(TypedMessage::Emote("waves".into())).as_deref(),
            Some("/me waves")
        );
        assert_eq!(
            composer_line(TypedMessage::Text("/me waves".into())).as_deref(),
            Some("//me waves")
        );
        assert_eq!(composer_line(TypedMessage::Text("  ".into())), None);
    }

    #[test]
    fn discard_route_by_text_and_field() {
        assert_eq!(discard_route(false, true), DiscardRoute::Plain);
        assert_eq!(discard_route(false, false), DiscardRoute::Plain);
        assert_eq!(discard_route(true, true), DiscardRoute::GiveBack);
        assert_eq!(discard_route(true, false), DiscardRoute::Ask);
    }
}
