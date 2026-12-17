//! Refresh of a bound [`ChatRow`] after its item revises, for what bindings can't express.

use super::*;
use crate::support::widgets::SetClass;

pub(super) fn time_tooltip(item: &TimelineItemObject, age: &str) -> Option<String> {
    (item.kind() == ItemKind::Message)
        .then(|| {
            crate::support::time::time_with_age(
                &crate::support::time::format_full(item.timestamp_ms()),
                age,
            )
        })
        .flatten()
}

impl ChatRow {
    // Shows date, time and age. Rows are recycled, so every branch sets it.
    fn refresh_time_tooltip(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let tip = time_tooltip(item, &item.relative_age());
        imp.timestamp_label.set_tooltip_text(tip.as_deref());
        imp.gutter_time.set_tooltip_text(tip.as_deref());
        let edited_tip = (item.edited() && item.edited_ms() > 0)
            .then(|| crate::support::time::format_full(item.edited_ms()))
            .filter(|full| !full.is_empty())
            .map(|full| format!("{} {full}", gettextrs::gettext("Edited")));
        imp.edited_label.set_tooltip_text(edited_tip.as_deref());
    }

    // Only for a user with several accounts. The name's tooltip shows the full user ID, and with
    // [`crate::settings::ACCOUNT_BESIDE_NAME`] on, the short mark also shows beside the name. A run
    // breaks where the account changes, which gives every message a header with the mark.
    fn refresh_account_mark(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let mark = item.account_tag();
        let named = (!mark.is_empty()).then(|| item.sender_id());
        imp.sender_label.set_tooltip_text(named.as_deref());
        imp.gutter_nick.set_tooltip_text(named.as_deref());
        let beside = mark_beside(item);
        // The mark says which account sent, so the name drops the user ID.
        imp.sender_label.set_label(crate::identity::header_name(
            &item.sender(),
            &item.sender_id(),
            beside,
        ));
        imp.account_label.set_visible(beside);
        if beside {
            imp.account_label.set_label(&mark);
            imp.account_label.set_tooltip_text(named.as_deref());
        }
    }
}

pub(super) fn mark_beside(item: &TimelineItemObject) -> bool {
    !item.account_tag().is_empty() && crate::settings::ACCOUNT_BESIDE_NAME.get()
}

// Falls back to the sender's own ID, and a row the grouping pass hasn't reached keeps its color.
fn identity_key_of(item: &TimelineItemObject) -> String {
    let key = item.identity_key();
    if key.is_empty() {
        item.sender_id()
    } else {
        key
    }
}

impl ChatRow {
    /// Only a change touches the CSS classes.
    pub(crate) fn paint_sender(&self, paint: SenderPaint) {
        let imp = self.imp();
        let carried = imp.sender_paint.get();
        if carried == paint {
            return;
        }
        Self::wear_paint(imp, carried, false);
        Self::wear_paint(imp, paint, true);
        imp.sender_paint.set(paint);
    }

    fn wear_paint(imp: &imp::ChatRow, paint: SenderPaint, on: bool) {
        let nick: &gtk::Label = if paint.irc() {
            &imp.gutter_nick
        } else {
            &imp.sender_label
        };
        if let Some(color) = paint.color() {
            nick.set_class(SENDER_COLOR_CLASSES[color], on);
            if paint.ring() {
                imp.avatar.get().set_class(SENDER_RING_CLASSES[color], on);
            }
        }
        if paint.is_own() {
            nick.set_class("own", on);
        }
    }

    /// Touches only the children of this row, never the list model.
    pub(super) fn refresh_dynamic(&self, item: &TimelineItemObject) {
        // The announcement is built from the item's reactions and receipts, not from later widgets.
        self.refresh_content(item);
        self.rebuild_annotations(item);
    }

