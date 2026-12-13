//! Media actions of a row: open a link, save, hand off, add to stickers, open the viewer, play.

use super::super::*;

thread_local! {
    // Attachments being downloaded for Open in Another App, keyed by room and URI. Kept here, not
    // on the row: a recycled row binds another message. A forwarded file keeps its own key.
    static OPENING: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::default();
}

fn opening_key(room_id: &str, mxc: &str) -> String {
    format!("{room_id} {mxc}")
}

impl super::super::ChatRow {
    /// Video sites play in the row, other links open in the browser. The URL comes from the item.
    pub(in crate::chat::row) fn open_preview_link(&self) {
        let url = self
            .imp()
            .bound_item
            .borrow()
            .as_ref()
            .map(TimelineItemObject::preview_url)
            .unwrap_or_default();
        if !url.is_empty() {
            self.watch_site_video(&url);
        }
    }

    /// Plays a `YouTube` or Vimeo link in its official player, in the row. A build without the
    /// player, the low performance mode, and any other link open in the browser.
    pub(in crate::chat::row) fn watch_site_video(&self, url: &str) {
        // The media settings can hide the video. The browser takes it until they show it, and a
        // click waits while they are not known.
        #[cfg(feature = "web-embed")]
        if let Some(video) = crate::domain::video_site::site_video(url)
            .filter(|_| !crate::support::performance::active())
        {
            use crate::domain::media_preview::Gate;
            match self.media_gate() {
                Gate::Waiting => return,
                Gate::Open => {
                    self.embed_site_video(&video, url);
                    return;
                }
                Gate::NeedsShow => {}
            }
        }
        self.open_uri(url);
    }

    // A row with no message has nothing to hide, and one with no room can't read the settings.
    #[cfg(feature = "web-embed")]
    fn media_gate(&self) -> crate::domain::media_preview::Gate {
        use crate::domain::media_preview::Gate;
        let imp = self.imp();
        let item = imp.bound_item.borrow().clone();
        let room = imp.room.borrow().clone();
        match (item, room) {
            (None, _) => Gate::Open,
            (Some(item), Some(room)) => item.media_gate(&room),
            (Some(_), None) => Gate::Waiting,
        }
    }

    // A message with no video the settings can hide plays at once.
    fn video_may_play(&self) -> bool {
        let imp = self.imp();
        let item = imp.bound_item.borrow().clone();
        let room = imp.room.borrow().clone();
        item.is_none_or(|item| item.video_may_play(room.as_ref()))
    }

    pub(in crate::chat) fn stop_embed(&self) {
        let Some(widget) = self.imp().link_embed.take() else {
            return;
        };
        #[cfg(feature = "web-embed")]
        super::super::embed::close(&widget);
        self.extras().link_video_slot.remove(&widget);
    }

    /// Pauses sounds and animations in place. The video site player can't pause and is removed.
    pub(in crate::chat) fn pause_media(&self) {
        let imp = self.imp();
        for video in [imp.media_video.get(), imp.link_video.get()]
            .into_iter()
            .flatten()
        {
            video.pause();
        }
        if let Some(stream) = imp
            .media_audio
            .get()
            .and_then(gtk::MediaControls::media_stream)
        {
            stream.pause();
        }
        if let Some(stream) = imp
            .media_voice
            .get()
            .and_then(super::super::voice::Player::stream)
        {
            stream.pause();
        }
        self.stop_embed();
    }

    /// A Matrix URI opens in Breve (profile, room or join offer). Other URIs go to the system
    /// handler (through the portal in the Flatpak). A scheme other than web or mail asks first.
    pub(in crate::chat::row) fn open_uri(&self, uri: &str) {
        match crate::domain::matrix_uri::parse(uri) {
            Some(crate::domain::matrix_uri::Target::User(user)) => {
                let Some(room) = self.imp().room.borrow().clone() else {
                    return;
                };
                crate::new_conversation::present_profile(
                    self,
                    &room.client(),
                    user.as_str(),
                    Some(room),
                );
            }
            Some(_) => crate::application::open_matrix_uri(uri),
            None => crate::support::uri::open_link_from(self, uri),
        }
    }

