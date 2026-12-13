//! Binds a [`TimelineItemObject`] onto a [`ChatRow`], with the bind and unbind entry points.

use super::*;
use crate::support::widgets::SetClass;
use std::cell::RefCell;

impl ChatRow {
    /// Binds the link-preview labels and `og:image`. The template fixes the image's size request,
    /// so a paintable binding is enough.
    pub(super) fn bind_url_preview(
        &self,
        item: &TimelineItemObject,
        bindings: &mut Vec<glib::Binding>,
    ) {
        let Some(imp) = self.built_extras() else {
            return;
        };
        bindings.push(bind(
            item,
            "preview-title",
            &*imp.url_preview_title,
            "label",
        ));
        bindings.push(bind(
            item,
            "preview-description",
            &*imp.url_preview_description,
            "label",
        ));
        bindings.push(bind_filled(
            item,
            "preview-description",
            &*imp.url_preview_description,
        ));
        bindings.push(bind(
            item,
            "preview-image",
            &*imp.url_preview_image,
            "paintable",
        ));
        bindings.push(
            // Toggle the square that reserves space, as the image inside has no size of its own.
            item.bind_property("preview-image", &*imp.url_preview_thumb, "visible")
                .transform_to(|_, image: Option<gdk::Paintable>| Some(image.is_some().to_value()))
                .sync_create()
                .build(),
        );
        let is_video_site = item.message_video_site_url().is_some();
        bindings.push(
            item.bind_property("preview-image", &*imp.video_play_overlay, "visible")
                .transform_to(move |_, image: Option<gdk::Paintable>| {
                    Some((is_video_site && image.is_some()).to_value())
                })
                .sync_create()
                .build(),
        );
    }

    // Avatar image follows the item instead of the recycled row.
    fn bind_identity(&self, item: &TimelineItemObject, bindings: &mut Vec<glib::Binding>) {
        let imp = self.imp();
        // A receipts diff sets `sender` again, so the transform reapplies the mark rule.
        bindings.push(
            item.bind_property("sender", &*imp.sender_label, "label")
                .transform_to(|binding, sender: String| {
                    let item = binding.source().and_downcast::<TimelineItemObject>()?;
                    let beside = super::refresh::mark_beside(&item);
                    Some(
                        crate::identity::header_name(&sender, &item.sender_id(), beside).to_owned(),
                    )
                })
                .sync_create()
                .build(),
        );
        bindings.push(bind(item, "sender", &*imp.avatar, "text"));
        bindings.push(bind(item, "avatar", &*imp.avatar, "custom-image"));
        bindings.push(bind(item, "subject", &*imp.state_avatar, "text"));
        bindings.push(bind(item, "avatar", &*imp.state_avatar, "custom-image"));
    }

    fn bind_body(&self, item: &TimelineItemObject, bindings: &mut Vec<glib::Binding>) {
        let imp = self.imp();
        // `refresh_dynamic` sets `body_label`, which can hold markup.
        bindings.push(bind(item, "body", &*imp.state_label, "label"));
        bindings.push(bind(
            item,
            "state-detail",
            &*imp.state_detail_label,
            "label",
        ));
        bindings.push(bind_filled(item, "state-detail", &*imp.state_detail_label));
        bindings.push(bind(item, "reply-quote", &*imp.reply_quote_label, "label"));
        bindings.push(bind_filled(item, "reply-quote", &*imp.reply_quote_label));
        // `apply_media` runs from a notify handler, and it also sets a size request.

        bindings.push(bind(item, "timestamp", &*imp.timestamp_label, "label"));
        bindings.push(bind(item, "timestamp", &*imp.divider_label, "label"));
        bindings.push(
            item.bind_property("relative-age", &*imp.timestamp_label, "tooltip-text")
                .transform_to(|binding, age: String| {
                    let item = binding.source()?.downcast::<TimelineItemObject>().ok()?;
                    Some(super::refresh::time_tooltip(&item, &age))
                })
                .sync_create()
                .build(),
        );
        bindings.push(bind(item, "gap-before", &*imp.gap_before_label, "label"));
        bindings.push(bind_filled(item, "gap-before", &*imp.gap_before_label));
    }

    fn bind_metadata(&self, item: &TimelineItemObject, bindings: &mut Vec<glib::Binding>) {
        let imp = self.imp();
        bindings.push(bind(item, "edited", &*imp.edited_label, "visible"));
        // `refresh_delete_action` sets the action-bar offers, and delete needs the room's redact
        // power.
        bindings.push(bind_kind_visible(item, &*imp.divider_label, |k| {
            matches!(
                k,
                ItemKind::DateDivider | ItemKind::UnreadDivider | ItemKind::TimelineStart
            )
        }));
        // `refresh_dynamic` sets `state_label`, `tech_summary_button` and `header_box` (grouping).
        bindings.push(bind_kind_visible(item, &*imp.body_label, is_message_kind));
        bindings.push(bind_filled(item, "utd-help", &*imp.utd_help_button));
        bindings.push(bind(item, "utd-help", &*imp.utd_help_button, "label"));
        bindings.push(bind_kind_visible(item, self, |k| k != ItemKind::Other));
    }

