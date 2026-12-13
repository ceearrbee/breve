use super::*;

impl super::TimelineItemObject {
    /// No link-preview fetch started (no URL, or previews are off).
    pub(crate) const PREVIEW_UNKNOWN: u8 = 0;
    /// A fetch is in flight and a card may come. Reserve its height.
    pub(crate) const PREVIEW_PENDING: u8 = 1;
    pub(crate) const PREVIEW_READY: u8 = 2;
    /// Nothing to show, so release the reserved height.
    pub(crate) const PREVIEW_ABSENT: u8 = 3;

    pub(crate) fn new(item: &Arc<TimelineItem>) -> Self {
        let obj: Self = glib::Object::new();
        obj.populate(item);
        obj
    }

    /// SDK ID for this item, stable for the life of the timeline.
    pub(crate) fn unique_key(&self) -> Option<String> {
        self.imp()
            .item
            .borrow()
            .as_ref()
            .map(|item| item.unique_id().0.clone())
    }

    pub(crate) fn has_event_id(&self, id: &str) -> bool {
        *self.imp().event_id.borrow() == id
    }

    /// Applies a `Set` diff, bumping the revision of each changed part. Returns the change mask.
    pub(crate) fn update(&self, item: &Arc<TimelineItem>) -> super::ChangeMask {
        let before = super::Facets::of(self);
        self.populate(item);
        let mask = super::changed_facets(&before, &super::Facets::of(self));
        // A receipt must not bump `revision`, which renders the whole row and reruns its fetches.
        if mask.content() {
            self.set_revision(self.revision().wrapping_add(1));
        }
        if mask.receipts() {
            self.set_receipts_revision(self.receipts_revision().wrapping_add(1));
        }
        if mask.reactions() {
            self.set_reactions_revision(self.reactions_revision().wrapping_add(1));
        }
        mask
    }

    fn populate(&self, item: &Arc<TimelineItem>) {
        let person_before = self.avatar_user_id();
        let event_before = self.imp().event_id.borrow().clone();
        let now_ms = u64::try_from(glib::real_time() / 1000).unwrap_or(0);
        let data = row_data(item, crate::settings::COLLAPSE_ROOM_EVENTS.get(), now_ms);
        if let Some(event) = item.as_event() {
            crate::matrix::remember_user(event.sender(), &data.content.sender);
        }
        // Each property notifies once, after the item is whole.
        let _notify = self.freeze_notify();
        self.apply(data);
        self.imp().item.replace(Some(item.clone()));
        self.clear_stale_content();
        // A `Set` can put a different event here, so drop what belonged to the previous user or
        // event.
        if self.avatar_user_id() != person_before {
            self.forget_avatar();
        }
        // A local echo has no ID yet. Its remote copy is the same message. It keeps its
        // card and poster.
        if !event_before.is_empty() && *self.imp().event_id.borrow() != event_before {
            self.release_preview();
            self.imp().media_poster_image.replace(None);
        }
    }

    // The subject of a state line, else the sender.
    fn avatar_user_id(&self) -> String {
        let subject = self.subject_id();
        if subject.is_empty() {
            self.sender_id()
        } else {
            subject
        }
    }

    fn forget_avatar(&self) {
        if self.avatar().is_some() {
            self.set_avatar(None::<gdk::Paintable>);
        }
        self.imp().avatar_attempts.set(0);
        self.imp().avatar_in_flight.set(false);
        self.imp().avatar_defer_rounds.set(0);
    }

