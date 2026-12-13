//! Search tab of the expression picker (Web/Images). A web result inserts a Markdown link and
//! an image result sends an `m.image`. Search runs on Enter after one-time third-party consent.

use std::rc::Rc;

use gettextrs::gettext;

use super::*;
use crate::chat::attachments::{ConfirmTarget, Source, Staged};

// Tile size in px. Two fit a row of the 360 px picker and are large enough to tell photos apart.
const IMAGE_TILE: (i32, i32) = (150, 118);

impl super::ChatView {
    pub(super) fn build_search_tab() -> SearchTab {
        let mode_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        mode_box.add_css_class("linked");
        mode_box.set_halign(gtk::Align::Center);
        let web_mode_btn = gtk::ToggleButton::with_label(&gettext("Web"));
        web_mode_btn.set_active(true);
        let image_mode_btn = gtk::ToggleButton::with_label(&gettext("Images"));
        image_mode_btn.set_group(Some(&web_mode_btn));
        mode_box.append(&web_mode_btn);
        mode_box.append(&image_mode_btn);
        let mode_bar = gtk::CenterBox::new();
        mode_bar.set_margin_top(4);
        mode_bar.set_center_widget(Some(&mode_box));

        let (provider_bar, web_provider_buttons) = build_provider_bar(
            crate::search::PROVIDERS,
            &crate::settings::SEARCH_PROVIDER.get(),
        );
        let (image_provider_bar, image_provider_buttons) = build_provider_bar(
            crate::search::IMAGE_PROVIDERS,
            &crate::settings::IMAGE_PROVIDER.get(),
        );
        image_provider_bar.set_visible(false);

        let web_list = gtk::ListBox::new();
        web_list.set_selection_mode(gtk::SelectionMode::None);
        web_list.add_css_class("boxed-list");
        web_list.set_margin_top(4);
        web_list.set_margin_start(4);
        web_list.set_margin_end(4);
        web_list.set_margin_bottom(4);
        let web_scroller = super::expression::picker_scroller(&web_list);
        let (image_scroller, image_flow) = Self::make_picker_grid(2, 3);
        let results_stack = gtk::Stack::new();
        results_stack.set_vexpand(true);
        results_stack.add_named(&web_scroller, Some("web"));
        results_stack.add_named(&image_scroller, Some("images"));

        let status = gtk::Label::new(None);
        status.add_css_class("dimmed");
        status.set_wrap(true);
        status.set_margin_top(8);
        status.set_margin_start(8);
        status.set_margin_end(8);
        status.set_visible(false);
        // Announce each state to screen readers. Focus stays in the search field.
        status.connect_label_notify(|status| {
            let words = status.label();
            if !words.is_empty() {
                crate::support::announce::announce(
                    status,
                    &words,
                    gtk::AccessibleAnnouncementPriority::Medium,
                );
            }
        });

        let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
        container.append(&mode_bar);
        container.append(&provider_bar);
        container.append(&image_provider_bar);
        container.append(&status);
        container.append(&results_stack);
        SearchTab {
            container,
            web_mode_btn,
            image_mode_btn,
            provider_bar,
            web_provider_buttons,
            image_provider_bar,
            image_provider_buttons,
            results_stack,
            web_list,
            image_flow,
            status,
        }
    }