    // One signal per kind of change. A receipt rebuilds only the avatars and a reaction only
    // the chips, and only a content revision rebinds the body.
    fn connect_item_handlers(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let handler =
            item.connect_revision_notify(weak!(self as row, move |item| row.refresh_content(item)));
        imp.item_handlers.revision.replace(Some(handler));
        let receipts_handler =
            item.connect_receipts_revision_notify(weak!(self as row, move |item| {
                row.rebuild_receipts(&item.read_receipts());
                row.refresh_announcement(item);
            }));
        imp.item_handlers.receipts.replace(Some(receipts_handler));
        let stalled_handler = item.connect_send_stalled_notify(weak!(self as row, move |item| {
            row.refresh_send_status(item);
            row.refresh_announcement(item);
        }));
        imp.item_handlers.stalled.replace(Some(stalled_handler));
        // An upload tick moves only the bar and skips `revision`.
        let upload_handler =
            item.connect_upload_permille_notify(
                weak!(self as row, move |item| row.refresh_upload(item))
            );
        imp.item_handlers.upload.replace(Some(upload_handler));
        let reactions_handler =
            item.connect_reactions_revision_notify(weak!(self as row, move |item| {
                row.rebuild_reactions(&item.reactions());
                row.refresh_announcement(item);
            }));
        imp.item_handlers.reactions.replace(Some(reactions_handler));
        // The card reserves its height when the fetch starts, so the result doesn't grow the row.
        self.apply_preview_slot(item);
        let preview_handler =
            item.connect_preview_state_notify(
                weak!(self as row, move |item| row.apply_preview_slot(item))
            );
        imp.item_handlers.preview.replace(Some(preview_handler));
        // The grouping pass can add a break above a bound row, which changes its top spacing.
        let gap_handler = item
            .connect_gap_before_notify(weak!(self as row, move |item| row.apply_row_spacing(item)));
        imp.item_handlers.gap.replace(Some(gap_handler));
        self.apply_reply_target(item);
        let reply_target_handler = item
            .connect_reply_target_notify(
                weak!(self as row, move |item| row.apply_reply_target(item))
            );
        imp.item_handlers
            .reply_target
            .replace(Some(reply_target_handler));
        let offers = [
            item.connect_kind_notify(
                weak!(self as row, move |item| row.refresh_delete_action(item))
            ),
            item.connect_can_edit_notify(
                weak!(self as row, move |item| row.refresh_delete_action(item))
            ),
        ];
        imp.item_handlers.offers.replace(offers.into());
    }

    fn apply_reply_target(&self, item: &TimelineItemObject) {
        self.set_class("reply-target", item.reply_target());
    }

    // Fetches avatar, media and link preview, and each skips what has loaded or doesn't apply.
    fn bind_media(&self, item: &TimelineItemObject, room: Option<Room>) {
        let Some(room) = room else {
            return;
        };
        let imp = self.imp();
        imp.own_user_id
            .replace(room.own_user_id().as_str().to_owned());
        imp.room.replace(Some(room.clone()));
        self.sync_earlier_link(item.kind() == crate::models::ItemKind::TimelineStart);
        item.fetch_avatar(room.clone());
        item.gate_video(&room);
        if crate::settings::IMAGE_AUTOLOAD_ENABLED.get() {
            item.fetch_media(room.clone());
        }
        if crate::chat::link_preview::previews_allowed(&room) {
            item.fetch_url_preview(room.clone());
        }
        item.fetch_state_detail(room.clone());
        self.fetch_moderation_power(&room, item);
    }