    // Every property notifies, even if the value is unchanged.
    fn apply(&self, data: RowData) {
        let RowData {
            content,
            room_event_class,
            location_uri,
            send_failure,
            aux_send,
            upload_permille,
            timestamp,
            relative_age,
            subject,
            subject_id,
            sticker,
            can_delete,
            can_edit,
            thread_updated,
            markup,
            poll_relation,
            content_json,
        } = data;
        self.imp().content_json.replace(content_json);
        // Show-full is per message, so an update that keeps the content keeps the choice.
        let hash = content.hash_value();
        if self.imp().content_hash.replace(hash) != hash {
            self.imp().show_full.set(false);
        }
        self.imp().poll_relation.replace(poll_relation);
        self.set_kind(content.kind);
        let stall_persists = self.send_stalled()
            && super::mapping::stall_persists(self.send_status(), content.send_status);
        self.set_send_status(content.send_status);
        self.set_is_own(content.is_own);
        self.set_edited(content.edited);
        self.set_highlighted(content.highlighted);
        self.set_edited_ms(content.edited_ms);
        self.set_reply_count(content.reply_count);
        self.set_timestamp_ms(content.timestamp_ms);
        self.set_body(content.body);
        self.set_reply_quote(content.reply_quote);
        self.set_reply_to_id(content.reply_to_id);
        if self.state_target() != content.state_target {
            self.set_state_target(content.state_target);
            self.set_state_detail("");
            self.imp().state_detail_requested.set(false);
        }
        self.set_thread_preview(content.thread_preview);
        self.set_sender(content.sender);
        self.set_sender_id(content.sender_id);
        self.set_utd_session_id(content.utd_session_id);
        self.set_utd_help(content.utd_help);
        self.set_event_id(content.event_id);
        self.set_trust(content.trust);
        self.set_room_event_class(room_event_class);
        self.set_location_uri(location_uri);
        self.set_send_failure(send_failure);
        self.set_aux_send(aux_send);
        self.set_upload_permille(upload_permille);
        self.set_timestamp(timestamp);
        self.set_relative_age(relative_age);
        self.set_subject(subject);
        self.set_subject_id(subject_id);
        self.set_sticker(sticker);
        self.set_can_delete(can_delete);
        self.set_can_edit(can_edit);
        self.set_thread_updated(thread_updated);
        // Notifying `send-stalled` refreshes a bound row's send line. A failed edit or deletion
        // shows without a `revision` bump. The stall stays until the send moves, otherwise a retry
        // would make the echo look sent.
        self.set_send_stalled(stall_persists);
        // An edit can remove a quote. Clear the markup and render it again.
        self.clear_rendered_markup();
        let (computed, html, lead) = match markup {
            MarkupSource::None => (true, None, None),
            MarkupSource::Plain => (false, None, None),
            MarkupSource::Html(html) => (false, Some(html), None),
            MarkupSource::Attachment { lead, html } => (false, html, Some(lead)),
        };
        self.imp().html_source.replace(html);
        self.imp().attachment_lead.replace(lead);
        self.imp().markup_computed.set(computed);
        // The grouping pass owns `gap_before`, which an in-place update keeps.
    }

    fn reset_media_outcome(&self) {
        self.set_media_failed(false);
        self.set_media_deferred(false);
        self.imp().media_deferrals.set(0);
        self.imp().media_defer_rounds.set(0);
    }

    // Resets what the old content put on screen. A bound row keeps every property a `Set` doesn't
    // set again. Every field resets, which lets a UTD row that decrypts later fetch everything.
    fn clear_stale_content(&self) {
        // The Show choice and its button belong to the media they were for. They reset with it.
        self.follow_gated_media();
        // An item that is no longer an image drops its picture. The notify triggers a row layout.
        if !retains_inline_image(self.is_image(), self.is_sticker()) && self.media_image().is_some()
        {
            self.set_media_image(None::<gdk::Paintable>);
            self.imp().media_source_key.replace(None);
            self.imp().media_attempts.set(0);
        } else if self.media_image().is_some() {
            // Still an image, but a changed source drops the old one and resets the fetch.
            let current = self.current_media_key();
            let stale = super::media::media_is_stale(
                self.imp().media_source_key.borrow().as_deref(),
                current.as_deref(),
            );
            if stale {
                self.set_media_image(None::<gdk::Paintable>);
                self.imp().media_source_key.replace(None);
                self.imp().media_attempts.set(0);
                // A fetch in flight belongs to the old event. Clear the guard for the new one.
                self.imp().media_in_flight.set(false);
            }
        }
        // A fetch in flight for an old source loses the guard, and its result is dropped.
        if self.imp().media_in_flight.get()
            && *self.imp().media_fetch_key.borrow() != self.current_media_key()
        {
            self.imp().media_in_flight.set(false);
            self.imp().media_attempts.set(0);
        }
        // A failure or deferral belongs to the source it was for.
        let fetched = self.imp().media_fetch_key.borrow().clone();
        if fetched.is_some() && fetched != self.current_media_key() {
            // The old source's spent budget would stop the new one from fetching at all.
            self.reset_media_outcome();
            self.imp().media_attempts.set(0);
            self.imp().media_in_flight.set(false);
        }
        if self.kind().renders_content() {
            return;
        }
        // The retry button stands in for the picture. It resets the same way.
        self.reset_media_outcome();
        self.imp().media_poster_image.replace(None);
        self.release_preview();
        // Only a kind that shows no avatar drops it. A state line shows one.
        if self.avatar().is_some() && !self.kind().can_show_an_avatar() {
            self.set_avatar(None::<gdk::Paintable>);
        }
    }

