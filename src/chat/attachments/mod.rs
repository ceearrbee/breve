//! Attachment intake for the composer.
//! The chooser, paste and drop all stage their files and end in the one confirm dialog.

use super::*;

mod confirm;
mod confirm_keys;
mod crop_staged;
mod playback;
mod spool;
pub(super) mod staged;
mod trim_staged;

use crate::support::widgets::SetClass;
use staged::{best_clipboard_mime, clipboard_extension, stage};
pub(super) use staged::{ConfirmTarget, Source, Staged};

impl super::ChatView {
    /// Images and video send inline by MIME type, and anything else sends as a file card.
    pub(super) fn pick_attachment(&self, kind: AttachKind) {
        self.imp().attach_button.popdown();
        let parent = self.root().and_downcast::<gtk::Window>();
        crate::support::files::ask_open(
            parent.as_ref(),
            &gettextrs::gettext(kind.title()),
            &kind.kinds(),
            true,
            weak!(self as view, move |chosen| view
                .stage_chosen_and_confirm(chosen)),
        );
    }

    pub(super) fn set_drop_active(&self, active: bool) {
        self.imp().drop_revealer.set_reveal_child(active);
        self.set_class("drop-target", active);
    }

    /// Reads size and type on the blocking pool, as a portal or network file can be slow.
    pub(super) fn stage_and_confirm(&self, paths: Vec<std::path::PathBuf>) {
        let view = self.downgrade();
        glib::spawn_future_local(async move {
            let staged = crate::support::runtime::spawn_blocking_tokio(move || stage(paths)).await;
            // Tabs can close during a slow read, so this skips the dialog then.
            let (Ok(batch), Some(view)) = (
                staged,
                view.upgrade().filter(crate::support::widgets::shown),
            ) else {
                return;
            };
            view.confirm_and_send_attachments(batch);
        });
    }

    /// Handles files dropped on this room's roster row and confirms like a drop on the timeline.
    pub(crate) fn attach_dropped(&self, chosen: Vec<crate::support::files::Chosen>) {
        if self.refuses_sends() {
            self.toast(&gettextrs::gettext(
                "You can't send a file to this conversation",
            ));
            return;
        }
        self.stage_chosen_and_confirm(chosen);
    }

    /// Document-portal files have no local path, so GIO copies them to the media cache first.
    pub(super) fn stage_chosen_and_confirm(&self, chosen: Vec<crate::support::files::Chosen>) {
        if chosen.iter().all(|one| one.local_path().is_some()) {
            let paths = chosen
                .iter()
                .filter_map(|one| one.local_path().map(std::path::Path::to_path_buf))
                .collect();
            self.stage_and_confirm(paths);
            return;
        }
        let view = self.downgrade();
        glib::spawn_future_local(async move {
            let (paths, refusal) = crate::support::files::readable_paths(chosen).await;
            let Some(view) = view.upgrade().filter(crate::support::widgets::shown) else {
                return;
            };
            if let Some(why) = refusal {
                crate::support::widgets::toast_near(&view, &why.message());
            }
            if paths.is_empty() {
                return;
            }
            view.stage_and_confirm(paths);
        });
    }

    /// Returns `false` when the clipboard has no image or files. The caller pastes text instead.
    pub(super) fn try_paste_image(&self) -> bool {
        let clipboard = self.clipboard();
        let formats = clipboard.formats();
        let names = formats.mime_types();
        let offered: Vec<&str> = names.iter().map(glib::GString::as_str).collect();

        // Raw bytes go first, as the texture path re-encodes to PNG and loses GIF animation.
        if let Some(mime) = best_clipboard_mime(&offered) {
            self.paste_clipboard_bytes(&clipboard, mime);
            return true;
        }
        if formats.contains_type(gdk::Texture::static_type()) {
            self.paste_clipboard_texture(&clipboard);
            return true;
        }
        if formats.contains_type(gdk::FileList::static_type()) {
            self.paste_clipboard_files(&clipboard);
            return true;
        }
        false
    }

    fn paste_clipboard_bytes(&self, clipboard: &gdk::Clipboard, mime: &'static str) {
        let stamp = self.imp().compose_generation.current();
        clipboard.read_async(
            &[mime],
            glib::Priority::DEFAULT,
            gio::Cancellable::NONE,
            weak!(self as view, move |result| match result {
                Ok((stream, _)) => view.spool_paste_stream(stream, mime, stamp),
                Err(error) => {
                    tracing::warn!(%error, "failed to read picture from clipboard");
                    view.paste_failed();
                }
            }),
        );
    }

    /// On screen, and `stamp` (`compose_generation` taken before the wait) is still current.
    pub(in crate::chat) fn still_composing(&self, stamp: u64) -> bool {
        crate::support::widgets::shown(self) && self.imp().compose_generation.is_current(stamp)
    }

