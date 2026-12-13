//! Stickers tab of the expression picker: one section per pack (MSC2545 `im.ponies`).

use super::stickers::PackSource;
use super::*;
use crate::support::session_scope::LocalScopedKey;

impl super::ChatView {
    pub(super) fn build_sticker_tab(
        needle: &std::rc::Rc<std::cell::RefCell<String>>,
    ) -> StickerTab {
        let sections = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let scroller = super::expression::picker_scroller(&sections);
        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.append(&scroller);
        StickerTab {
            container,
            grid: StickerGrid {
                sections,
                needle: std::rc::Rc::clone(needle),
            },
        }
    }

    pub(super) fn load_sticker_packs(&self, sdk_room: Room) {
        let client = sdk_room.client();
        let work = crate::support::runtime::spawn_tokio(async move {
            let stickers = crate::chat::stickers::packs(&client, &sdk_room).await;
            let emoticons = crate::chat::stickers::emoticons(&client, &sdk_room).await;
            (stickers, emoticons)
        });
        let stamp = self.imp().compose_generation.current();
        crate::support::widgets::when_ready(self, work, move |view, loaded| {
            let Ok((stickers, emoticons)) = loaded else {
                return;
            };
            if !view.imp().compose_generation.is_current(stamp) {
                return;
            }
            view.imp().composer.complete.stickers.replace(stickers);
            view.imp().composer.complete.emoticons.replace(emoticons);
        });
    }

    /// A sticker is already on the homeserver: no download, upload or confirm dialog.
    pub(super) fn use_sticker(&self, sticker: &crate::chat::stickers::Sticker) {
        match self.imp().picker.target() {
            PickTarget::Send => {
                self.imp().picker.close_shell();
                self.send_sticker_content(&sticker.body, &sticker.url, &sticker.info);
            }
            PickTarget::React(id) => {
                self.send_command(TimelineCommand::ToggleReaction(id, sticker.url.to_string()));
            }
        }
    }

    pub(super) fn send_sticker_content(
        &self,
        body: &str,
        url: &matrix_sdk::ruma::OwnedMxcUri,
        info: &matrix_sdk::ruma::events::room::ImageInfo,
    ) {
        let reply = self.take_reply();
        self.send_sticker_reply(body, url, info, reply);
    }

    pub(super) fn send_sticker_reply(
        &self,
        body: &str,
        url: &matrix_sdk::ruma::OwnedMxcUri,
        info: &matrix_sdk::ruma::events::room::ImageInfo,
        in_reply_to: Option<matrix_sdk::ruma::OwnedEventId>,
    ) {
        let mut content = matrix_sdk::ruma::events::sticker::StickerEventContent::new(
            body.to_owned(),
            info.clone(),
            url.clone(),
        );
        let thread_root = self.imp().thread_root.borrow().clone();
        content.relates_to = crate::matrix::sticker_relation(in_reply_to, thread_root);
        self.send_command(TimelineCommand::SendSticker(Box::new(content)));
    }