    fn release_preview(&self) {
        self.imp().preview_for.replace(None);
        if self.preview_state() != Self::PREVIEW_UNKNOWN {
            self.set_preview_state(Self::PREVIEW_UNKNOWN);
        }
        self.set_preview_url("");
        self.set_preview_title("");
        self.set_preview_description("");
        if self.preview_image().is_some() {
            self.set_preview_image(None::<gdk::Paintable>);
        }
    }

    /// Fetches the avatar of this row's user into `avatar`. State lives on the item so a late
    /// download reaches the right row. Uses the synced member lookup with a small attempt cap,
    /// and does nothing for a row that shows no avatar.
    pub(crate) fn fetch_avatar(&self, room: Room) {
        const MAX_AVATAR_ATTEMPTS: u8 = 3;
        if !self.kind().can_show_an_avatar()
            || !avatar::should_fetch_media(
                self.avatar().is_some(),
                self.imp().avatar_attempts.get(),
                MAX_AVATAR_ATTEMPTS,
            )
        {
            return;
        }
        let wanted = self.avatar_user_id();
        let Ok(user_id) = OwnedUserId::try_from(wanted.clone()) else {
            return;
        };
        if self.imp().avatar_in_flight.replace(true) {
            return;
        }
        let spent = avatar::spend_attempt(&self.imp().avatar_attempts);
        let obj = self.downgrade();
        let lookup = avatar::sender_avatar(&room, &user_id);
        glib::spawn_future_local(async move {
            let found = lookup.await;
            let Some(obj) = obj.upgrade() else {
                return;
            };
            // A `Set` gave the row to another user mid-fetch. The guards belong to that fetch.
            if obj.avatar_user_id() != wanted {
                return;
            }
            obj.imp().avatar_in_flight.set(false);
            // Refund an attempt that a busy origin server held back. It sent no request.
            if spent && !found.spends_attempt() {
                let attempts = obj.imp().avatar_attempts.get();
                obj.imp().avatar_attempts.set(attempts.saturating_sub(1));
            }
            match found {
                avatar::SenderAvatar::Loaded(paintable) => obj.set_avatar(Some(paintable)),
                avatar::SenderAvatar::Deferred(deferral) => {
                    obj.retry_deferred_avatar(room, deferral);
                }
                avatar::SenderAvatar::Absent => {}
            }
        });
    }

    // A settled timeline doesn't rebind. Only this timer retries a deferred avatar.
    fn retry_deferred_avatar(&self, room: Room, deferral: avatar::Deferral) {
        const MAX_AVATAR_DEFER_ROUNDS: u8 = 8;

        let rounds = self.imp().avatar_defer_rounds.get().saturating_add(1);
        self.imp().avatar_defer_rounds.set(rounds);
        if rounds >= MAX_AVATAR_DEFER_ROUNDS {
            return;
        }
        glib::timeout_add_local_once(
            deferral.retry_after,
            weak!(self as obj, move || obj.fetch_avatar(room)),
        );
    }

    /// Troubleshooting dump of this event, including the decrypted raw JSON.
    pub(crate) fn debug_info(&self) -> String {
        let item = self.imp().item.borrow();
        let Some(event) = item.as_ref().and_then(|item| item.as_event()) else {
            return gettextrs::gettext("This row has no event details.");
        };
        let mut out = String::new();
        let line = |out: &mut String, k: &str, v: &str| {
            out.push_str(k);
            out.push_str(": ");
            out.push_str(v);
            out.push('\n');
        };
        line(
            &mut out,
            "Event ID",
            event.event_id().map_or("(local echo)", |id| id.as_str()),
        );
        line(&mut out, "Sender", event.sender().as_str());
        let type_str = event.content().event_type_str().unwrap_or_default();
        line(&mut out, "Type", &type_str);
        line(
            &mut out,
            "Timestamp (ms)",
            &u64::from(event.timestamp().0).to_string(),
        );
        line(&mut out, "Kind", &format!("{:?}", self.kind()));
        if let Some(message) = event.content().as_message() {
            let (msgtype, mime, filename, source) = media_debug_fields(message.msgtype());
            line(&mut out, "Msgtype", msgtype);
            if let Some(mime) = mime {
                line(&mut out, "MIME", &mime);
            }
            if let Some(filename) = filename {
                line(&mut out, "Filename", &filename);
            }
            if let Some(source) = source {
                line(&mut out, "Media source", source);
                line(
                    &mut out,
                    "Inline image loaded",
                    if self.media_image().is_some() {
                        "yes"
                    } else {
                        "no"
                    },
                );
            }
        }
        out.push_str("\nSource:\n");
        let raw = event.latest_json().or_else(|| event.original_json());
        match raw {
            Some(raw) => out.push_str(&pretty_json(raw.json().get())),
            None => out.push_str(&gettextrs::gettext(
                "(no raw source: the event is a local echo)",
            )),
        }
        out
    }

