//! Expression picker popover (Emoji, GIFs, Stickers tabs) and the shared grid and search code.

use super::expression_shell::PickerShell;
use super::*;

/// Both search sides use [`crate::support::casefold::key`]. A grid child stores its key in this
/// form, which keeps the filter from building a string per child.
pub(super) use crate::support::casefold::key as search_key;

impl super::ChatView {
    pub(super) fn make_picker_grid(min: u32, max: u32) -> (gtk::ScrolledWindow, gtk::FlowBox) {
        let flow = Self::make_picker_flow(min, max);
        let scroller = picker_scroller(&flow);
        (scroller, flow)
    }

    pub(super) fn make_picker_flow(min: u32, max: u32) -> gtk::FlowBox {
        let flow = gtk::FlowBox::new();
        flow.set_selection_mode(gtk::SelectionMode::None);
        flow.set_min_children_per_line(min);
        flow.set_max_children_per_line(max);
        flow.set_homogeneous(true);
        flow.set_column_spacing(6);
        flow.set_row_spacing(6);
        flow.set_valign(gtk::Align::Start);
        flow
    }

    pub(super) fn build_expression_picker(&self) {
        self.imp()
            .expression_button
            .set_create_popup_func(weak!(self as view, move |_| view.ensure_expression_picker()));
    }

    pub(super) fn ensure_expression_picker(&self) {
        if self.imp().picker.shell.borrow().is_some() {
            return;
        }
        let shell = self.build_expression_shell(&PickTarget::Send);
        self.imp().expression_button.set_popover(Some(&shell.0));
        shell.connect_opened(weak!(self as view, move || {
            view.imp().picker.target.replace(PickTarget::Send);
        }));
        self.imp().picker.shell.replace(Some(shell));
    }

    /// Drops the Send picker. Its tabs hold the room it was built for, so the next click builds
    /// one for the room shown then.
    pub(super) fn drop_send_picker(&self) {
        if let Some(shell) = self.imp().picker.shell.take() {
            shell.0.popdown();
            self.imp()
                .expression_button
                .set_popover(None::<&gtk::Popover>);
        }
    }

    pub(super) fn present_expression_picker(&self, anchor: &gtk::Widget, id: TimelineEventItemId) {
        let anchor = popover_free_anchor(anchor);
        // Without a root there is no surface, and a popup would crash GTK.
        if anchor.root().is_none() {
            return;
        }
        let target = PickTarget::React(id);
        let popover = self.build_expression_shell(&target).0;
        self.imp().picker.target.replace(target);
        popover.set_parent(&anchor);
        crate::support::widgets::unparent_when_closed(&popover);
        popover.popup();
    }