    pub(super) fn setup_search_tab(
        &self,
        tab: &SearchTab,
        search: &gtk::SearchEntry,
        stack: &adw::ViewStack,
        install: bool,
    ) {
        let run: SearchRun = Rc::new(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak(rename_to = web_list)]
            tab.web_list,
            #[weak(rename_to = image_flow)]
            tab.image_flow,
            #[weak(rename_to = status)]
            tab.status,
            #[weak(rename_to = image_mode)]
            tab.image_mode_btn,
            #[weak]
            search,
            #[upgrade_or]
            (),
            move || {
                let query = search.text().trim().to_owned();
                if query.is_empty() {
                    view.clear_search(&web_list, &image_flow, &status);
                    return;
                }
                if !crate::settings::SEARCH_CONSENT.get() {
                    view.request_search_consent(&search);
                    return;
                }
                if image_mode.is_active() {
                    view.run_image_search(&image_flow, &status, &query);
                } else {
                    view.run_web_search(&web_list, &status, &query);
                }
            }
        ));
        connect_mode_toggles(tab, &run, search);
        connect_provider_toggles(&tab.web_provider_buttons, &run, search, |value| {
            crate::settings::SEARCH_PROVIDER.set(value);
        });
        connect_provider_toggles(&tab.image_provider_buttons, &run, search, |value| {
            crate::settings::IMAGE_PROVIDER.set(value);
        });

        search.connect_activate(glib::clone!(
            #[strong]
            run,
            #[weak]
            stack,
            #[upgrade_or]
            (),
            move |_| {
                if stack.visible_child_name().as_deref() == Some("search") {
                    run();
                }
            }
        ));

        if install {
            self.install_search_opener(stack, search, &run);
        }
    }

    fn install_search_opener(
        &self,
        stack: &adw::ViewStack,
        search: &gtk::SearchEntry,
        run: &SearchRun,
    ) {
        let opener: SearchOpener = Rc::new(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            stack,
            #[weak]
            search,
            #[strong]
            run,
            #[upgrade_or]
            (),
            move |query: String| {
                view.imp().expression_button.popup();
                // Switch first, as a switch clears the entry.
                stack.set_visible_child_name("search");
                search.set_text(&query);
                run();
            }
        ));
        self.imp().picker.search_opener.replace(Some(opener));
    }

    fn run_web_search(&self, list: &gtk::ListBox, status: &gtk::Label, query: &str) {
        let provider = crate::settings::SEARCH_PROVIDER.get();
        clear_list(list);
        self.add_results_page_row(list, &provider, query);
        status.set_label(&gettext("Searching…"));
        status.set_visible(true);
        let query = query.to_owned();
        let stamp = self.imp().picker.search_generation.bump();
        let work = crate::support::runtime::spawn_tokio_try({
            let (provider, query) = (provider.clone(), query.clone());
            async move { crate::search::search(&provider, &query).await }
        });
        let (list, status) = (list.downgrade(), status.downgrade());
        crate::support::widgets::when_ready(self, work, move |view, results| {
            if let (Some(list), Some(status)) = (list.upgrade(), status.upgrade()) {
                view.land_web_results(stamp, &list, &status, &provider, &query, results);
            }
        });
    }

    // Bumping the generation makes any result still in flight stale.
    fn clear_search(&self, list: &gtk::ListBox, flow: &gtk::FlowBox, status: &gtk::Label) {
        self.imp().picker.search_generation.bump();
        clear_list(list);
        clear_flow(flow);
        status.set_visible(false);
        status.set_label("");
    }

    fn land_web_results(
        &self,
        stamp: u64,
        list: &gtk::ListBox,
        status: &gtk::Label,
        provider: &str,
        query: &str,
        results: Result<Vec<crate::search::SearchResult>, String>,
    ) {
        if !self.imp().picker.search_generation.is_current(stamp) {
            return;
        }
        clear_list(list);
        self.add_results_page_row(list, provider, query);
        match results {
            Ok(items) if items.is_empty() => {
                status.set_label(&gettext("No results"));
                status.set_visible(true);
            }
            Ok(items) => {
                status.set_visible(false);
                status.set_label("");
                announce_results(status, items.len());
                for item in &items {
                    self.add_web_result_row(list, item);
                }
            }
            Err(error) => {
                tracing::warn!(%error, "web search failed");
                status.set_label(&gettext("Search failed"));
                status.set_visible(true);
            }
        }
    }

    fn run_image_search(&self, flow: &gtk::FlowBox, status: &gtk::Label, query: &str) {
        let provider = crate::settings::IMAGE_PROVIDER.get();
        clear_flow(flow);
        status.set_label(&gettext("Searching…"));
        status.set_visible(true);
        let query = query.to_owned();
        let stamp = self.imp().picker.search_generation.bump();
        let work = crate::support::runtime::spawn_tokio_try(async move {
            crate::search::search_images(&provider, &query).await
        });
        let (view, flow, status) = (self.downgrade(), flow.downgrade(), status.downgrade());
        glib::spawn_future_local(async move {
            let results = work.await;
            let (Some(view), Some(flow), Some(status)) =
                (view.upgrade(), flow.upgrade(), status.upgrade())
            else {
                return;
            };
            let tiles = view.land_image_results(stamp, &flow, &status, results);
            drop((view, flow, status));
            fill_image_tiles(tiles, THUMBNAIL_FETCHES, load_thumbnail).await;
        });
    }

    fn land_image_results(
        &self,
        stamp: u64,
        flow: &gtk::FlowBox,
        status: &gtk::Label,
        results: Result<Vec<crate::search::ImageResult>, String>,
    ) -> Vec<(glib::WeakRef<gtk::Picture>, String)> {
        if !self.imp().picker.search_generation.is_current(stamp) {
            return Vec::new();
        }
        clear_flow(flow);
        match results {
            Ok(items) if items.is_empty() => {
                status.set_label(&gettext("No results"));
                status.set_visible(true);
                Vec::new()
            }
            Ok(items) => {
                status.set_visible(false);
                status.set_label("");
                announce_results(status, items.len());
                items
                    .iter()
                    .map(|item| {
                        let picture = self.add_image_result(flow, item);
                        (picture.downgrade(), item.thumbnail_url.clone())
                    })
                    .collect()
            }
            Err(error) => {
                tracing::warn!(%error, "image search failed");
                status.set_label(&gettext("Search failed"));
                status.set_visible(true);
                Vec::new()
            }
        }
    }

    fn request_search_consent(&self, search: &gtk::SearchEntry) {
        crate::support::widgets::ask(
            self,
            &gettext("Search the web?"),
            &gettext(
                "Searches send your query to your chosen third-party provider \
                 to load web and image results. Continue?",
            ),
            &gettext("Search"),
            search_after_consent(search),
        );
    }

    fn add_results_page_row(&self, list: &gtk::ListBox, provider_id: &str, query: &str) {
        let url = crate::search::results_page_url(provider_id, query);
        let name = crate::search::PROVIDERS
            .iter()
            .find(|p| p.id == provider_id)
            .map_or("", |p| p.name);
        let row = adw::ActionRow::new();
        row.set_title(&gettext("See all results"));
        row.set_subtitle(glib::markup_escape_text(&format!("{name} · {query}")).as_str());
        row.set_activatable(true);
        let icon = gtk::Image::from_icon_name("web-browser-symbolic");
        row.add_prefix(&icon);
        row.add_suffix(&self.open_uri_button(&url));
        let label = format!("{name}: {query}");
        let markdown = crate::search::format_result_markdown(&label, &url);
        row.set_activatable(!markdown.is_empty());
        row.connect_activated(weak!(self as view, move |row| {
            if markdown.is_empty() {
                return;
            }
            view.insert_into_composer(&markdown);
            Self::close_containing_popover(row);
        }));
        list.append(&row);
    }

    fn add_web_result_row(&self, list: &gtk::ListBox, result: &crate::search::SearchResult) {
        let row = adw::ActionRow::new();
        row.set_title(glib::markup_escape_text(&result.title).as_str());
        if !result.snippet.is_empty() {
            row.set_subtitle(glib::markup_escape_text(&result.snippet).as_str());
        }
        row.set_activatable(true);

        let preview = suffix_button("view-reveal-symbolic", &gettext("Preview"));
        preview.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong]
            result,
            move |_| view.preview_result(&result)
        ));
        row.add_suffix(&preview);
        row.add_suffix(&self.open_uri_button(&result.url));

        let markdown = crate::search::format_result_markdown(&result.title, &result.url);
        row.set_activatable(!markdown.is_empty());
        row.connect_activated(weak!(self as view, move |row| {
            if markdown.is_empty() {
                return;
            }
            view.insert_into_composer(&markdown);
            Self::close_containing_popover(row);
        }));
        list.append(&row);
    }

    fn preview_result(&self, result: &crate::search::SearchResult) {
        let client = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .and_then(RoomObject::room)
            .map(|room| room.client());
        let Some(client) = client else {
            self.open_uri(&result.url);
            return;
        };
        let url = result.url.clone();
        let heading = if result.title.trim().is_empty() {
            result.url.clone()
        } else {
            result.title.clone()
        };
        let dialog = adw::AlertDialog::new(Some(&heading), Some(&result.snippet));
        dialog.add_response("close", &gettext("Close"));
        dialog.add_response("open", &gettext("Open in browser"));
        dialog.add_response("insert", &gettext("Insert"));
        dialog.set_response_appearance("insert", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("insert"));

        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_size_request(-1, 160);
        picture.set_visible(false);
        dialog.set_extra_child(Some(&picture));

        let markdown = crate::search::format_result_markdown(&result.title, &url);
        // Refused URL schemes give no Markdown to insert.
        dialog.set_response_enabled("insert", !markdown.is_empty());
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[strong]
                url,
                move |_, response| match response {
                    "insert" if !markdown.is_empty() => {
                        view.insert_into_composer(&markdown);
                        view.imp().picker.close_shell();
                    }
                    "open" => view.open_uri(&url),
                    _ => {}
                }
            ),
        );

        glib::spawn_future_local(glib::clone!(
            #[weak]
            dialog,
            #[weak]
            picture,
            async move {
                let data = crate::support::runtime::spawn_tokio_try(async move {
                    crate::models::fetch_preview_data(&client, url).await
                })
                .await;
                if let Ok(Some(data)) = data {
                    if !data.title.is_empty() {
                        dialog.set_heading(Some(&data.title));
                    }
                    if !data.description.is_empty() {
                        dialog.set_body(&data.description);
                    }
                    let paintable = match data.image_bytes {
                        Some(bytes) => picker_paintable(bytes).await,
                        None => None,
                    };
                    if let Some(paintable) = paintable {
                        picture.set_paintable(Some(&paintable));
                        picture.set_visible(true);
                    }
                }
            }
        ));
        crate::support::dialog::close_on_ctrl_w(&dialog);
        dialog.present(Some(self));
    }

    fn add_image_result(
        &self,
        flow: &gtk::FlowBox,
        image: &crate::search::ImageResult,
    ) -> gtk::Picture {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_size_request(IMAGE_TILE.0, IMAGE_TILE.1);
        let button = gtk::Button::new();
        button.set_child(Some(&picture));
        button.set_has_frame(false);
        let label = if image.title.is_empty() {
            gettext("Image")
        } else {
            image.title.clone()
        };
        button.set_tooltip_text(Some(&label));
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong(rename_to = source)]
            image.source_url,
            #[strong(rename_to = thumbnail)]
            image.thumbnail_url,
            move |button| {
                view.use_search_image(&source, &thumbnail);
                Self::close_containing_popover(button);
            }
        ));

        let open = suffix_button("web-browser-symbolic", &gettext("Open in browser"));
        open.add_css_class("circular");
        open.set_halign(gtk::Align::End);
        open.set_valign(gtk::Align::Start);
        open.set_margin_top(2);
        open.set_margin_end(2);
        open.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong(rename_to = source)]
            image.source_url,
            move |_| view.open_uri(&source)
        ));

        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&button));
        overlay.add_overlay(&open);
        flow.insert(&overlay, -1);
        picture
    }

    fn use_search_image(&self, source: &str, thumbnail: &str) {
        match self.imp().picker.target() {
            PickTarget::Send => self.stage_remote_image(source, None, ConfirmTarget::Message),
            PickTarget::React(id) => {
                self.stage_remote_image(thumbnail, None, ConfirmTarget::React(id));
            }
        }
    }

    /// Name and type come from the bytes. A URL seldom names them.
    pub(super) fn stage_remote_image(&self, url: &str, name: Option<&str>, target: ConfirmTarget) {
        self.imp().picker.close_shell();
        let url = url.to_owned();
        let stem = name.map(str::to_owned);
        let weak = self.downgrade();
        let stamp = self.imp().compose_generation.current();
        glib::spawn_future_local(async move {
            let bytes = crate::support::runtime::spawn_tokio_try({
                let url = url.clone();
                async move { crate::support::net::fetch_image(&url).await }
            })
            .await;
            let Ok(bytes) = bytes else {
                // No dialog opens, so the click appears to do nothing.
                tracing::warn!("failed to download picture");
                if let Some(view) = weak.upgrade() {
                    view.toast(&gettextrs::gettext("Breve couldn't download that picture"));
                }
                return;
            };
            // A reaction for another room, or a dialog over a closed tab.
            if !weak
                .upgrade()
                .is_some_and(|view| view.still_composing(stamp))
            {
                return;
            }
            let sniffed = gio::content_type_guess(None::<&std::path::Path>, &bytes[..]).0;
            let name = match &stem {
                Some(stem) => {
                    crate::room_files::save_name(&format!("{stem}{}", extension_for_mime(&sniffed)))
                }
                None => image_file_name(&url, &sniffed),
            };
            let size = bytes.len() as u64;
            // Decode from the bytes in memory, not by reading back the file just written.
            let head = &bytes[..bytes.len().min(512)];
            let mime = crate::matrix::media::mime_of(std::path::Path::new(&name), head);
            let path = write_media_temp_async(name.clone(), bytes).await;
            let Some(view) = weak.upgrade().filter(|view| view.still_composing(stamp)) else {
                return;
            };
            let Some(path) = path else {
                tracing::warn!("failed to write downloaded picture to cache");
                view.toast(&gettextrs::gettext("Breve couldn't download that picture"));
                return;
            };
            view.confirm_batch(
                vec![Staged {
                    source: Source::File(path),
                    mime,
                    name,
                    size,
                }],
                &target,
            );
        });
    }

    fn open_uri_button(&self, url: &str) -> gtk::Button {
        let button = suffix_button("web-browser-symbolic", &gettext("Open in browser"));
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong(rename_to = url)]
            url.to_owned(),
            move |_| view.open_uri(&url)
        ));
        button
    }

    // Providers write the URL, so a non-web scheme asks first.
    fn open_uri(&self, uri: &str) {
        crate::support::uri::open_link_from(self, uri);
    }

    pub(super) fn open_search(&self, query: &str) {
        self.ensure_expression_picker();
        // Clone it. The opener's signals can reach this slot again.
        let opener = self
            .imp()
            .picker
            .search_opener
            .borrow()
            .as_ref()
            .map(Rc::clone);
        if let Some(opener) = opener {
            opener(query.to_owned());
        }
    }
}