    /// Driven by `revision`, which moves only after the shown content changes.
    pub(super) fn refresh_content(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let id = item.identifier();
        let same_item = id.is_some() && *imp.item_id.borrow() == id;
        imp.item_id.replace(id);
        imp.bound_item.replace(Some(item.clone()));
        imp.body.replace(item.body());
        if super::extras::needs_extras(item) {
            self.ensure_extras(item);
        }

        self.refresh_body(item, same_item);
        self.refresh_layout(item);
        self.refresh_state_flags(item);
        self.refresh_time_tooltip(item);
        self.refresh_account_mark(item);
        self.show_notice(item.is_notice());
        self.refresh_attachment(item, same_item);
        // Both appliers are idempotent, and this run covers a deletion before the image loads.
        self.apply_media_now(item);
        self.apply_preview_slot(item);
        self.refresh_thread_summary(item);
        self.refresh_technical(item);
        self.refresh_send_status(item);
        self.refresh_trust(item);
        self.refresh_delete_action(item);
        self.refresh_bot_ban_action(item);
        self.refresh_mute_action(item);
        self.refresh_announcement(item);
        self.update_actions();
    }

    pub(crate) fn refresh_media(&self, item: &TimelineItemObject) {
        if super::extras::needs_extras(item) {
            self.ensure_extras(item);
        }
        self.apply_media_now(item);
    }

    pub(crate) fn apply_media_now(&self, item: &TimelineItemObject) {
        let Some(x) = self.built_extras() else {
            return;
        };
        super::super::apply_media(
            &x.media_clamp,
            &x.media_picture,
            &x.media_retry,
            &x.media_retry_content,
            &x.media_animation_play,
            item,
        );
    }

    /// Reserves the card's height when the fetch starts. While it waits, `.loading` shows blank
    /// space instead of an empty card.
    pub(crate) fn apply_preview_slot(&self, item: &TimelineItemObject) {
        let (visible, skeleton, height) = super::super::preview_slot(item.preview_state());
        let x = if visible {
            self.ensure_extras(item)
        } else if let Some(x) = self.built_extras() {
            x
        } else {
            return;
        };
        let has_site = !self.imp().link_site_url.borrow().is_empty();
        x.link_site_button
            .set_visible(has_site && item.preview_title().is_empty());
        let card = x.url_preview_card.get();
        card.set_size_request(-1, height);
        card.set_class("loading", skeleton);
        card.set_visible(visible);
    }

    // Each rebuild is a no-op when its input is unchanged, which keeps a loaded avatar.
    fn rebuild_annotations(&self, item: &TimelineItemObject) {
        self.rebuild_reactions(&item.reactions());
        self.rebuild_receipts(&item.read_receipts());
    }

    fn refresh_body(&self, item: &TimelineItemObject, same_item: bool) {
        self.redrive_fetches(item);
        let imp = self.imp();
        let quote = self.refresh_quote(item);

        // The raw body holds the `>` fallback of each quote. The block shows those words, and the
        // code fence is read from the body without them.
        let plain = if quote.is_empty() {
            item.shown_body()
        } else {
            crate::models::strip_plain_quotes(&item.shown_body()).0
        };
        let text = self.refresh_body_label(item, quote.is_empty());
        self.refresh_code(item, &plain, &text, same_item);
        imp.show_full_button.set_visible(item.body_clamped());

        // A sticker's body is a shortcode or alt text, which becomes the tooltip and accessible
        // label.
        if item.sticker() {
            imp.body_label.set_visible(false);
            let body = item.body();
            let picture = &self.extras().media_picture;
            picture.set_tooltip_text(Some(&body));
            picture.update_property(&[gtk::accessible::Property::Label(&body)]);
        } else if let Some(x) = self.built_extras() {
            x.media_picture.set_tooltip_text(None);
        }
    }