    /// Pages fill when the popover opens. Without the image tabs only Emoji shows, no switcher.
    pub(super) fn build_expression_shell(&self, target: &PickTarget) -> PickerShell {
        let react = matches!(target, PickTarget::React(_));
        let image_tabs = image_tabs_visible(target, crate::settings::IMAGE_REACTIONS_ENABLED.get());
        let shell = PickerShell::new();

        let stack = adw::ViewStack::new();
        stack.set_vexpand(true);
        // Homogeneous pages give every tab the tallest height, which a short screen can't fit.
        // Width stays shared: a popover that changes width on a tab switch jumps.
        stack.set_vhomogeneous(false);
        let switcher: gtk::Widget = adw::InlineViewSwitcher::builder()
            .stack(&stack)
            .display_mode(adw::InlineViewSwitcherDisplayMode::Both)
            .homogeneous(true)
            .css_classes(["flat"])
            .build()
            .upcast();
        let search = gtk::SearchEntry::new();
        search.set_placeholder_text(Some(&picker_search_hint(
            Some("emoji"),
            react,
            crate::gif::active(),
        )));

        let needle: std::rc::Rc<std::cell::RefCell<String>> = std::rc::Rc::default();
        let (emoji_hint, emoji_hint_line) = super::expression_emoji::hint_line();
        let (emoji_grid, emoji_filter) = self.emoji_grid(&emoji_hint, needle.clone());
        let emoji_scroller = picker_scroller(&emoji_grid);
        let emoji_tab = gtk::Box::new(gtk::Orientation::Vertical, 2);
        emoji_tab.append(&emoji_scroller);
        emoji_tab.append(&emoji_hint_line);
        self.setup_recent_emoji(&emoji_tab, &emoji_hint, &search);
        let gif = Self::build_gif_tab();
        let sticker = Self::build_sticker_tab(&needle);
        let search_tab = Self::build_search_tab();
        let sticker_grid = sticker.grid.clone();

        stack.add_titled_with_icon(
            &emoji_tab,
            Some("emoji"),
            &gettextrs::gettext("Emoji"),
            "face-smile-symbolic",
        );
        let gif_page = stack.add_titled_with_icon(
            &gif.container,
            Some("gifs"),
            &gettextrs::gettext("GIFs"),
            "image-x-generic-symbolic",
        );
        stack.add_titled_with_icon(
            &sticker.container,
            Some("stickers"),
            &gettextrs::gettext("Stickers"),
            "face-laugh-symbolic",
        );
        stack.add_titled_with_icon(
            &search_tab.container,
            Some("search"),
            &gettextrs::gettext("Search"),
            "system-search-symbolic",
        );
        // With no API key the GIFs tab explains how to get one. Stickers always shows to let Add
        // and Import work before a pack exists.
        gif_page.set_visible(image_tabs);
        for page in [&sticker.container, &search_tab.container] {
            page.set_visible(image_tabs);
        }

        #[cfg(feature = "web-embed")]
        if image_tabs {
            self.add_sticker_picker_page(&stack, &shell, target);
        }

        let layout = gtk::Box::new(gtk::Orientation::Vertical, 8);
        layout.add_css_class("expression-layout");
        switcher.set_visible(image_tabs);
        layout.append(&switcher);
        layout.append(&search);
        layout.append(&stack);
        shell.set_child(&layout);

        let refresh_gifs = self.connect_gif_controls(&gif, &search);
        self.connect_picker_search(
            &shell,
            &PickerParts {
                stack: stack.clone(),
                search: search.clone(),
                needle,
                emoji_filter,
                sticker_grid,
                gif_page,
            },
            &refresh_gifs,
        );
        // One search slot per view, and only the composer picker fills it.
        self.setup_search_tab(&search_tab, &search, &stack, !react);
        empty_on_close(&shell, &gif, &sticker, &search_tab);
        shell.connect_closed(weak!(self as view, move || view
            .imp()
            .picker
            .retire_requests()));
        shell
    }

    fn connect_gif_controls(
        &self,
        gif: &GifTab,
        search: &gtk::SearchEntry,
    ) -> std::rc::Rc<dyn Fn()> {
        let (recent_btn, fav_btn, clear_btn) = (
            gif.recent_btn.clone(),
            gif.fav_btn.clone(),
            gif.clear_btn.clone(),
        );
        let refresh_gifs = self.picker_refresh_gifs(gif, search);
        for button in [&gif.trending_btn, &recent_btn, &fav_btn] {
            button.connect_toggled(glib::clone!(
                #[strong]
                refresh_gifs,
                #[weak]
                recent_btn,
                #[weak]
                fav_btn,
                #[weak]
                clear_btn,
                move |button| {
                    if button.is_active() {
                        clear_btn.set_visible(recent_btn.is_active() || fav_btn.is_active());
                        let words = super::expression_gif::clear_words(saved_list(&fav_btn));
                        crate::support::widgets::name_control(&clear_btn, &words.name);
                        refresh_gifs();
                    }
                }
            ));
        }
        clear_btn.connect_clicked(glib::clone!(
            #[strong]
            refresh_gifs,
            #[weak]
            fav_btn,
            move |button| {
                let which = saved_list(&fav_btn);
                let words = super::expression_gif::clear_words(which);
                let refresh_gifs = refresh_gifs.clone();
                crate::support::widgets::confirm(
                    button,
                    &words.heading,
                    &words.body,
                    &gettextrs::gettext("Remove"),
                    weak!(button, move || {
                        crate::gif::saved::clear(crate::gif::active(), which);
                        // The dialog can close the picker. The close empties the grids and the
                        // next open fills them.
                        if button.is_mapped() {
                            refresh_gifs();
                        }
                    }),
                );
            }
        ));
        refresh_gifs
    }