fn build_provider_bar(
    providers: &'static [crate::search::Provider],
    current: &str,
) -> (gtk::CenterBox, Vec<(&'static str, gtk::ToggleButton)>) {
    let modes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    modes.add_css_class("linked");
    modes.set_halign(gtk::Align::Center);
    let mut buttons: Vec<(&'static str, gtk::ToggleButton)> = Vec::new();
    let mut group: Option<gtk::ToggleButton> = None;
    for provider in providers {
        let button = gtk::ToggleButton::with_label(provider.name);
        match &group {
            Some(first) => button.set_group(Some(first)),
            None => group = Some(button.clone()),
        }
        button.set_active(provider.id == current);
        modes.append(&button);
        buttons.push((provider.id, button));
    }
    if !buttons.iter().any(|(_, b)| b.is_active()) {
        if let Some((_, button)) = buttons.first() {
            button.set_active(true);
        }
    }
    let bar = gtk::CenterBox::new();
    bar.set_margin_top(4);
    bar.set_center_widget(Some(&modes));
    (bar, buttons)
}

fn connect_mode_toggles(tab: &SearchTab, run: &SearchRun, search: &gtk::SearchEntry) {
    for (button, is_image) in [(&tab.web_mode_btn, false), (&tab.image_mode_btn, true)] {
        button.connect_toggled(glib::clone!(
            #[strong]
            run,
            #[weak(rename_to = results_stack)]
            tab.results_stack,
            #[weak(rename_to = provider_bar)]
            tab.provider_bar,
            #[weak(rename_to = image_provider_bar)]
            tab.image_provider_bar,
            #[weak]
            search,
            #[upgrade_or]
            (),
            move |button| {
                if !button.is_active() {
                    return;
                }
                results_stack.set_visible_child_name(if is_image { "images" } else { "web" });
                provider_bar.set_visible(!is_image);
                image_provider_bar.set_visible(is_image);
                if !search.text().trim().is_empty() {
                    run();
                }
            }
        ));
    }
}

fn connect_provider_toggles(
    buttons: &[(&'static str, gtk::ToggleButton)],
    run: &SearchRun,
    search: &gtk::SearchEntry,
    set: fn(&str),
) {
    for (id, button) in buttons {
        let id = *id;
        button.connect_toggled(glib::clone!(
            #[strong]
            run,
            #[weak]
            search,
            #[upgrade_or]
            (),
            move |button| {
                if button.is_active() {
                    set(id);
                    if !search.text().trim().is_empty() {
                        run();
                    }
                }
            }
        ));
    }
}

fn suffix_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(label));
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

pub(super) fn extension_for_mime(mime: &str) -> &'static str {
    match mime {
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/svg+xml" => ".svg",
        "image/avif" => ".avif",
        _ => "",
    }
}

/// Last URL path segment if it names an image file, else a plain name with the extension for
/// `mime`. Always a bare file name, so a hostile URL can't change where the temp file goes.
pub(super) fn image_file_name(url: &str, mime: &str) -> String {
    let extension = extension_for_mime(mime);
    let segment = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('/')
        .find(|segment| segment.contains('.'))
        .map(crate::room_files::save_name)
        .filter(|name| {
            let lower = name.to_lowercase();
            [".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".avif"]
                .iter()
                .any(|known| lower.ends_with(known))
        });
    segment.unwrap_or_else(|| format!("image{extension}"))
}

/// Pages hold up to 30 images. Loading all at once would flood one third-party host.
pub(in crate::chat) const THUMBNAIL_FETCHES: usize = 4;

pub(in crate::chat) async fn load_thumbnail(url: String) -> Option<gdk::Paintable> {
    let bytes = crate::support::runtime::spawn_tokio_try(async move {
        crate::support::net::fetch_image(&url).await
    })
    .await
    .ok()?;
    super::media::tile_paintable(bytes).await
}

/// Tiles gone before their turn are skipped, and a close or a new search ends the work.
pub(in crate::chat) async fn fill_image_tiles<F, Fut>(
    tiles: Vec<(glib::WeakRef<gtk::Picture>, String)>,
    at_once: usize,
    fetch: F,
) where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = Option<gdk::Paintable>>,
{
    for batch in tiles.chunks(at_once.max(1)) {
        let live = batch.iter().filter(|(weak, _)| weak.upgrade().is_some());
        let loads = live.map(|(weak, url)| {
            let fetch = &fetch;
            let weak = weak.clone();
            async move {
                let paintable = fetch(url.clone()).await;
                if let (Some(picture), Some(paintable)) = (weak.upgrade(), paintable) {
                    picture.set_paintable(Some(&paintable));
                }
            }
        });
        futures_util::future::join_all(loads).await;
    }
}

pub(super) fn clear_list(list: &gtk::ListBox) {
    list.remove_all();
}

pub(super) fn clear_flow(flow: &gtk::FlowBox) {
    flow.remove_all();
}

// The field keeps focus, and `status` announces the count (hidden while results
// show).
fn announce_results(status: &gtk::Label, count: usize) {
    crate::support::announce::announce(
        status,
        &crate::support::i18n::ngettext("{n} result", "{n} results", count),
        gtk::AccessibleAnnouncementPriority::Medium,
    );
}

/// Consent callback that runs the search of the picker that asked, looked up by its entry.
pub(in crate::chat) fn search_after_consent(search: &gtk::SearchEntry) -> impl Fn() + 'static {
    let search = search.downgrade();
    move || {
        crate::settings::SEARCH_CONSENT.set(true);
        if let Some(search) = search.upgrade() {
            search.emit_activate();
        }
    }
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    fn result() -> crate::search::SearchResult {
        crate::search::SearchResult {
            title: "Title".to_owned(),
            snippet: String::new(),
            url: "https://example.org/".to_owned(),
        }
    }

    fn image() -> crate::search::ImageResult {
        crate::search::ImageResult {
            title: "Cat".to_owned(),
            thumbnail_url: "https://example.org/t.png".to_owned(),
            source_url: "https://example.org/cat.png".to_owned(),
        }
    }

    #[test]
    fn late_web_answer_writes_no_rows() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        let (list, status) = (gtk::ListBox::new(), gtk::Label::new(None));
        let old = view.imp().picker.search_generation.bump();
        let new = view.imp().picker.search_generation.bump();
        view.land_web_results(old, &list, &status, "ddg", "cats", Ok(vec![result()]));
        assert!(list.first_child().is_none(), "late answer ignored");
        view.land_web_results(new, &list, &status, "ddg", "cats", Ok(vec![result()]));
        assert!(list.first_child().is_some());
    }

    #[test]
    fn late_image_answer_writes_no_tiles() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        let (flow, status) = (gtk::FlowBox::new(), gtk::Label::new(None));
        let old = view.imp().picker.search_generation.bump();
        let new = view.imp().picker.search_generation.bump();
        assert!(view
            .land_image_results(old, &flow, &status, Ok(vec![image()]))
            .is_empty());
        assert!(flow.first_child().is_none(), "late answer ignored");
        assert_eq!(
            view.land_image_results(new, &flow, &status, Ok(vec![image()]))
                .len(),
            1
        );
    }

    #[test]
    fn cleared_query_ignores_late_answer() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        let (list, flow, status) = (
            gtk::ListBox::new(),
            gtk::FlowBox::new(),
            gtk::Label::new(None),
        );
        let pending = view.imp().picker.search_generation.bump();
        view.clear_search(&list, &flow, &status);
        view.land_web_results(pending, &list, &status, "ddg", "cats", Ok(vec![result()]));
        assert!(list.first_child().is_none(), "late answer ignored");
        assert!(view
            .land_image_results(pending, &flow, &status, Ok(vec![image()]))
            .is_empty());
    }
}