    // Starts the fetches a revision can unlock (image, link preview, avatar), and each is
    // idempotent.
    fn redrive_fetches(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        // An encrypted image has no content at bind, and its decryption arrives later as a
        // revision.
        if let Some(room) = imp.room.borrow().clone() {
            item.gate_video(&room);
            if crate::settings::IMAGE_AUTOLOAD_ENABLED.get() {
                item.fetch_media(room);
            }
        }
        // A UTD message also has no URL at bind. The fetch is idempotent once a URL is seen.
        if let Some(room) = imp.room.borrow().clone() {
            if crate::chat::link_preview::previews_allowed(&room) {
                item.fetch_url_preview(room);
            }
        }
        // The sender's profile can sync after the bind. The fetch is capped per item.
        if let Some(room) = imp.room.borrow().clone() {
            item.fetch_avatar(room);
        }
    }

    fn refresh_quote(&self, item: &TimelineItemObject) -> String {
        let imp = self.imp();
        // Read before the body, as a quote block tells the body not to show the quote again. A
        // `Set` diff reuses the same item, so both branches set the block.
        let quote_revealed = item.rendered_quote_revealed();
        let quote = if imp.spoilers_revealed.get() && !quote_revealed.is_empty() {
            quote_revealed
        } else {
            item.rendered_quote()
        };
        if quote.is_empty() {
            imp.quote_block.set_visible(false);
            imp.quote_label.set_label("");
        } else {
            imp.quote_label.set_markup(&quote);
            imp.quote_block.set_visible(true);
            self.place_the_quote_block(item.quote_leads());
        }
        quote
    }

    // Returns the label's text; `no_quote` says the quote block is empty.
    fn refresh_body_label(&self, item: &TimelineItemObject, no_quote: bool) -> String {
        let imp = self.imp();
        // Pango markup from `formatted_body`, else plain text. A message that is only a quote
        // shows nothing here: the plain fallback repeats it as `>` lines.
        let revealed = item.rendered_markup_revealed();
        let show_revealed = imp.spoilers_revealed.get() && !revealed.is_empty();
        let markup = if show_revealed {
            revealed
        } else {
            item.rendered_markup()
        };
        let (text, is_markup) = match (markup.is_empty(), no_quote) {
            (false, _) => (markup, true),
            (true, true) => (item.shown_body(), false),
            (true, false) => (String::new(), false),
        };
        self.write_body(item, text, is_markup, show_revealed, no_quote)
    }

    // `text` is what the body label shows.
    fn refresh_code(&self, item: &TimelineItemObject, plain: &str, text: &str, same_item: bool) {
        let imp = self.imp();
        // Rows are recycled, so both branches set the visibility.
        if let Some((around, code)) = extract_code(plain) {
            let x = self.extras();
            // The same code of one message stays as the user left it, open or closed.
            let is_new = !same_item || x.code_label.label() != code;
            x.code_label.set_label(&code);
            let lines = u32::try_from(code.lines().count()).unwrap_or(u32::MAX);
            let summary =
                crate::support::i18n::ngettext("Code - {n} line", "Code - {n} lines", lines);
            x.code_expander.set_label(Some(&summary));
            if is_new {
                x.code_expander.set_expanded(lines <= 12);
            }
            x.code_expander.set_visible(true);
            let has_text = !around.is_empty();
            self.write_body(item, around, false, false, false);
            imp.body_label.set_visible(has_text);
        } else {
            if let Some(x) = self.built_extras() {
                x.code_expander.set_visible(false);
            }
            imp.body_label.set_visible(!text.is_empty());
        }
    }

    pub(super) fn refresh_layout(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let kind = item.kind();
        let is_poll = kind == ItemKind::Poll;
        let is_message = is_message_kind(kind) || is_poll;
        let grouped = is_message && item.grouped();
        imp.message_box.set_visible(is_message);

        if is_poll {
            self.extras().poll_box.set_visible(true);
            self.build_poll(item);
        } else if let Some(x) = self.built_extras() {
            x.poll_box.set_visible(false);
        }

        // IRC style puts each message on one line, with "HH:MM nick" in the gutter and no header.
        // Each line of a run names the sender.
        let style = crate::settings::message_style();
        let irc = is_message && style == MessageStyle::Irc;
        let warm = is_message && style == MessageStyle::Warm;

        self.apply_gutter(item, is_message, grouped, (irc, warm));
        self.apply_row_spacing(item);
        self.set_class("grouped", grouped);

        self.apply_sender_paint(item, is_message, irc);

        self.apply_measure(item, style);
        // "bubbles" marks an own message, and the skin can tint it and put it on the right by
        // default. A setting can put it on the left, where only the accent tint marks it.
        self.set_class(
            "from-me",
            style == MessageStyle::Bubbles && is_message && item.is_own(),
        );

        imp.divider_label
            .set_class("unread-divider", kind == ItemKind::UnreadDivider);
        self.sync_earlier_link(kind == ItemKind::TimelineStart);
    }