    pub(crate) fn media_source(&self) -> Option<(MediaSource, String)> {
        let item = self.imp().item.borrow();
        let content = item.as_ref()?.as_event()?.content();
        if let Some(sticker) = content.as_sticker() {
            let sticker = sticker.content();
            return Some((
                MediaSource::from(sticker.source.clone()),
                sticker_file_name(&sticker.body, sticker.info.mimetype.as_deref()),
            ));
        }
        let message = content.as_message()?;
        let (source, name) = match message.msgtype() {
            MessageType::Image(content) => (content.source.clone(), content.filename()),
            MessageType::File(content) => (content.source.clone(), content.filename()),
            MessageType::Video(content) => (content.source.clone(), content.filename()),
            MessageType::Audio(content) => (content.source.clone(), content.filename()),
            _ => return None,
        };
        Some((source, name.to_owned()))
    }

    /// The declared size of the image (`info.w`, `info.h`), which the row reserves height for.
    pub(crate) fn image_dims(&self) -> Option<(i32, i32)> {
        let item = self.imp().item.borrow();
        let content = item.as_ref()?.as_event()?.content();
        if let Some(sticker) = content.as_sticker() {
            let info = &sticker.content().info;
            return declared_dims(info.width, info.height);
        }
        let MessageType::Image(content) = content.as_message()?.msgtype() else {
            return None;
        };
        let info = content.info.as_ref()?;
        declared_dims(info.width, info.height)
    }

    fn with_event<R>(&self, f: impl FnOnce(&EventTimelineItem) -> R) -> Option<R> {
        let item = self.imp().item.borrow();
        item.as_ref()?.as_event().map(f)
    }

    fn with_message<R>(&self, f: impl FnOnce(&Message) -> R) -> Option<R> {
        self.with_event(|event| event.content().as_message().map(f))
            .flatten()
    }

    /// A still `m.image` that Forward can crop. An image with no declared type counts as still,
    /// but an animation doesn't.
    pub(crate) fn is_croppable_image(&self) -> bool {
        self.with_message(|message| match message.msgtype() {
            MessageType::Image(image) => image
                .info
                .as_ref()
                .and_then(|info| info.mimetype.as_deref())
                .is_none_or(crate::domain::crop::can_crop),
            _ => false,
        })
        .unwrap_or_default()
    }

    /// True for an `m.image`, which can go into a sticker pack. A sticker is already in one.
    pub(crate) fn is_image(&self) -> bool {
        self.with_message(|message| matches!(message.msgtype(), MessageType::Image(_)))
            .unwrap_or_default()
    }

    pub(crate) fn is_sticker(&self) -> bool {
        self.with_event(|event| event.content().as_sticker().is_some())
            .unwrap_or_default()
    }

    /// A file the app doesn't show inline, so a click opens it in another application.
    pub(crate) fn is_file_attachment(&self) -> bool {
        self.with_message(|message| matches!(message.msgtype(), MessageType::File(_)))
            .unwrap_or_default()
    }

    /// `None` if the item isn't a poll. Includes the stable votes the timeline passed in.
    pub(crate) fn poll(&self) -> Option<PollData> {
        let item = self.imp().item.borrow();
        let base = poll_data(item.as_ref()?.as_event()?)?;
        Some(super::stable_poll::tally(
            base,
            &self.imp().poll_votes.borrow(),
        ))
    }

    pub(crate) fn poll_relation(&self) -> Option<PollRelation> {
        self.imp().poll_relation.borrow().clone()
    }

