//! One Stickers tab section per pack, with the controls the pack permits.
//! My Stickers adds, imports and removes. A room pack adds and removes where the user can write.

use super::expression_sticker::{cached_tile, keep_tile};
use super::stickers::{PackSource, Sticker, StickerPack};
use super::*;

/// One section per pack, plus the case-folded search text that filters them.
#[derive(Clone)]
pub(crate) struct StickerGrid {
    pub(super) sections: gtk::Box,
    pub(super) needle: std::rc::Rc<std::cell::RefCell<String>>,
}

/// [`StickerGrid`] without strong widget refs for network waits, so a closed picker frees it.
#[derive(Clone)]
pub(crate) struct WeakStickerGrid {
    sections: glib::WeakRef<gtk::Box>,
    needle: std::rc::Rc<std::cell::RefCell<String>>,
}

impl WeakStickerGrid {
    pub(super) fn upgrade(&self) -> Option<StickerGrid> {
        Some(StickerGrid {
            sections: self.sections.upgrade()?,
            needle: self.needle.clone(),
        })
    }
}

impl StickerGrid {
    pub(super) fn downgrade(&self) -> WeakStickerGrid {
        WeakStickerGrid {
            sections: self.sections.downgrade(),
            needle: self.needle.clone(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.sections.first_child().is_none()
    }

    pub(super) fn filter(&self) {
        let needle = self.needle.borrow().clone();
        let mut section = self.sections.first_child();
        while let Some(current) = section {
            if let Some(flow) = current.last_child().and_downcast::<gtk::FlowBox>() {
                flow.invalidate_filter();
                let mut matches = Vec::new();
                let mut child = flow.first_child();
                while let Some(tile) = child {
                    if let Some(tile) = tile.downcast_ref::<gtk::FlowBoxChild>() {
                        matches.push(super::ChatView::flow_child_matches(tile, &needle));
                    }
                    child = tile.next_sibling();
                }
                current.set_visible(section_visible(&needle, &matches));
            }
            section = current.next_sibling();
        }
    }
}

// Empty sections (such as an empty My Stickers) hide during a search.
fn section_visible(needle: &str, matches: &[bool]) -> bool {
    needle.is_empty() || matches.iter().any(|matched| *matched)
}

/// The pack's own name, else where it comes from.
pub(super) fn section_title(pack: &StickerPack) -> String {
    if let Some(name) = &pack.name {
        return name.clone();
    }
    match pack.source {
        PackSource::Personal => gettextrs::gettext("My Stickers"),
        PackSource::Room { .. } => gettextrs::gettext("This Room"),
        PackSource::Elsewhere { .. } => gettextrs::gettext("Another Room"),
    }
}

fn editable(source: &PackSource) -> bool {
    matches!(
        source,
        PackSource::Personal | PackSource::Room { editable: true, .. }
    )
}

// A room pack is shared with every member, so removal asks first.
fn removal_asks(source: &PackSource) -> bool {
    matches!(source, PackSource::Room { .. })
}

impl super::ChatView {
    pub(super) fn populate_sticker_packs(&self, grid: &StickerGrid, packs: &[StickerPack]) {
        while let Some(section) = grid.sections.first_child() {
            grid.sections.remove(&section);
        }
        let Some(client) = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .and_then(RoomObject::room)
            .map(|room| room.client())
        else {
            return;
        };
        let mut tiles = Vec::new();
        for pack in packs {
            let section = self.sticker_section(grid, pack, &mut tiles);
            grid.sections.append(&section);
        }
        grid.filter();
        // A few downloads at a time. A tile gone by its turn is skipped.
        glib::spawn_future_local(async move {
            let fetch = |url: String| {
                let client = client.clone();
                async move {
                    let mxc = matrix_sdk::ruma::OwnedMxcUri::from(url.as_str());
                    let bytes = crate::support::runtime::spawn_tokio_try(async move {
                        crate::chat::stickers::fetch_bytes(&client, &mxc).await
                    })
                    .await
                    .ok()?;
                    let paintable = tile_paintable(bytes).await?;
                    keep_tile(url, &paintable);
                    Some(paintable)
                }
            };
            super::expression_search::fill_image_tiles(
                tiles,
                super::expression_search::THUMBNAIL_FETCHES,
                fetch,
            )
            .await;
        });
    }

    // Tiles whose image isn't decoded yet go in `tiles`.
    fn sticker_section(
        &self,
        grid: &StickerGrid,
        pack: &StickerPack,
        tiles: &mut Vec<(glib::WeakRef<gtk::Picture>, String)>,
    ) -> gtk::Box {
        let section = gtk::Box::new(gtk::Orientation::Vertical, 4);
        section.append(&self.section_header(grid, pack));
        let flow = Self::make_picker_flow(3, 5);
        let needle = std::rc::Rc::clone(&grid.needle);
        flow.set_filter_func(move |child| Self::flow_child_matches(child, &needle.borrow()));
        if pack.stickers.is_empty() {
            let empty = gtk::Label::new(Some(&gettextrs::gettext("No stickers yet")));
            empty.add_css_class("dimmed");
            empty.set_xalign(0.0);
            section.append(&empty);
        }
        for sticker in &pack.stickers {
            let (tile, picture) = self.sticker_tile(grid, &pack.source, sticker);
            flow.insert(&tile, -1);
            match cached_tile(sticker.url.as_str()) {
                Some(paintable) => picture.set_paintable(Some(&paintable)),
                None => tiles.push((picture.downgrade(), sticker.url.to_string())),
            }
        }
        section.append(&flow);
        section
    }

    fn section_header(&self, grid: &StickerGrid, pack: &StickerPack) -> gtk::Box {
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let title = gtk::Label::new(Some(&section_title(pack)));
        title.add_css_class("heading");
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        header.append(&title);
        if editable(&pack.source) {
            let add = flat_button(&gettextrs::gettext("Add Sticker"));
            let (source, grid) = (pack.source.clone(), grid.downgrade());
            add.connect_clicked(weak!(self as view, move |_| {
                if let Some(grid) = grid.upgrade() {
                    view.add_sticker_dialog(source.clone(), &grid);
                }
            }));
            header.append(&add);
        }
        if pack.source == PackSource::Personal {
            let edit = flat_button(&gettextrs::gettext("Edit Pack…"));
            edit.connect_clicked(weak!(self as view, move |button| {
                let client = view
                    .imp()
                    .room
                    .borrow()
                    .as_ref()
                    .and_then(crate::models::RoomObject::room)
                    .map(|room| room.client());
                if let Some(client) = client {
                    Self::close_containing_popover(button);
                    crate::chat::pack_editor::present(&view, client);
                }
            }));
            header.append(&edit);
            let import = flat_button(&gettextrs::gettext("Import Pack…"));
            let grid = grid.downgrade();
            import.connect_clicked(weak!(self as view, move |_| {
                if let Some(grid) = grid.upgrade() {
                    view.import_pack_dialog(&grid);
                }
            }));
            header.append(&import);
        }
        if let Some(check) = self.everywhere_switch(grid, &pack.source, pack.ponies) {
            header.append(&check);
        }
        header
    }

    // `None` for the personal pack, which is in every room already.
    fn everywhere_switch(
        &self,
        grid: &StickerGrid,
        source: &PackSource,
        ponies: bool,
    ) -> Option<gtk::CheckButton> {
        let room_id = self
            .imp()
            .room
            .borrow()
            .as_ref()?
            .room()?
            .room_id()
            .to_owned();
        let (room_id, state_key, on) = match source {
            PackSource::Personal => return None,
            PackSource::Room {
                state_key,
                everywhere,
                ..
            } => (room_id, state_key.clone(), *everywhere),
            PackSource::Elsewhere { room_id, state_key } => {
                (room_id.clone(), state_key.clone(), true)
            }
        };
        let check = gtk::CheckButton::with_label(&gettextrs::gettext("In every room"));
        check.set_active(on);
        check.set_tooltip_text(Some(&gettextrs::gettext(
            "Show this pack in the Stickers tab of every room",
        )));
        let grid = grid.downgrade();
        check.connect_toggled(weak!(self as view, move |check| {
            let Some(grid) = grid.upgrade() else {
                return;
            };
            let Some(client) = view
                .imp()
                .room
                .borrow()
                .as_ref()
                .and_then(RoomObject::room)
                .map(|room| room.client())
            else {
                return;
            };
            let (room_id, state_key, on) = (room_id.clone(), state_key.clone(), check.is_active());
            let work = crate::support::runtime::spawn_tokio_try(async move {
                crate::chat::stickers::set_pack_everywhere(
                    &client, &room_id, &state_key, ponies, on,
                )
                .await
            });
            // Disable until the write ends. The refill below gives a fresh switch.
            check.set_sensitive(false);
            let (grid, check) = (grid.downgrade(), check.downgrade());
            crate::support::widgets::when_ready(&view, work, move |view, result| {
                if let Some(check) = check.upgrade() {
                    check.set_sensitive(true);
                }
                if let Err(error) = result {
                    tracing::warn!(%error, "failed to save pack switch");
                    view.toast(&gettextrs::gettext("Breve couldn't change the pack"));
                }
                // Refill, also after a failure, to show the homeserver's state on the switch.
                if let Some(grid) = grid.upgrade() {
                    view.refresh_sticker_packs(&grid);
                }
            });
        }));
        Some(check)
    }

    // Has a remove button if the pack of `source` is editable. Returns the tile and its image.
    fn sticker_tile(
        &self,
        grid: &StickerGrid,
        source: &PackSource,
        sticker: &Sticker,
    ) -> (gtk::Widget, gtk::Picture) {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_size_request(72, 72);
        let button = gtk::Button::new();
        button.set_child(Some(&picture));
        button.set_has_frame(false);
        button.set_tooltip_text(Some(&sticker.body));
        button.update_property(&[gtk::accessible::Property::Label(&sticker.body)]);
        button.set_widget_name(&super::expression::search_key(&sticker.body));
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong]
            sticker,
            move |button| {
                view.use_sticker(&sticker);
                Self::close_containing_popover(button);
            }
        ));
        if !editable(source) {
            return (button.upcast(), picture);
        }
        let label = gettextrs::gettext("Remove sticker");
        let remove = gtk::Button::from_icon_name("window-close-symbolic");
        remove.set_halign(gtk::Align::End);
        remove.set_valign(gtk::Align::Start);
        remove.set_tooltip_text(Some(&label));
        remove.update_property(&[gtk::accessible::Property::Label(&label)]);
        for class in ["flat", "circular", "gif-star"] {
            remove.add_css_class(class);
        }
        let (source, url, grid) = (source.clone(), sticker.url.clone(), grid.downgrade());
        remove.connect_clicked(weak!(self as view, move |_| {
            // The grid is only refilled after the write. A closed picker still removes.
            if !removal_asks(&source) {
                view.remove_sticker(source.clone(), url.clone(), grid.clone());
                return;
            }
            let (source, url, grid) = (source.clone(), url.clone(), grid.clone());
            crate::support::widgets::confirm(
                &view,
                &gettextrs::gettext("Remove this sticker from the room pack?"),
                &gettextrs::gettext("Each member of the room loses the sticker."),
                &gettextrs::gettext("Remove"),
                glib::clone!(
                    #[weak]
                    view,
                    move || view.remove_sticker(source.clone(), url.clone(), grid.clone())
                ),
            );
        }));
        let overlay = gtk::Overlay::new();
        // `gif-tile-overlay` reveals the `gif-star` remove button on hover or focus.
        overlay.add_css_class("gif-tile-overlay");
        overlay.set_child(Some(&button));
        overlay.add_overlay(&remove);
        // The search key is on the child of the grid cell.
        overlay.set_widget_name(&button.widget_name());
        (overlay.upcast(), picture)
    }
}