    /// Asks where to save, then downloads. The sender's file name is reduced to a bare name, which
    /// keeps it inside the chosen directory.
    pub(in crate::chat::row) fn save_media(&self) {
        let (Some((source, name)), Some(room)) = (
            self.imp().media.borrow().clone(),
            self.imp().room.borrow().clone(),
        ) else {
            return;
        };
        let parent = self.root().and_downcast::<gtk::Window>();
        crate::support::files::ask_save(
            parent.as_ref(),
            &gettextrs::gettext("Save attachment"),
            &crate::room_files::save_name(&name),
            weak!(self as row, move |chosen| download_media_to(
                &row,
                room.clone(),
                source,
                chosen
            )),
        );
    }

    /// Opens the attachment from the private media cache, and the next start empties the cache.
    pub(in crate::chat::row) fn open_media_externally(&self) {
        self.hand_media_over();
    }

    // Both actions share the downloaded file and the guard against a second click.
    fn hand_media_over(&self) {
        let (Some((source, name)), Some(room)) = (
            self.imp().media.borrow().clone(),
            self.imp().room.borrow().clone(),
        ) else {
            return;
        };
        // A second click during the download does nothing, even on a recycled or another row.
        let key = opening_key(
            room.room_id().as_str(),
            crate::matrix::source_mxc(&source).as_str(),
        );
        if !OPENING.with_borrow_mut(|opening| opening.insert(key.clone())) {
            return;
        }
        let row = self.downgrade();
        glib::spawn_future_local(async move {
            let path = crate::chat::media::download_to_cache(room, source, name).await;
            OPENING.with_borrow_mut(|opening| opening.remove(&key));
            let Some(row) = row.upgrade() else {
                return;
            };
            match path {
                Some(path) => crate::chat::open_in_system_app(&row, &path),
                None => crate::support::widgets::toast_near(
                    &row,
                    &gettextrs::gettext("Breve couldn't open this attachment"),
                ),
            }
        });
    }

    pub(in crate::chat) fn bound_weak(&self) -> glib::WeakRef<crate::models::TimelineItemObject> {
        let weak = glib::WeakRef::new();
        weak.set(self.imp().bound_item.borrow().as_ref());
        weak
    }

    pub(super) fn is_bound_to_weak(
        &self,
        item: &glib::WeakRef<crate::models::TimelineItemObject>,
    ) -> bool {
        let item = item.upgrade();
        item.is_some() && *self.imp().bound_item.borrow() == item
    }

    /// Works in an encrypted room: the bytes upload again as plain media.
    pub(in crate::chat::row) fn add_image_to_stickers(&self) {
        let (Some((source, name)), Some(room)) = (
            self.imp().media.borrow().clone(),
            self.imp().room.borrow().clone(),
        ) else {
            return;
        };
        if self.imp().sticker_upload.replace(true) {
            return;
        }
        // Weak across the download and the upload, to let a closed conversation free its row. The
        // sticker still goes into the pack.
        let row = self.downgrade();
        let bound = self.bound_weak();
        glib::spawn_future_local(async move {
            let result = upload_as_sticker(room, source, name).await;
            if let Err(error) = &result {
                tracing::warn!(%error, "failed to add image as sticker");
            } else {
                tracing::info!("added image to personal sticker pack");
            }
            let Some(row) = row.upgrade() else {
                return;
            };
            if row.is_bound_to_weak(&bound) {
                row.imp().sticker_upload.set(false);
            }
            let words = if result.is_ok() {
                gettextrs::gettext("Added to stickers")
            } else {
                gettextrs::gettext("Breve couldn't add this image to your stickers")
            };
            crate::support::widgets::toast_near(&row, &words);
        });
    }