    // Falls back to the texture path on an empty stream, for sources that offer a MIME type
    // they can't deliver.
    fn spool_paste_stream(&self, stream: gio::InputStream, mime: &'static str, stamp: u64) {
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let read = spool::spool(
                &stream,
                crate::support::files::CHOSEN_BUDGET,
                spool::PASTE_STALL,
            )
            .await;
            let Some(view) = weak.upgrade() else {
                return;
            };
            let bytes = match read {
                Ok(bytes) => bytes,
                Err(spool::SpoolStop::TooLarge) => {
                    crate::support::widgets::toast_near(
                        &view,
                        &gettextrs::gettext("The pasted file is too large"),
                    );
                    return;
                }
                Err(spool::SpoolStop::Failed(error)) => {
                    tracing::warn!(%error, "clipboard stream stopped");
                    view.paste_failed();
                    return;
                }
                Err(spool::SpoolStop::Silent) => {
                    tracing::warn!("clipboard source stopped sending data");
                    view.paste_failed();
                    return;
                }
            };
            if !view.still_composing(stamp) {
                return;
            }
            if bytes.is_empty() {
                view.paste_clipboard_texture(&view.clipboard());
                return;
            }
            drop(view);
            let name = format!("pasted-image.{}", clipboard_extension(mime));
            let size = bytes.len() as u64;
            let path = write_media_temp_async(name.clone(), bytes).await;
            let Some(view) = weak.upgrade().filter(|view| view.still_composing(stamp)) else {
                return;
            };
            let Some(path) = path else {
                view.paste_failed();
                return;
            };
            view.confirm_and_send_attachments(vec![Staged {
                source: Source::File(path),
                mime: mime.to_owned(),
                name,
                size,
            }]);
        });
    }

    fn paste_clipboard_texture(&self, clipboard: &gdk::Clipboard) {
        clipboard.read_texture_async(
            gio::Cancellable::NONE,
            weak!(self as view, move |result| match result {
                Ok(Some(texture)) => view.stage_texture(&texture),
                Ok(None) => {
                    tracing::warn!("clipboard has no picture");
                    view.paste_unread();
                }
                Err(error) => {
                    tracing::warn!(%error, "clipboard image paste failed");
                    view.paste_unread();
                }
            }),
        );
    }

    fn paste_clipboard_files(&self, clipboard: &gdk::Clipboard) {
        clipboard.read_value_async(
            gdk::FileList::static_type(),
            glib::Priority::DEFAULT,
            gio::Cancellable::NONE,
            weak!(self as view, move |result| match file_list_of(result) {
                Ok(list) => view.stage_chosen_and_confirm(crate::support::files::chosen_of_files(
                    &list.files()
                ),),
                Err(why) => {
                    tracing::warn!(%why, "failed to read files from clipboard");
                    crate::support::widgets::toast_near(
                        &view,
                        &gettextrs::gettext("Breve couldn't paste the files"),
                    );
                }
            }),
        );
    }

    /// Encodes and writes on the blocking pool, as a pasted screenshot can be 4K.
    pub(super) fn stage_texture(&self, texture: &gdk::Texture) {
        let texture = texture.clone();
        crate::support::widgets::when_ready(
            self,
            crate::support::runtime::spawn_blocking_tokio(move || {
                write_media_temp("pasted-image.png", &texture.save_to_png_bytes())
            }),
            |view, path| match path {
                Ok(Some(path)) => view.stage_and_confirm(vec![path]),
                Ok(None) | Err(_) => view.paste_failed(),
            },
        );
    }

    fn paste_unread(&self) {
        crate::support::widgets::toast_near(
            self,
            &gettextrs::gettext("Breve couldn't read that picture"),
        );
    }

    // Toasts: Breve already consumed the Ctrl+V, and nothing else gives feedback.
    fn paste_failed(&self) {
        crate::support::widgets::toast_near(
            self,
            &gettextrs::gettext("Breve couldn't paste the picture"),
        );
    }
}

// Clipboard data comes from another process, so it may be an error or the wrong type.
fn file_list_of(result: Result<glib::Value, glib::Error>) -> Result<gdk::FileList, String> {
    let value = result.map_err(|error| error.to_string())?;
    value
        .get::<gdk::FileList>()
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_in_flight_no_view() {
        skip_without_gtk!();
        let dir = tempfile::tempdir().expect("a temp dir");
        let (stream, _writer) = spool::tests::silent_stream(dir.path());
        let view = ChatView::default();
        let stamp = view.imp().compose_generation.current();
        view.spool_paste_stream(stream, "image/png", stamp);
        crate::test_support::pump();
        let weak = view.downgrade();
        drop(view);
        crate::test_support::pump();
        assert!(weak.upgrade().is_none(), "paste holds view");
    }

    #[test]
    fn late_image_needs_same_room() {
        skip_without_gtk!();
        let view = ChatView::default();
        let stamp = view.imp().compose_generation.current();
        assert!(!view.still_composing(stamp), "no window");
        let window = gtk::Window::new();
        window.set_child(Some(&view));
        window.present();
        assert!(view.still_composing(stamp));
        view.imp().compose_generation.bump();
        assert!(!view.still_composing(stamp), "another conversation");
        window.destroy();
    }

    #[test]
    fn clipboard_failure_or_text_empty() {
        let failed = file_list_of(Err(glib::Error::new(gio::IOErrorEnum::Failed, "gone")));
        assert!(failed.expect_err("an error").contains("gone"));
        let other = file_list_of(Ok("text".to_value()));
        assert!(other.is_err(), "string, not files");
    }

    #[test]
    fn clipboard_with_files_returns_them() {
        let list = gdk::FileList::from_array(&[gio::File::for_path("/tmp/a.txt")]);
        let files = file_list_of(Ok(list.to_value())).expect("a list");
        assert_eq!(files.files().len(), 1);
    }
}
