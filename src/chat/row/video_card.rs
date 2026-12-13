//! Video card in a row. Before play it shows poster, length and size, or Show if settings hide it.

use super::*;

impl ChatRow {
    /// A video shows its card with the poster (else a dark frame), length and size. Audio gets the
    /// flat button, and voice messages draw a waveform.
    pub(super) fn refresh_media_card(
        &self,
        item: &TimelineItemObject,
        x: &extras::imp::ChatRowExtras,
    ) {
        let card = item.video_card();
        let voice = item.voice_shape();
        x.play_button
            .set_visible(item.is_playable_media() && card.is_none() && voice.is_none());
        x.play_button.set_sensitive(true);
        // The badge waits while the settings are unknown, and they bind the row again.
        x.media_poster_play
            .set_sensitive(!item.video_waits(self.imp().room.borrow().as_ref()));
        x.media_poster_play
            .set_icon_name("media-playback-start-symbolic");
        if let Some(shape) = voice {
            self.show_voice(shape);
        }
        if let Some(card) = card {
            super::video::fit_in(
                &x.media_poster_frame,
                &*x.media_poster,
                card.width,
                card.height,
            );
            // An overlay takes its width from its image, and an empty one collapses the card. The
            // placeholder keeps the card, play button and corner in the box until a poster loads.
            if x.media_poster.paintable().is_none() {
                x.media_poster
                    .set_paintable(Some(&super::video::placeholder(card.width, card.height)));
            }
            let meta = super::video::video_card_label(card.duration, card.size);
            x.media_poster_meta.set_label(&meta);
            x.media_poster_meta.set_visible(!meta.is_empty());
            x.media_poster_frame.set_visible(!item.media_hidden());
            if let Some(source) = card.poster {
                self.fetch_video_poster(item, source);
            }
        }
    }

    /// A click on Show opens the card and loads the poster, and settings that hide media close it
    /// again. A playing video stays as it is: play needs an open gate.
    pub(in crate::chat) fn refresh_video_gate(&self, item: &TimelineItemObject) {
        let Some(x) = self.built_extras() else {
            return;
        };
        let shown = !item.media_hidden();
        if let Some(card) = item.video_card() {
            x.media_poster_frame.set_visible(shown);
            if let (true, Some(source)) = (shown, card.poster) {
                self.fetch_video_poster(item, source);
            }
        }
        let waiting = self.imp().link_video_url.borrow().is_empty()
            || self.imp().link_video_file.borrow().is_some();
        x.link_video_play.set_visible(shown && !waiting);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_poster_has_player_size() {
        skip_without_gtk!();
        let empty = super::super::video::placeholder(0, 0);
        let (width, height) = super::super::video::player_size(16, 9);
        assert_eq!(
            (empty.intrinsic_width(), empty.intrinsic_height()),
            (width, height)
        );
        assert!(width > 0 && height > 0);
    }
}