    pub(super) fn remove_sticker(
        &self,
        source: PackSource,
        url: matrix_sdk::ruma::OwnedMxcUri,
        grid: super::expression_sticker_pack::WeakStickerGrid,
    ) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let work = crate::support::runtime::spawn_tokio_try(async move {
            match source {
                PackSource::Room { state_key, .. } => {
                    crate::chat::stickers::remove_room_sticker(&room, &state_key, &url).await
                }
                _ => crate::chat::stickers::remove_personal_sticker(&room.client(), &url).await,
            }
        });
        crate::support::widgets::when_ready(self, work, move |view, result| match result {
            Ok(()) => {
                view.toast(&gettextrs::gettext("Removed from stickers"));
                if let Some(grid) = grid.upgrade() {
                    view.refresh_sticker_packs(&grid);
                }
            }
            Err(error) => {
                tracing::warn!(%error, "failed to remove sticker");
                view.toast(&gettextrs::gettext("Breve couldn't remove the sticker"));
            }
        });
    }

    /// Reloads packs only when stale. Add, import and remove use [`Self::refresh_sticker_packs`],
    /// which always reloads.
    pub(super) fn open_sticker_grid(&self, grid: &StickerGrid) {
        let stale = stickers_are_stale(
            self.imp().composer.complete.stickers_fetched.get(),
            std::time::Instant::now(),
            crate::chat::stickers::epoch(),
            STICKER_TTL,
        );
        match sticker_grid_step(stale, grid.is_empty()) {
            GridStep::Fetch => self.refresh_sticker_packs(grid),
            GridStep::Fill => {
                let packs = self.imp().composer.complete.stickers.borrow().clone();
                self.populate_sticker_packs(grid, &packs);
            }
            GridStep::Keep => {}
        }
    }

    pub(super) fn refresh_sticker_packs(&self, grid: &StickerGrid) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let stamp = self.imp().compose_generation.current();
        let shown = self.imp().picker.sticker_generation.current();
        let refresh = self.imp().picker.pack_refresh.bump();
        let grid = grid.downgrade();
        let client = room.client();
        crate::support::widgets::when_ready(
            self,
            crate::support::runtime::spawn_tokio(async move {
                let packs = crate::chat::stickers::packs(&client, &room).await;
                (
                    packs,
                    crate::chat::stickers::emoticons(&client, &room).await,
                )
            }),
            move |view, fetched| {
                let Ok((packs, emoticons)) = fetched else {
                    return;
                };
                if !view.imp().compose_generation.is_current(stamp)
                    || !view.imp().picker.pack_refresh.is_current(refresh)
                {
                    return;
                }
                if view.imp().picker.sticker_generation.is_current(shown) {
                    if let Some(grid) = grid.upgrade() {
                        view.populate_sticker_packs(&grid, &packs);
                    }
                }
                view.imp().composer.complete.stickers.replace(packs);
                view.imp().composer.complete.emoticons.replace(emoticons);
                view.imp().composer.complete.stickers_fetched.set(Some((
                    std::time::Instant::now(),
                    crate::chat::stickers::epoch(),
                )));
            },
        );
    }

    pub(super) fn add_sticker_dialog(&self, source: PackSource, grid: &StickerGrid) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let window = self.root().and_downcast::<gtk::Window>();
        let grid = grid.downgrade();
        crate::support::files::ask_one(
            window.as_ref(),
            &gettextrs::gettext("Select a sticker image"),
            &crate::support::files::Kinds::images(),
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[strong]
                grid,
                #[strong]
                room,
                move |chosen| {
                    let (room, source, grid) = (room.clone(), source.clone(), grid);
                    let then = weak!(view, move |file: gtk::gio::File| {
                        view.add_sticker_file(&file, room.clone(), source.clone(), grid.clone());
                    });
                    crate::dialogs::crop::offer(
                        &view,
                        &chosen.gio_file(),
                        crate::domain::crop::Aspect::Square,
                        false,
                        then,
                    );
                }
            ),
        );
    }

    fn add_sticker_file(
        &self,
        file: &gtk::gio::File,
        room: matrix_sdk::Room,
        source: PackSource,
        grid: super::expression_sticker_pack::WeakStickerGrid,
    ) {
        let Some(chosen) = crate::support::files::chosen_of_files(std::slice::from_ref(file)).pop()
        else {
            return;
        };
        let added = add_sticker_from(chosen, room, source);
        crate::support::widgets::when_ready(self, added, move |view, result| match result {
            Ok(()) => {
                view.toast(&gettextrs::gettext("Added to stickers"));
                if let Some(grid) = grid.upgrade() {
                    view.refresh_sticker_packs(&grid);
                }
            }
            Err(message) => view.toast(&message),
        });
    }

    pub(super) fn import_pack_dialog(&self, grid: &StickerGrid) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("#stickers:example.org"));
        let leave = gtk::CheckButton::with_label(&gettextrs::gettext("Leave room after importing"));
        leave.set_active(true);
        leave.set_tooltip_text(Some(&gettextrs::gettext(
            "Only applies if Breve joined the room for this import.",
        )));
        let grid = grid.downgrade();
        let dialog = crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Import a Sticker Pack"),
            &gettextrs::gettext(
                "Paste the ID or address of a room with a sticker pack, such as one from a \
                 sticker bot. Breve joins the room and copies its stickers into your personal pack.",
            ),
            &gettextrs::gettext("Import"),
            adw::ResponseAppearance::Suggested,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[strong]
                grid,
                #[weak]
                entry,
                #[weak]
                leave,
                #[strong]
                room,
                move || {
                    let reference = entry.text().to_string();
                    let leave_after = leave.is_active();
                    if reference.trim().is_empty() {
                        return;
                    }
                    let grid = grid.clone();
                    glib::spawn_future_local(glib::clone!(
                        #[weak]
                        view,
                        #[strong]
                        room,
                        async move {
                            let client = room.client();
                            let result = crate::support::runtime::spawn_tokio_try(async move {
                                crate::chat::stickers::import_pack(&client, &reference, leave_after)
                                    .await
                            })
                            .await;
                            match result {
                                Ok(imported) if imported.added == 0 => {
                                    view.toast(&import_notice(imported));
                                }
                                Ok(imported) => {
                                    tracing::info!(count = imported.added, "imported stickers");
                                    view.toast(&import_notice(imported));
                                    if let Some(grid) = grid.upgrade() {
                                        view.refresh_sticker_packs(&grid);
                                    }
                                }
                                Err(error) => {
                                    tracing::warn!(%error, "failed to import pack");
                                    view.toast(&gettextrs::gettext(
                                        "Breve couldn't import the pack",
                                    ));
                                }
                            }
                        }
                    ));
                }
            ),
        );
        let extra = gtk::Box::new(gtk::Orientation::Vertical, 12);
        extra.append(&entry);
        extra.append(&leave);
        dialog.set_extra_child(Some(&extra));
        dialog.set_default_response(Some("confirm"));
        dialog.present(Some(self));
    }
}