    // The first row of a run shows the avatar and header, while a continuation shows a hover
    // timestamp in the gutter. Warm puts each row's time in the gutter and always shows it for the
    // leader. Rows are recycled, so every branch sets both ways.
    fn apply_gutter(
        &self,
        item: &TimelineItemObject,
        is_message: bool,
        grouped: bool,
        (irc, warm): (bool, bool),
    ) {
        let imp = self.imp();
        imp.header_box.set_visible(is_message && !grouped && !irc);
        imp.avatar.set_visible(is_message && !grouped && !irc);
        imp.timestamp_label.set_visible(!warm);
        let (initials, icon) = super::super::avatar_look(item.kind());
        imp.avatar.set_show_initials(initials);
        imp.avatar.set_icon_name(icon);
        imp.gutter_time.set_visible(grouped || irc || warm);
        imp.gutter_nick.set_visible(irc && is_message);
        if irc {
            imp.gutter_time.set_label(&item.timestamp());
            // IRC has no header and so no mark, and the nick keeps the user ID.
            imp.gutter_nick.set_label(&item.sender());
        } else if grouped || warm {
            // An item with no stamp, such as a sample, keeps the time it was given.
            let short = crate::support::time::short_time(item.timestamp_ms());
            let time = if short.is_empty() {
                item.timestamp()
            } else {
                short
            };
            imp.gutter_time.set_label(&time);
        }
    }

    // Own messages get the accent and others a stable hash color, and the theme sets the avatar
    // ring. In IRC style the nick is in the gutter and takes the color.
    fn apply_sender_paint(&self, item: &TimelineItemObject, is_message: bool, irc: bool) {
        let paint = if item.is_own() {
            SenderPaint::own(irc)
        } else if is_message {
            SenderPaint::other(
                // The key is shared by a user's linked accounts, and with one account it is the
                // bare user ID.
                sender_color_index(&identity_key_of(item)),
                irc,
                crate::appearance::metrics().sender_ring,
            )
        } else {
            SenderPaint::default()
        };
        self.paint_sender(paint);
    }

    // One measure covers the body, the state line and the quotes. A code block scrolls in its own
    // view, which the row's width clamps.
    fn apply_measure(&self, item: &TimelineItemObject, style: MessageStyle) {
        let imp = self.imp();
        let (measure, side) = body_measure(
            &crate::appearance::metrics(),
            style,
            item.is_own(),
            crate::settings::OWN_MESSAGES_ON_RIGHT.get(),
            crate::settings::line_width(),
        );
        imp.body_label.set_max_width_chars(measure);
        imp.state_label.set_max_width_chars(measure);
        imp.reply_quote_label.set_max_width_chars(measure);
        imp.quote_label.set_max_width_chars(measure);
        imp.poll_measure.set(measure);
        if let Some(x) = self.built_extras() {
            let comfortable = crate::appearance::metrics().body_measure;
            for (label, base) in [
                (&x.url_preview_title, CARD_TITLE_MEASURE),
                (&x.url_preview_description, CARD_TITLE_MEASURE),
            ] {
                label.set_max_width_chars(card_measure(base, measure, comfortable));
            }
            x.thread_preview_label.set_max_width_chars(card_measure(
                THREAD_PREVIEW_MEASURE,
                measure,
                comfortable,
            ));
            x.poll_box.set_halign(side);
            super::actions::cap_poll_width(&x.poll_box, measure);
        }
        imp.body_label.set_halign(side);
        imp.reply_quote_label.set_halign(side);
        imp.quote_block.set_halign(side);
        imp.edited_label.set_halign(side);
        imp.notice_mark.set_halign(side);
        if let Some((line, _)) = imp.trust_line.borrow().as_ref() {
            line.set_halign(side);
        }
    }