    /// Details open in the viewer's details pane for a sent image or video, else in a dialog.
    pub(in crate::chat) fn show_details(&self) {
        let imp = self.imp();
        let item = imp.bound_item.borrow().clone();
        let (Some(file), Some(room)) = (
            item.as_ref().and_then(TimelineItemObject::room_file),
            imp.room.borrow().clone(),
        ) else {
            return;
        };
        let Some(event_id) = file
            .event_id
            .clone()
            .filter(|_| crate::chat::in_viewer(&file))
        else {
            crate::dialogs::attachment_details::present(self, &room, &file);
            return;
        };
        let (picture, video) = match file.kind {
            crate::matrix::FileKind::Video => {
                let video = imp.media_video.get().and_then(crate::player::Player::file);
                if let Some(player) = imp.media_video.get() {
                    player.pause();
                }
                (None, video)
            }
            _ => (self.extras().media_picture.paintable(), None),
        };
        crate::chat::present_room_viewer(
            self,
            room,
            crate::chat::ViewerStart {
                event_id,
                image_paintable: picture,
                video,
                title: file.file_name,
                details: true,
            },
        );
    }

    /// Opens the playing video in the viewer among the room's media, and the row stops (one sound).
    pub(in crate::chat) fn enlarge_media(&self) {
        let imp = self.imp();
        let (Some(video), Some(room)) = (imp.media_video.get(), imp.room.borrow().clone()) else {
            return;
        };
        let Some(file) = video.file() else {
            return;
        };
        let event_id = imp
            .bound_item
            .borrow()
            .as_ref()
            .map(TimelineItemObject::event_id)
            .unwrap_or_default();
        video.pause();
        let title = imp
            .media
            .borrow()
            .as_ref()
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        crate::chat::present_room_viewer(
            self,
            room,
            crate::chat::ViewerStart {
                event_id,
                image_paintable: None,
                video: Some(file),
                title,
                details: false,
            },
        );
    }

    /// Viewer file actions run on the row and use the sent media, not the frame on screen.
    pub(in crate::chat) fn open_media_viewer(&self) {
        let imp = self.imp();
        let Some(paintable) = self.extras().media_picture.paintable() else {
            return;
        };
        let title = imp
            .media
            .borrow()
            .as_ref()
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        let event_id = imp
            .bound_item
            .borrow()
            .as_ref()
            .map(TimelineItemObject::event_id)
            .filter(|id| !id.is_empty());
        let room = imp.room.borrow().clone();
        // A sent image opens among the room's images. A local echo has no event ID to look up yet.
        let viewer = if let (Some(event_id), Some(room)) = (event_id, room) {
            crate::chat::present_room_viewer(
                self,
                room,
                crate::chat::ViewerStart {
                    event_id,
                    image_paintable: Some(paintable),
                    video: None,
                    title,
                    details: false,
                },
            )
        } else {
            let save_row = self.downgrade();
            let open_row = self.downgrade();
            crate::chat::present_image_viewer(
                self,
                &paintable,
                &title,
                crate::chat::ViewerActions {
                    save: Some(Box::new(move || {
                        if let Some(row) = save_row.upgrade() {
                            row.save_media();
                        }
                    })),
                    open_external: Some(Box::new(move || {
                        if let Some(row) = open_row.upgrade() {
                            row.open_media_externally();
                        }
                    })),
                },
            )
        };
        // The viewer shares the paintable. It starts a paused animation and pauses it again on
        // close, and the badge refreshes at both ends.
        self.refresh_animation_badge();
        viewer.connect_unrealize(weak!(self as row, move |_| row.refresh_animation_badge()));
    }

    pub(in crate::chat) fn toggle_animation(&self) {
        let Some(animation) = self
            .extras()
            .media_picture
            .paintable()
            .and_downcast::<crate::models::AnimatedPaintable>()
        else {
            return;
        };
        animation.set_playing(!animation.is_playing());
        self.imp().animation_pinned.set(true);
        self.refresh_animation_badge();
    }

    /// Plays the animation while the pointer is on the image (`entered`). `enabled` comes from
    /// [`crate::chat::media::hover_drives_animation`]. Hover leaves a pinned animation alone.
    pub(in crate::chat) fn apply_hover_animation(&self, entered: bool, enabled: bool) {
        if !enabled || self.imp().animation_pinned.get() {
            return;
        }
        let Some(animation) = self
            .extras()
            .media_picture
            .paintable()
            .and_downcast::<crate::models::AnimatedPaintable>()
        else {
            return;
        };
        animation.set_playing(entered);
        self.refresh_animation_badge();
    }