fn import_notice(imported: crate::chat::stickers::Imported) -> String {
    if imported.added == 0 {
        return if imported.left {
            gettextrs::gettext("That pack has no stickers. Left the room.")
        } else if imported.leave_failed {
            gettextrs::gettext("That pack has no stickers. You're still in the room.")
        } else {
            gettextrs::gettext("That pack has no stickers")
        };
    }
    if imported.left {
        gettextrs::gettext("Stickers imported; left the room")
    } else if imported.leave_failed {
        gettextrs::gettext("Stickers imported. You're still in the room.")
    } else {
        gettextrs::gettext("Stickers imported")
    }
}

#[derive(Debug, PartialEq, Eq)]
enum GridStep {
    Fetch,
    Fill,
    Keep,
}

fn sticker_grid_step(stale: bool, empty: bool) -> GridStep {
    if stale {
        GridStep::Fetch
    } else if empty {
        GridStep::Fill
    } else {
        GridStep::Keep
    }
}

const TILE_CACHE_CAP: usize = 512;

thread_local! {
    // Decoded tile per sticker URL, kept per session like packs. Reopening decodes only new ones.
    static TILES: crate::support::session_scope::LocalScoped<std::collections::HashMap<String, gdk::Paintable>> =
        const { crate::support::session_scope::LocalScoped::new(std::collections::HashMap::new) };
}

pub(super) fn cached_tile(url: &str) -> Option<gdk::Paintable> {
    TILES.with_borrow(|tiles| tiles.get(url).cloned())
}

pub(super) fn keep_tile(url: String, paintable: &gdk::Paintable) {
    TILES.with_borrow_mut(|tiles| {
        if tiles.len() >= TILE_CACHE_CAP {
            tiles.clear();
        }
        tiles.insert(url, paintable.clone());
    });
}

const STICKER_TTL: std::time::Duration = std::time::Duration::from_secs(120);

/// `fetched` is the time of the last fetch and the pack-change count then, or `None` before the
/// first fetch. A sticker added anywhere in the app changes the count.
pub(super) fn stickers_are_stale(
    fetched: Option<(std::time::Instant, u64)>,
    now: std::time::Instant,
    epoch: u64,
    ttl: std::time::Duration,
) -> bool {
    let Some((landed, at_epoch)) = fetched else {
        return true;
    };
    at_epoch != epoch || now.saturating_duration_since(landed) >= ttl
}