    /// Returns whether the votes changed. The caller can re-render the row.
    pub(crate) fn set_poll_votes(&self, votes: Vec<PollRelation>) -> bool {
        let mut slot = self.imp().poll_votes.borrow_mut();
        if *slot == votes {
            return false;
        }
        *slot = votes;
        true
    }

    /// An audio attachment or voice message. It plays with controls and has no image.
    pub(crate) fn is_audio(&self) -> bool {
        self.with_message(|message| matches!(message.msgtype(), MessageType::Audio(_)))
            .unwrap_or_default()
    }

    /// A playable (audio or video) attachment. The row shows an inline Play button.
    pub(crate) fn is_playable_media(&self) -> bool {
        self.with_message(|message| {
            matches!(
                message.msgtype(),
                MessageType::Video(_) | MessageType::Audio(_)
            )
        })
        .unwrap_or_default()
    }

    /// Poster, dimensions, length and file size shown before playback. `None` for other messages.
    pub(crate) fn video_card(&self) -> Option<VideoCard> {
        let item = self.imp().item.borrow();
        let message = item.as_ref()?.as_event()?.content().as_message()?;
        let MessageType::Video(content) = message.msgtype() else {
            return None;
        };
        let info = content.info.as_deref();
        let dimension = |value: Option<UInt>| {
            value
                .and_then(|value| i32::try_from(u64::from(value)).ok())
                .unwrap_or(0)
        };
        Some(VideoCard {
            poster: info.and_then(|info| info.thumbnail_source.clone()),
            width: dimension(info.and_then(|info| info.width)),
            height: dimension(info.and_then(|info| info.height)),
            duration: info.and_then(|info| info.duration),
            size: info.and_then(|info| info.size).map(u64::from),
        })
    }

    /// An action (`m.emote`, from `/me`), shown as "* name action".
    pub(crate) fn is_emote(&self) -> bool {
        self.with_event(|event| crate::matrix::is_action(event.content()))
            .unwrap_or_default()
    }

    /// Message text or an attachment's caption. `None` (an image with no caption) hides Copy Text.
    pub(crate) fn copy_text(&self) -> Option<String> {
        let attachment = self.with_message(attachment_caption_of).flatten();
        copy_text_for(attachment, &self.body())
    }

    /// `text` as "* name action" for an action, and unchanged otherwise.
    pub(crate) fn with_action(&self, text: &str) -> String {
        if self.is_emote() {
            crate::domain::action::action_text(&self.sender(), text)
        } else {
            text.to_owned()
        }
    }

    /// `m.notice` or `m.server_notice`, sent by a bot or the homeserver. The row marks it.
    /// Dimming the body isn't a cue every user can see.
    pub(crate) fn is_notice(&self) -> bool {
        self.with_message(|message| {
            matches!(
                message.msgtype(),
                MessageType::Notice(_) | MessageType::ServerNotice(_)
            )
        })
        .unwrap_or_default()
    }

    // The first `http` or `https` URL in the body of a text message, for a preview.
    fn message_url(&self) -> Option<String> {
        self.with_message(|message| match message.msgtype() {
            MessageType::Text(_) | MessageType::Notice(_) | MessageType::Emote(_) => {
                first_http_url(message.body())
            }
            _ => None,
        })
        .flatten()
    }

    // The first link in this text message that can play as inline video.
    fn message_video_link(&self) -> Option<VideoLink> {
        self.with_message(|message| match message.msgtype() {
            MessageType::Text(_) | MessageType::Notice(_) | MessageType::Emote(_) => {
                detect_video_link(message.body())
            }
            _ => None,
        })
        .flatten()
    }

    /// A directly playable video-file URL in the body.
    pub(crate) fn message_video_url(&self) -> Option<String> {
        match self.message_video_link()? {
            VideoLink::Direct(url) => Some(url),
            VideoLink::Site(_) => None,
        }
    }

    /// A video-site (`YouTube`/Vimeo) URL in the body.
    pub(crate) fn message_video_site_url(&self) -> Option<String> {
        match self.message_video_link()? {
            VideoLink::Site(url) => Some(url),
            VideoLink::Direct(_) => None,
        }
    }