    fn refresh_state_flags(&self, item: &TimelineItemObject) {
        // Clear the flag at once so a recycled row doesn't replay the entrance. Reduced motion
        // removes the animation.
        if item.fresh() {
            item.set_fresh(false);
            self.add_css_class("just-arrived");
            let weak = self.downgrade();
            glib::timeout_add_local_once(std::time::Duration::from_millis(220), move || {
                if let Some(row) = weak.upgrade() {
                    row.remove_css_class("just-arrived");
                }
            });
        }

        self.set_class("mention", item.highlighted());
    }

    fn refresh_attachment(&self, item: &TimelineItemObject, same_item: bool) {
        let imp = self.imp();
        let event_id = item.event_id();
        imp.event_id
            .replace((!event_id.is_empty()).then_some(event_id));
        imp.utd_session_id.replace(item.utd_session_id());
        imp.reply_to_id.replace(item.reply_to_id());
        imp.preview_url.replace(item.preview_url());
        let media = item.media_source();
        // The menu hides an item whose action is off. A message with no file shows no file item,
        // and only an edited message has a history.
        self.set_row_action("edit-history", item.edited());
        self.set_row_action("info", crate::settings::SHOW_MESSAGE_SOURCE.get());
        self.set_row_action("save-media", media.is_some());
        self.set_row_action("open-media", media.is_some());
        self.set_row_action("details", media.is_some());
        self.set_row_action("add-sticker", item.is_image());
        // A report, a link, a forward and a pin need an event ID, and an unsent message has none.
        let sent = !item.event_id().is_empty();
        self.set_row_action("report", sent);
        self.set_row_action("copy-link", sent);
        self.set_row_action(
            "mark-unread",
            crate::chat::helpers::mark_unread_offer(sent, imp.in_thread.get()),
        );
        self.sync_save_actions(sent);
        self.set_row_action("forward", sent);
        self.refresh_pin_action(item);
        // Rows are recycled, so the other branch clears both marks.
        if item.is_file_attachment() {
            imp.body_label.set_cursor_from_name(Some("pointer"));
            imp.body_label
                .set_tooltip_text(Some(&gettextrs::gettext("Open in another app")));
        } else {
            imp.body_label.set_cursor(None);
            imp.body_label.set_tooltip_text(None);
        }
        imp.body_label.set_class("media-caption", media.is_some());
        let old = imp.media.replace(media);
        // A new revision of the same file, such as a thread reply or a trust change, keeps what
        // plays. A recycled row stops what it held before.
        if retains_streams(same_item, old.as_ref(), imp.media.borrow().as_ref()) {
            self.refresh_link_video(item, same_item);
            return;
        }
        super::video::stop_audio(&imp.media_audio);
        self.stop_voice();
        imp.animation_pinned.set(false);
        let Some(x) = self.built_extras() else {
            self.refresh_link_video(item, same_item);
            return;
        };
        super::video::stop(&x.media_video_slot, &imp.media_video);
        x.media_poster.set_paintable(gdk::Paintable::NONE);
        x.media_poster_frame.set_visible(false);
        self.refresh_animation_badge();
        self.refresh_media_card(item, x);
        self.refresh_link_video(item, same_item);
    }