    fn connect_picker_search(
        &self,
        shell: &PickerShell,
        parts: &PickerParts,
        refresh_gifs: &std::rc::Rc<dyn Fn()>,
    ) {
        let PickerParts {
            stack,
            search,
            needle,
            emoji_filter,
            sticker_grid,
            ..
        } = parts;

        // The needle follows `changed`, so a child the grid adds during typing gets the
        // current filter. The full sweep waits for `search-changed`.
        search.connect_changed(glib::clone!(
            #[strong]
            needle,
            move |entry| *needle.borrow_mut() = search_key(&entry.text())
        ));
        search.connect_search_changed(glib::clone!(
            #[weak]
            stack,
            #[weak]
            emoji_filter,
            #[strong]
            sticker_grid,
            #[strong]
            refresh_gifs,
            move |_| match stack.visible_child_name().as_deref() {
                Some("emoji") => emoji_filter.changed(gtk::FilterChange::Different),
                Some("stickers") => sticker_grid.filter(),
                Some("gifs") => refresh_gifs(),
                _ => {}
            }
        ));

        stack.connect_visible_child_name_notify(glib::clone!(
            #[weak]
            search,
            #[weak(rename_to = view)]
            self,
            move |stack| {
                search.set_text("");
                let react = matches!(view.imp().picker.target(), PickTarget::React(_));
                let hint = picker_search_hint(
                    stack.visible_child_name().as_deref(),
                    react,
                    crate::gif::active(),
                );
                search.set_placeholder_text(Some(&hint));
            }
        ));

        self.connect_custom_reaction(shell, search, stack);
        self.connect_lazy_population(shell, parts, refresh_gifs);
    }