    pub(in crate::chat) fn refresh_animation_badge(&self) {
        let Some(x) = self.built_extras() else {
            return;
        };
        match x.media_picture.paintable() {
            Some(paintable) => {
                super::super::media::set_animation_badge(&x.media_animation_play, &paintable);
            }
            None => x.media_animation_play.set_visible(false),
        }
    }

    pub(in crate::chat::row) fn play_media(&self) {
        let (Some((source, name)), Some(room)) = (
            self.imp().media.borrow().clone(),
            self.imp().room.borrow().clone(),
        ) else {
            return;
        };
        if !self.video_may_play() {
            return;
        }
        if self.imp().loading_playback.replace(true) {
            return;
        }
        let clicked = self.imp().bound_item.borrow().clone();
        self.extras().play_button.set_sensitive(false);
        let badge = self.extras().media_poster_play.get();
        if badge.is_visible() {
            badge.set_sensitive(false);
            badge.set_child(Some(&adw::Spinner::new()));
        }
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let path = crate::chat::media::download_to_cache(room, source, name).await;
            let Some(row) = weak.upgrade() else {
                return;
            };
            let imp = row.imp();
            // A recycled row shows another message now, and plays nothing. Its bind cleared the
            // flag, and the flag belongs to its own message.
            if *imp.bound_item.borrow() != clicked {
                return;
            }
            imp.loading_playback.set(false);
            let Some(path) = path else {
                row.extras().play_button.set_sensitive(true);
                row.extras().media_poster_play.set_sensitive(true);
                row.extras()
                    .media_poster_play
                    .set_icon_name("media-playback-start-symbolic");
                row.voice_load_failed();
                crate::support::widgets::toast_near(
                    &row,
                    &gettextrs::gettext("Breve can't get this file"),
                );
                return;
            };
            let file = gio::File::for_path(&path);
            let (voice, audio) = imp
                .bound_item
                .borrow()
                .as_ref()
                .map_or((false, false), |item| {
                    (item.voice_shape().is_some(), item.is_audio())
                });
            if voice {
                row.play_voice(&file);
            } else if audio {
                crate::chat::row::video::play_audio(
                    &row.extras().media_video_slot,
                    &imp.media_audio,
                    &file,
                );
            } else {
                crate::chat::row::video::play(
                    &row.extras().media_video_slot,
                    &imp.media_video,
                    &file,
                    Some("row.open-media"),
                    Some("row.enlarge-media"),
                );
            }
            row.extras().play_button.set_visible(false);
            row.extras().media_poster_frame.set_visible(false);
        });
    }

    fn show_poster(&self, poster: &gdk::Paintable) {
        let x = self.extras();
        x.media_poster.set_paintable(Some(poster));
        crate::chat::row::video::fit_paintable(&x.media_poster_frame, &*x.media_poster, poster);
    }

    /// A failure leaves the play badge over an empty frame. The item keeps the decoded poster.
    pub(in crate::chat::row) fn fetch_video_poster(
        &self,
        item: &TimelineItemObject,
        source: MediaSource,
    ) {
        use matrix_sdk::media::UniqueKey;

        let key = source.unique_key();
        if let Some(poster) = item.cached_poster(&key) {
            self.show_poster(&poster);
            return;
        }
        // The poster is sender-chosen content, like an inline image.
        if !crate::settings::IMAGE_AUTOLOAD_ENABLED.get() {
            return;
        }
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        if !item.poster_shown(&room) {
            return;
        }
        let item = item.clone();
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let request = MediaRequestParameters {
                source,
                format: MediaFormat::File,
            };
            // The image gate joins equal fetches and respects a busy origin.
            let bytes = crate::support::runtime::spawn_tokio(async move {
                crate::models::fetch_image(&room.client(), &request).await
            })
            .await
            .unwrap_or_default();
            let Some(bytes) = bytes else {
                return;
            };
            if let Some(paintable) = crate::models::decode_paintable(bytes).await {
                item.store_poster(key, paintable.clone());
                let row = weak.upgrade();
                if let Some(row) =
                    row.filter(|row| row.imp().bound_item.borrow().as_ref() == Some(&item))
                {
                    row.show_poster(&paintable);
                }
            }
        });
    }

    /// Downloads a direct video URL to the media cache, then plays it inline. GTK reads files via
    /// GIO, which can't read an `https` URL, so the bytes come first. A recycled row plays nothing.
    pub(in crate::chat::row) fn play_link_video(&self) {
        let url = self.imp().link_video_url.borrow().clone();
        if url.is_empty() || !self.video_may_play() {
            return;
        }
        self.extras().link_video_play.set_sensitive(false);
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let address = url.clone();
            let bytes = crate::support::runtime::spawn_tokio_try(async move {
                crate::support::net::fetch_video(&address).await
            })
            .await;
            let path = match bytes {
                Ok(bytes) => {
                    crate::chat::media::write_media_copy_async(link_file_name(&url), bytes).await
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to download linked video");
                    None
                }
            };
            let row = weak.upgrade();
            let current = row
                .as_ref()
                .is_some_and(|row| *row.imp().link_video_url.borrow() == url);
            let (Some(row), true) = (row, current) else {
                if let Some(path) = path {
                    crate::logging::warn_err(
                        "failed to remove video copy",
                        crate::support::files::remove_if_present(&path),
                    );
                }
                return;
            };
            let imp = row.imp();
            row.extras().link_video_play.set_sensitive(true);
            let Some(path) = path else {
                crate::support::widgets::toast_near(
                    &row,
                    &gettextrs::gettext("Breve can't get this video"),
                );
                return;
            };
            let file = gio::File::for_path(&path);
            row.drop_link_video_file();
            imp.link_video_file.replace(Some(path));
            crate::chat::row::video::play(
                &row.extras().link_video_slot,
                &imp.link_video,
                &file,
                None,
                None,
            );
            row.extras().link_video_play.set_visible(false);
        });
    }
}