    // With link previews on, a direct video URL in a text message gets an inline player, and the
    // same URL in the same message keeps playing.
    fn refresh_link_video(&self, item: &TimelineItemObject, same_item: bool) {
        let imp = self.imp();
        let video_url = item.link_video();
        let unchanged = *imp.link_video_url.borrow() == video_url.as_deref().unwrap_or_default();
        if !unchanged {
            self.drop_link_video_file();
        }
        if same_item && unchanged {
            self.refresh_place_and_site(item);
            return;
        }
        self.stop_embed();
        if let Some(x) = self.built_extras() {
            super::video::stop(&x.link_video_slot, &imp.link_video);
            x.link_video_play
                .set_visible(video_url.is_some() && !item.media_hidden());
            x.link_video_play
                .set_sensitive(!item.video_waits(imp.room.borrow().as_ref()));
        }
        imp.link_video_url.replace(video_url.unwrap_or_default());
        self.refresh_place_and_site(item);
    }

    fn refresh_place_and_site(&self, item: &TimelineItemObject) {
        let imp = self.imp();

        let place = item.location_uri();
        let site_url = item.message_video_site_url();
        if let Some(x) = self.built_extras() {
            x.location_button.set_visible(!place.is_empty());
            // A preview card for the same link hides the "Watch on…" button.
            let show_site = site_url.is_some() && item.preview_title().is_empty();
            if let Some(url) = &site_url {
                x.link_site_content.set_label(&video_site_label(url));
            }
            x.link_site_button.set_tooltip_text(
                site_url
                    .as_deref()
                    .map(|url| crate::support::chars::prefix(url, 200)),
            );
            x.link_site_button.set_visible(show_site);
        }
        imp.location_uri.replace(place);
        imp.link_site_url.replace(site_url.unwrap_or_default());
    }

    fn refresh_thread_summary(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let replies = item.reply_count();
        if replies > 0 {
            let x = self.extras();
            let updated = item.thread_updated();
            let heading = if updated.is_empty() {
                reply_label(replies)
            } else {
                format!("{} · {updated}", reply_label(replies))
            };
            x.thread_replies_label.set_label(&heading);
            let preview = item.thread_preview();
            x.thread_preview_label.set_visible(!preview.is_empty());
            x.thread_preview_label.set_label(&preview);
            x.thread_summary_button.set_visible(true);
        } else if let Some(x) = self.built_extras() {
            x.thread_summary_button.set_visible(false);
        }

        let tombstone = matches!(item.kind(), ItemKind::Redacted | ItemKind::UnableToDecrypt);
        imp.body_label.set_class("dimmed", tombstone);
    }

    // `room_event_look` decides the line of a state or room event and the arrow of a run.
    fn refresh_technical(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        // Both depend on `tech_group_count`, so a binding to the kind can't set them.
        let tech_count = item.tech_group_count();
        let expanded = item.tech_expanded();
        let look = crate::models::room_event_look(item.kind(), tech_count, expanded);
        let is_plain_line = look.line;
        imp.state_button.set_visible(is_plain_line);
        let subject = item.subject_id();
        imp.state_avatar
            .set_visible(is_plain_line && !subject.is_empty());
        let opens_a_profile = !subject.is_empty();
        let goes_to_a_message = !item.state_target().is_empty();
        imp.state_button
            .set_sensitive(opens_a_profile || goes_to_a_message);
        let tooltip = if goes_to_a_message {
            Some(gettextrs::gettext("Go to message"))
        } else {
            opens_a_profile.then(|| gettextrs::gettext("View profile"))
        };
        imp.state_button.set_tooltip_text(tooltip.as_deref());
        imp.tech_summary_button.set_visible(look.arrow);
        if look.arrow {
            let (label, tooltip) = technical_summary_label(
                &item.tech_group_summary(),
                tech_count,
                expanded,
                item.tech_open(),
            );
            imp.tech_summary_content.set_label(&label);
            imp.tech_summary_button.set_tooltip_text(tooltip.as_deref());
            imp.tech_summary_button
                .update_property(&[gtk::accessible::Property::Description(
                    tooltip.as_deref().unwrap_or_default(),
                )]);
            imp.tech_summary_button
                .update_state(&[gtk::accessible::State::Expanded(Some(expanded))]);
            imp.tech_summary_content.set_icon_name(if expanded {
                "pan-down-symbolic"
            } else {
                "pan-end-symbolic"
            });
        }
    }