    // Enter on the Emoji tab sends the typed text as the reaction (a Matrix reaction key
    // can be any text). Other tabs keep Enter for their search.
    fn connect_custom_reaction(
        &self,
        shell: &PickerShell,
        search: &gtk::SearchEntry,
        stack: &adw::ViewStack,
    ) {
        let shell = shell.widget().downgrade();
        search.connect_activate(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            stack,
            move |search| {
                let PickTarget::React(id) = view.imp().picker.target() else {
                    return;
                };
                if stack.visible_child_name().as_deref() != Some("emoji") {
                    return;
                }
                let Some(key) = custom_reaction_key(&search.text()) else {
                    return;
                };
                view.send_command(TimelineCommand::ToggleReaction(id, key));
                if let Some(shell) = shell.upgrade() {
                    PickerShell::close_widget(&shell);
                }
            }
        ));
    }

    fn connect_lazy_population(
        &self,
        shell: &PickerShell,
        parts: &PickerParts,
        refresh_gifs: &std::rc::Rc<dyn Fn()>,
    ) {
        let PickerParts {
            stack,
            sticker_grid,
            gif_page,
            ..
        } = parts;
        let refresh_gifs = std::rc::Rc::clone(refresh_gifs);
        shell.connect_opened(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong]
            sticker_grid,
            #[weak]
            gif_page,
            #[weak]
            stack,
            #[strong]
            refresh_gifs,
            move || {
                if super::fills_stickers(stack.visible_child_name().as_deref()) {
                    view.open_sticker_grid(&sticker_grid);
                }
                if gif_page.is_visible() {
                    refresh_gifs();
                }
            }
        ));
        stack.connect_visible_child_name_notify(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong]
            sticker_grid,
            move |stack| {
                if super::fills_stickers(stack.visible_child_name().as_deref()) {
                    view.open_sticker_grid(&sticker_grid);
                }
            }
        ));
    }

    /// Blank needle matches everything. Both sides are already in [`search_key`] form, so nothing
    /// is folded here.
    pub(super) fn flow_child_matches(child: &gtk::FlowBoxChild, needle: &str) -> bool {
        needle.is_empty()
            || child
                .child()
                .is_some_and(|inner| inner.widget_name().contains(needle))
    }

    pub(super) fn react_with_file(
        &self,
        id: TimelineEventItemId,
        path: std::path::PathBuf,
        mime: String,
    ) {
        let clean = crate::settings::STRIP_IMAGE_METADATA.get()
            && crate::support::image_metadata::cleans(&mime);
        glib::spawn_future_local(weak!(self as view, async move {
            let Some((bytes, mime)) = crate::support::runtime::spawn_blocking_tokio(move || {
                let bytes = std::fs::read(&path)
                    .inspect_err(|error| tracing::warn!(%error, "failed to read reaction image"))
                    .ok()?;
                if !clean || !crate::support::image_metadata::read_format(&bytes) {
                    return Some((bytes, mime));
                }
                let cleaned = crate::support::image_metadata::clean(&bytes)?;
                Some((cleaned.bytes, cleaned.mime.to_owned()))
            })
            .await
            .unwrap_or_default() else {
                crate::support::widgets::toast_near(
                    &view,
                    &gettextrs::gettext("Breve couldn't read that picture"),
                );
                return;
            };
            let mime = mime.parse().unwrap_or(mime::IMAGE_PNG);
            view.react_with_bytes(id, mime, bytes);
        }));
    }

    // Uploads the image, then reacts to `id` with its MXC URI.
    pub(super) fn react_with_bytes(
        &self,
        id: TimelineEventItemId,
        mime: mime::Mime,
        bytes: Vec<u8>,
    ) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let client = room.client();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::media::upload_bytes(&client, &mime, bytes).await },
            move |view, uploaded| match uploaded {
                Ok(mxc) => {
                    view.send_command(TimelineCommand::ToggleReaction(id, mxc.to_string()));
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to upload image reaction");
                    view.toast(&gettextrs::gettext(
                        "Breve couldn't send this image reaction",
                    ));
                }
            },
        );
    }

    pub(super) fn close_containing_popover(widget: &impl IsA<gtk::Widget>) {
        if let Some(shell) = PickerShell::containing(widget) {
            shell.close();
        }
    }
}

// Closed pickers keep no decoded animation or texture, and the show handler refills the grids.
fn empty_on_close(shell: &PickerShell, gif: &GifTab, sticker: &StickerTab, search: &SearchTab) {
    let (gif_flow, image_flow) = (gif.flow.clone(), search.image_flow.clone());
    let (web_list, status) = (search.web_list.clone(), search.status.clone());
    let sticker_sections = sticker.grid.sections.clone();
    shell.connect_closed(glib::clone!(
        #[weak]
        gif_flow,
        #[weak]
        image_flow,
        #[weak]
        sticker_sections,
        #[weak]
        web_list,
        #[weak]
        status,
        move || empty_picker_grids(
            &gif_flow,
            &image_flow,
            &sticker_sections,
            &web_list,
            &status
        )
    ));
}

pub(super) fn empty_picker_grids(
    gif_flow: &gtk::FlowBox,
    image_flow: &gtk::FlowBox,
    sticker_sections: &gtk::Box,
    web_list: &gtk::ListBox,
    status: &gtk::Label,
) {
    super::expression_search::clear_flow(gif_flow);
    super::expression_search::clear_flow(image_flow);
    while let Some(section) = sticker_sections.first_child() {
        sticker_sections.remove(&section);
    }
    super::expression_search::clear_list(web_list);
    status.set_text("");
}

fn saved_list(fav_btn: &gtk::ToggleButton) -> crate::gif::saved::List {
    if fav_btn.is_active() {
        crate::gif::saved::List::Favourites
    } else {
        crate::gif::saved::List::Recent
    }
}

/// Scrolls a picker tab vertically at the shared height of 300 pixels.
pub(super) fn picker_scroller(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .vexpand(true)
        .height_request(300)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(child)
        .build()
}