    pub(crate) fn fetch_state_detail(&self, room: Room) {
        let target = self.state_target();
        if target.is_empty() || self.imp().state_detail_requested.replace(true) {
            return;
        }
        let Ok(event_id) = matrix_sdk::ruma::OwnedEventId::try_from(target.as_str()) else {
            return;
        };
        let obj = self.downgrade();
        glib::spawn_future_local(async move {
            let line = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::pin_preview(&room, &event_id).await
            })
            .await
            .unwrap_or_default();
            let Some(obj) = obj.upgrade() else {
                return;
            };
            // The item can point to another message by now.
            if obj.state_target() == target {
                if let Some(line) = line {
                    obj.set_state_detail(format!("“{}”", super::super::markup::one_line(&line)));
                }
            }
        });
    }

    /// Fetches an `OpenGraph` preview of the first URL once, via the homeserver's `preview_url`
    /// endpoint, then downloads its `og:image`. The homeserver fetches the page, never the client.
    pub(crate) fn fetch_url_preview(&self, room: Room) {
        // Check the URL before the guard. A message with no link drops its card.
        let now = self.message_url();
        let asked = self.imp().preview_for.borrow().clone();
        match super::preview_step(asked.as_deref(), now.as_deref()) {
            super::PreviewStep::Keep => return,
            super::PreviewStep::Release => {
                self.release_preview();
                return;
            }
            // An edit to a new link drops the old link's card.
            super::PreviewStep::Fetch if asked.is_some() => self.release_preview(),
            super::PreviewStep::Fetch => {}
        }
        let Some(url) = now else {
            return;
        };
        self.imp().preview_for.replace(Some(url.clone()));
        let answered = url.clone();
        let bundled = self
            .imp()
            .content_json
            .borrow()
            .as_deref()
            .and_then(|content| super::bundled_preview::bundled(content, &url));
        self.set_preview_state(Self::PREVIEW_PENDING);
        let obj = self.clone();
        glib::spawn_future_local(async move {
            let result = crate::support::runtime::spawn_tokio_try(async move {
                // The room can turn previews off, and the row can bind before sync reports that.
                if crate::matrix::previews_off_loaded(&room).await {
                    return Ok(None);
                }
                let client = room.client();
                // A preview that came with the message needs the homeserver only for its picture.
                if let Some(found) = bundled {
                    return Ok(Some(super::bundled_data(&client, found).await));
                }
                fetch_preview_data(&client, url).await
            })
            .await;
            // An edit changed the link in the meantime. This answer is for the old one.
            if !super::preview_applies(obj.imp().preview_for.borrow().as_deref(), &answered) {
                return;
            }
            match result {
                Ok(Some(preview)) => obj.show_preview(preview, &answered).await,
                Ok(None) => obj.set_preview_state(Self::PREVIEW_ABSENT),
                Err(error) => {
                    obj.set_preview_state(Self::PREVIEW_ABSENT);
                    tracing::debug!(%error, "url preview: fetch failed");
                }
            }
        });
    }

    // `answered` is the link this preview is for.
    async fn show_preview(&self, preview: PreviewData, answered: &str) {
        self.set_preview_url(preview.url.as_str());
        self.set_preview_title(preview.title);
        self.set_preview_description(preview.description);
        self.set_preview_state(Self::PREVIEW_READY);
        let Some(bytes) = preview.image_bytes else {
            return;
        };
        // The card draws this at 72 px. Keep no full-size `og:image`.
        let Some(paintable) = avatar::decode_paintable_capped(bytes, avatar::PREVIEW_EDGE).await
        else {
            return;
        };
        // The room's links list shows it too, under the URL this answer is for. A newer answer
        // can change the card's URL during the decode.
        super::remember_preview_image(&preview.url, &paintable);
        let asked = self.imp().preview_for.borrow().clone();
        if super::preview_applies(asked.as_deref(), answered) {
            self.set_preview_image(Some(paintable));
        }
    }

    /// SDK ID for timeline actions (react, edit, redact); `None` if the item isn't an event.
    pub(crate) fn identifier(&self) -> Option<TimelineEventItemId> {
        self.with_event(EventTimelineItem::identifier)
    }

    /// Each reaction key with the user IDs that sent it. The list length is the count.
    pub(crate) fn reactions(&self) -> Vec<(String, Vec<String>)> {
        self.with_event(|event| {
            event
                .reactions()
                .iter()
                .map(|(key, by_sender)| {
                    (
                        key.clone(),
                        by_sender.keys().map(ToString::to_string).collect(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// User IDs with a read receipt at this event. The SDK keeps only each user's latest receipt.
    pub(crate) fn read_receipts(&self) -> Vec<String> {
        self.with_event(|event| {
            event
                .read_receipts()
                .keys()
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default()
    }
}

fn media_debug_fields(
    msgtype: &MessageType,
) -> (
    &'static str,
    Option<String>,
    Option<String>,
    Option<&'static str>,
) {
    let source_kind = |source: &MediaSource| match source {
        MediaSource::Plain(_) => "plain (unencrypted)",
        MediaSource::Encrypted(_) => "encrypted",
    };
    match msgtype {
        MessageType::Image(c) => (
            "m.image",
            c.info.as_ref().and_then(|i| i.mimetype.clone()),
            Some(c.filename().to_owned()),
            Some(source_kind(&c.source)),
        ),
        MessageType::File(c) => (
            "m.file",
            c.info.as_ref().and_then(|i| i.mimetype.clone()),
            Some(c.filename().to_owned()),
            Some(source_kind(&c.source)),
        ),
        MessageType::Video(c) => (
            "m.video",
            None,
            Some(c.filename().to_owned()),
            Some(source_kind(&c.source)),
        ),
        MessageType::Audio(c) => (
            "m.audio",
            None,
            Some(c.filename().to_owned()),
            Some(source_kind(&c.source)),
        ),
        MessageType::Text(_) => ("m.text", None, None, None),
        MessageType::Notice(_) => ("m.notice", None, None, None),
        MessageType::ServerNotice(_) => ("m.server_notice", None, None, None),
        MessageType::Emote(_) => ("m.emote", None, None, None),
        _ => ("(other)", None, None, None),
    }
}

fn pretty_json(raw: &str) -> String {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| raw.to_owned())
}

/// Whether a loaded image survives a `Set` diff that refills the object. A sticker keeps it too.
/// A receipt refills the object without a revision, and nothing would fetch it again.
pub(super) const fn retains_inline_image(is_image: bool, is_sticker: bool) -> bool {
    is_image || is_sticker
}

fn declared_dims(width: Option<UInt>, height: Option<UInt>) -> Option<(i32, i32)> {
    let width = i32::try_from(u64::from(width?)).ok()?;
    let height = i32::try_from(u64::from(height?)).ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

// `body` is a shortcode that may hold a path separator. The name ends in the real file type.
fn sticker_file_name(body: &str, mimetype: Option<&str>) -> String {
    let stem: String = body
        .trim()
        .trim_matches(':')
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "sticker" } else { stem };
    let essence = mimetype.and_then(crate::domain::mime_type::essence);
    let extension = match essence.as_deref() {
        Some("image/gif") => "gif",
        Some("image/jpeg") => "jpg",
        Some("image/webp") => "webp",
        _ => "png",
    };
    format!("{stem}.{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_image_survives_repopulate() {
        assert!(retains_inline_image(true, false));
        assert!(retains_inline_image(false, true));
        assert!(!retains_inline_image(false, false));
    }

    #[test]
    fn declared_dims_need_both_axes() {
        let px = |n: u32| Some(UInt::from(n));
        assert_eq!(declared_dims(px(512), px(384)), Some((512, 384)));
        assert_eq!(declared_dims(px(512), None), None);
        assert_eq!(declared_dims(None, px(384)), None);
        assert_eq!(declared_dims(px(0), px(384)), None);
    }

    #[test]
    fn sticker_name_uses_real_type() {
        assert_eq!(sticker_file_name(":party:", None), "party.png");
        assert_eq!(sticker_file_name("wave", Some("image/gif")), "wave.gif");
        assert_eq!(sticker_file_name("wave", Some("IMAGE/GIF")), "wave.gif");
        assert_eq!(
            sticker_file_name("wave", Some("image/webp; x=y")),
            "wave.webp"
        );
        assert_eq!(
            sticker_file_name("big smile", Some("image/webp")),
            "big-smile.webp"
        );
        // A body that is only punctuation (or a path) still gives a safe name.
        assert_eq!(
            sticker_file_name("../..", Some("image/jpeg")),
            "sticker.jpg"
        );
        assert_eq!(sticker_file_name("   ", None), "sticker.png");
    }
}

#[derive(Debug, Clone)]
pub(crate) struct VideoCard {
    pub(crate) poster: Option<MediaSource>,
    /// Image size; 0 if the video doesn't say.
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(crate) duration: Option<std::time::Duration>,
    pub(crate) size: Option<u64>,
}