    /// Rows are recycled, so each class is set on or off.
    pub(crate) fn apply_row_spacing(&self, item: &TimelineItemObject) {
        let kind = item.kind();
        let is_message = is_message_kind(kind) || kind == ItemKind::Poll;
        let (aux, has_gap) = row_spacing_classes(is_message, !item.gap_before().is_empty());
        self.set_class("aux-row", aux);
        self.set_class("has-gap", has_gap);
    }

    /// Nothing shows while the send runs, and a failure shows its reason with Retry and Delete.
    /// [`send_status_affordance`] decides.
    pub(crate) fn refresh_send_status(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let affordance =
            send_status_affordance(item.send_status(), item.send_stalled(), item.aux_send());
        let line = send_failure_line(&affordance, item.send_failure());
        if let Some(line) = &line {
            self.ensure_send_error_parts();
            if let Some(label) = imp.send_error_label.borrow().as_ref() {
                label.set_label(line);
            }
        }
        if let Some(retry) = imp.send_retry_button.borrow().as_ref() {
            retry.set_visible(affordance.show_retry());
        }
        // A failed edit or redaction has no send handle. There, Delete deletes the message itself,
        // so the row offers no Delete.
        if let Some(discard) = imp.send_discard_button.borrow().as_ref() {
            discard.set_visible(affordance.show_discard());
        }
        // Visible only on a failed or stuck send. A normal send keeps the row height and the
        // timeline does not move.
        imp.send_status_box.set_visible(line.is_some());
        imp.body_label.set_class("send-failed", line.is_some());
        self.refresh_upload(item);
    }

    // The template puts the quote above the body. A reply placed after the quoted text moves it
    // below the body.
    fn place_the_quote_block(&self, leads: bool) {
        let imp = self.imp();
        let block = imp.quote_block.get();
        let body = imp.body_label.get();
        let Some(column) = block.parent().and_downcast::<gtk::Box>() else {
            return;
        };
        let reply = imp.reply_quote_label.get();
        let after: gtk::Widget = if leads { reply.upcast() } else { body.upcast() };
        let after = Some(&after);
        column.reorder_child_after(&block, after);
    }

    /// A long press has no hover, so focus moves to the first action and the keyboard rule shows
    /// the bar. Returns `false` if no action can take focus.
    pub(in crate::chat) fn reveal_for_touch(&self) -> bool {
        let mut child = self.action_bar().bar.first_child();
        while let Some(action) = child {
            if action.grab_focus() {
                return true;
            }
            child = action.next_sibling();
        }
        false
    }
}

// True for the same message with the same file. A recycled row, or an edit that changes the file,
// stops the streams.
fn retains_streams(
    same_item: bool,
    old: Option<&(MediaSource, String)>,
    new: Option<&(MediaSource, String)>,
) -> bool {
    same_item
        && match (old, new) {
            (Some(old), Some(new)) => {
                crate::matrix::source_mxc(&old.0) == crate::matrix::source_mxc(&new.0)
            }
            (None, None) => true,
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(mxc: &str) -> (MediaSource, String) {
        (MediaSource::Plain(mxc.into()), "clip.mp4".to_owned())
    }

    #[test]
    fn same_file_revision_reuses_streams() {
        let clip = file("mxc://hs/clip");
        assert!(retains_streams(true, Some(&clip), Some(&clip)));
        assert!(retains_streams(true, None, None));
    }

    #[test]
    fn other_message_or_file_stops() {
        let clip = file("mxc://hs/clip");
        let other = file("mxc://hs/other");
        assert!(!retains_streams(false, Some(&clip), Some(&clip)));
        assert!(!retains_streams(true, Some(&clip), Some(&other)));
        assert!(!retains_streams(true, None, Some(&clip)));
        assert!(!retains_streams(true, Some(&clip), None));
    }
}