fn flat_button(label: &str) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.add_css_class("flat");
    button
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(name: Option<&str>, source: PackSource) -> StickerPack {
        StickerPack {
            name: name.map(ToOwned::to_owned),
            source,
            stickers: Vec::new(),
            ponies: true,
        }
    }

    #[test]
    fn heading_names_pack_or_place() {
        assert_eq!(
            section_title(&pack(None, PackSource::Personal)),
            "My Stickers"
        );
        let room = PackSource::Room {
            state_key: String::new(),
            editable: false,
            everywhere: false,
        };
        assert_eq!(section_title(&pack(None, room.clone())), "This Room");
        assert_eq!(section_title(&pack(Some("Cats"), room)), "Cats");
        let elsewhere = PackSource::Elsewhere {
            room_id: matrix_sdk::ruma::owned_room_id!("!b:example.org"),
            state_key: String::new(),
        };
        assert_eq!(section_title(&pack(None, elsewhere)), "Another Room");
    }

    #[test]
    fn only_writable_pack_is_editable() {
        let room = |editable| PackSource::Room {
            state_key: String::new(),
            editable,
            everywhere: false,
        };
        assert!(editable(&PackSource::Personal));
        assert!(editable(&room(true)));
        assert!(!editable(&room(false)));
        assert!(!editable(&PackSource::Elsewhere {
            room_id: matrix_sdk::ruma::owned_room_id!("!b:example.org"),
            state_key: String::new(),
        }));
    }

    #[test]
    fn only_room_pack_removal_asks() {
        assert!(!removal_asks(&PackSource::Personal));
        assert!(removal_asks(&PackSource::Room {
            state_key: String::new(),
            editable: true,
            everywhere: false,
        }));
    }

    #[test]
    fn built_section_releases_grid() {
        skip_without_gtk!();
        let view = super::super::ChatView::default();
        let grid = StickerGrid {
            sections: gtk::Box::new(gtk::Orientation::Vertical, 0),
            needle: std::rc::Rc::default(),
        };
        let mut personal = pack(None, PackSource::Personal);
        personal.stickers.push(Sticker {
            body: "cat".to_owned(),
            url: matrix_sdk::ruma::OwnedMxcUri::from("mxc://hs/cat"),
            info: matrix_sdk::ruma::events::room::ImageInfo::new(),
        });
        let mut tiles = Vec::new();
        let section = view.sticker_section(&grid, &personal, &mut tiles);
        grid.sections.append(&section);
        drop(section);
        crate::test_support::assert_dropped(grid.sections);
    }

    #[test]
    fn empty_match_hides_in_search() {
        assert!(section_visible("", &[]));
        assert!(section_visible("", &[false]));
        assert!(section_visible("cat", &[false, true]));
        assert!(!section_visible("cat", &[false, false]));
        assert!(!section_visible("cat", &[]));
    }
}