    pub(crate) fn bind_item(&self, item: &TimelineItemObject, room: Option<Room>) {
        let imp = self.imp();
        // Must precede the body build, which reads power for polls and reactions.
        if let Some(room) = &room {
            imp.power.enter(room.room_id().as_str());
        }
        // Reset reaction keys and re-hide spoilers for the new event. Keep `receipts`. With equal
        // receipts `rebuild_receipts` does nothing and loaded avatars stay.
        imp.reaction_keys.replace(None);
        imp.spoilers_revealed.set(false);
        item.note_row_bound(true);
        if let Some(previous) = imp.counted_item.replace(Some(item.clone())) {
            previous.note_row_bound(false);
        }
        {
            let mut bindings = imp.bindings.borrow_mut();
            self.bind_identity(item, &mut bindings);
            self.bind_body(item, &mut bindings);
            self.bind_metadata(item, &mut bindings);
            self.bind_url_preview(item, &mut bindings);
        }

        self.bind_media(item, room);

        self.refresh_dynamic(item);
        self.connect_item_handlers(item);

        // A bare height-for-width image measures 0 in a list row and needs a size request.
        self.apply_media_now(item);
        let media_handler = item.connect_media_image_notify(weak!(self as row, move |item| {
            row.refresh_media(item);
            row.fire(RowAction::MediaLoaded);
        }));
        imp.item_handlers.media.replace(Some(media_handler));
        // Failure, retry, wait and hidden-image states leave `media-image` unchanged.
        let refresh = |row: &ChatRow| {
            weak!(row, move |item: &TimelineItemObject| row
                .refresh_media(item))
        };
        imp.item_handlers
            .media_failed
            .replace(Some(item.connect_media_failed_notify(refresh(self))));
        imp.item_handlers
            .media_deferred
            .replace(Some(item.connect_media_deferred_notify(refresh(self))));
        imp.item_handlers
            .media_hidden
            .replace(Some(item.connect_media_hidden_notify(weak!(
                self as row,
                move |item| {
                    row.refresh_media(item);
                    row.refresh_video_gate(item);
                }
            ))));
    }

    pub(crate) fn unbind_item(&self, item: &TimelineItemObject) {
        if let Some(counted) = self.imp().counted_item.take() {
            counted.note_row_bound(false);
        }
        self.pause_media();
        self.close_name_card();
        for binding in self.imp().bindings.borrow_mut().drain(..) {
            binding.unbind();
        }
        self.unfollow_scroll();
        for handler in self.imp().item_handlers.take_all() {
            item.disconnect(handler);
        }
        // A pooled row must not hold its last item or textures, or the store can't free them.
        self.imp().bound_item.replace(None);
        // The next bind, even to this same message, is a new one. The poster and the image are gone
        // and the streams are paused.
        self.imp().item_id.replace(None);
        self.imp().loading_playback.set(false);
        self.imp().sticker_upload.set(false);
        self.imp().link_video_url.replace(String::new());
        // Drop the downloaded copy too: the next item's empty URL reads as unchanged.
        self.drop_link_video_file();
        if let Some(x) = self.built_extras() {
            x.media_picture.set_paintable(gdk::Paintable::NONE);
            x.media_poster.set_paintable(gdk::Paintable::NONE);
            x.url_preview_image.set_paintable(gdk::Paintable::NONE);
        }
        self.imp().avatar.set_custom_image(gdk::Paintable::NONE);
        self.remove_css_class("just-arrived");
    }
}

fn bind(
    item: &TimelineItemObject,
    source: &str,
    target: &impl IsA<glib::Object>,
    prop: &str,
) -> glib::Binding {
    item.bind_property(source, target, prop)
        .sync_create()
        .build()
}

fn bind_filled(
    item: &TimelineItemObject,
    source: &str,
    target: &impl IsA<gtk::Widget>,
) -> glib::Binding {
    item.bind_property(source, target, "visible")
        .transform_to(|_, text: String| Some(!text.is_empty()))
        .sync_create()
        .build()
}

/// `notify::*` handlers on the bound item, disconnected on unbind.
#[derive(Default)]
pub(crate) struct ItemHandlers {
    revision: RefCell<Option<glib::SignalHandlerId>>,
    receipts: RefCell<Option<glib::SignalHandlerId>>,
    reactions: RefCell<Option<glib::SignalHandlerId>>,
    stalled: RefCell<Option<glib::SignalHandlerId>>,
    upload: RefCell<Option<glib::SignalHandlerId>>,
    // `kind` and `can-edit`, which set the offers of the action bar.
    offers: RefCell<Vec<glib::SignalHandlerId>>,
    preview: RefCell<Option<glib::SignalHandlerId>>,
    gap: RefCell<Option<glib::SignalHandlerId>>,
    reply_target: RefCell<Option<glib::SignalHandlerId>>,
    media: RefCell<Option<glib::SignalHandlerId>>,
    media_failed: RefCell<Option<glib::SignalHandlerId>>,
    media_deferred: RefCell<Option<glib::SignalHandlerId>>,
    media_hidden: RefCell<Option<glib::SignalHandlerId>>,
}

impl ItemHandlers {
    fn take_all(&self) -> Vec<glib::SignalHandlerId> {
        [
            &self.revision,
            &self.receipts,
            &self.reactions,
            &self.stalled,
            &self.upload,
            &self.preview,
            &self.gap,
            &self.reply_target,
            &self.media,
            &self.media_failed,
            &self.media_deferred,
            &self.media_hidden,
        ]
        .into_iter()
        .filter_map(RefCell::take)
        .chain(self.offers.take())
        .collect()
    }
}