async fn add_sticker_from(
    chosen: crate::support::files::Chosen,
    room: Room,
    source: PackSource,
) -> Result<(), String> {
    let path = chosen
        .readable_path()
        .await
        .map_err(crate::support::files::Unreadable::message)?;
    let read = path.clone();
    let Some(data) =
        crate::support::runtime::spawn_blocking_tokio(move || std::fs::read(&read).ok())
            .await
            .unwrap_or_default()
    else {
        tracing::warn!("failed to read sticker file");
        return Err(gettextrs::gettext("Breve couldn't read that file"));
    };
    let dims = crate::models::image_size(&data).await;
    let mime = crate::matrix::media::mime_of(&path, &data)
        .parse()
        .unwrap_or(mime::IMAGE_PNG);
    let body = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("sticker")
        .to_owned();
    crate::support::runtime::spawn_tokio_try(async move {
        match source {
            PackSource::Room { state_key, .. } => {
                crate::chat::stickers::add_room_sticker(&room, &state_key, body, mime, data, dims)
                    .await
            }
            _ => {
                crate::chat::stickers::add_personal_sticker(&room.client(), body, mime, data, dims)
                    .await
            }
        }
    })
    .await
    .map_err(|error| {
        tracing::warn!(%error, "failed to add sticker");
        crate::domain::error_text::Failure::text(error)
            .after(&gettextrs::gettext("Breve couldn't add the sticker"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn decoded_tile_serves_next_open() {
        let tile: gdk::Paintable = gdk::Paintable::new_empty(8, 8);
        assert!(cached_tile("mxc://hs/a").is_none());
        keep_tile("mxc://hs/a".to_owned(), &tile);
        assert_eq!(cached_tile("mxc://hs/a").as_ref(), Some(&tile));
        for n in 0..TILE_CACHE_CAP {
            keep_tile(format!("mxc://hs/{n}"), &tile);
        }
        assert!(TILES.with_borrow(std::collections::HashMap::len) <= TILE_CACHE_CAP);
    }

    #[test]
    fn import_notice_names_room_outcome() {
        use crate::chat::stickers::Imported;
        let notice = |left, leave_failed| {
            super::import_notice(Imported {
                added: 3,
                left,
                leave_failed,
            })
        };
        assert!(notice(true, false).contains("left the room"));
        assert!(notice(false, true).contains("still in the room"));
        let stayed = notice(false, false);
        assert!(!stayed.contains("left") && !stayed.contains("still"));
        let empty = |left, leave_failed| {
            super::import_notice(Imported {
                added: 0,
                left,
                leave_failed,
            })
        };
        assert!(empty(true, false).contains("Left the room"));
        assert!(empty(false, true).contains("still in the room"));
        assert_eq!(empty(false, false), "That pack has no stickers");
    }

    #[test]
    fn grid_fetches_only_old_packs() {
        assert_eq!(sticker_grid_step(true, true), GridStep::Fetch);
        assert_eq!(sticker_grid_step(true, false), GridStep::Fetch);
        assert_eq!(sticker_grid_step(false, true), GridStep::Fill);
        assert_eq!(sticker_grid_step(false, false), GridStep::Keep);
    }

    fn earlier(now: Instant, ago: Duration) -> Instant {
        now.checked_sub(ago).expect("the clock started long ago")
    }

    #[test]
    fn never_landed_packs_stale() {
        assert!(stickers_are_stale(None, Instant::now(), 0, STICKER_TTL));
    }

    #[test]
    fn recent_packs_reused_within_ttl() {
        let now = Instant::now();
        let fetched = Some((earlier(now, Duration::from_secs(5)), 3));
        assert!(!stickers_are_stale(fetched, now, 3, STICKER_TTL));
    }

    #[test]
    fn old_packs_fetched_again() {
        let now = Instant::now();
        let old = Some((earlier(now, STICKER_TTL + Duration::from_secs(1)), 0));
        assert!(stickers_are_stale(old, now, 0, STICKER_TTL));
        assert!(stickers_are_stale(
            Some((earlier(now, STICKER_TTL), 0)),
            now,
            0,
            STICKER_TTL
        ));
    }

    #[test]
    fn added_sticker_stales_held_packs() {
        let now = Instant::now();
        let fetched = Some((now, 1));
        assert!(stickers_are_stale(fetched, now, 2, STICKER_TTL));
    }
}