impl ChatRow {
    /// Deletes the downloaded copy of a linked video. A stream that still reads it keeps the open
    /// file until it is retired.
    pub(in crate::chat::row) fn drop_link_video_file(&self) {
        if let Some(path) = self.imp().link_video_file.take() {
            crate::logging::warn_err(
                "failed to remove video copy",
                crate::support::files::remove_if_present(&path),
            );
        }
    }
}

fn link_file_name(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|url| url.path_segments()?.next_back().map(str::to_owned))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "video.mp4".to_owned())
}

#[cfg(test)]
mod poster_tests;

async fn upload_as_sticker(
    room: matrix_sdk::Room,
    source: matrix_sdk::ruma::events::room::MediaSource,
    name: String,
) -> Result<(), String> {
    let bytes = crate::chat::download_media_bytes(room.clone(), source).await?;
    let path = std::path::Path::new(&name);
    let mime = crate::matrix::media::mime_of(path, &bytes)
        .parse()
        .unwrap_or(mime::IMAGE_PNG);
    let dims = crate::models::image_size(&bytes).await;
    let body = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("sticker")
        .to_owned();
    let client = room.client();
    crate::support::runtime::spawn_tokio_try(async move {
        crate::chat::stickers::add_personal_sticker(&client, body, mime, bytes, dims).await
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::link_file_name;

    #[test]
    fn video_link_name_from_url() {
        assert_eq!(
            link_file_name("https://example.org/clips/cat.webm?t=3"),
            "cat.webm"
        );
        assert_eq!(link_file_name("https://example.org/"), "video.mp4");
        assert_eq!(link_file_name("not an address"), "video.mp4");
    }

    #[test]
    fn opening_key_differs_per_room() {
        let mxc = "mxc://example.org/file";
        assert_ne!(
            super::opening_key("!a:example.org", mxc),
            super::opening_key("!b:example.org", mxc)
        );
    }
}
