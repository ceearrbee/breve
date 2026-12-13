//! GIFs tab of the expression picker. A tile sends an `m.image`.
//! GIPHY's terms require its mark under the grid and the creator under each GIF.

use super::*;
use crate::chat::attachments::ConfirmTarget;
use crate::gif::provider::{Provider, GIPHY};
use crate::gif::saved::{List, Saved};
use crate::gif::Gif;

fn giphy_mark(dark: bool) -> String {
    format!(
        "/io/github/ceearrbee/Breve/brand/giphy/powered-by-giphy-{}.png",
        if dark { "dark" } else { "light" }
    )
}

const GIPHY_MARK_WIDTH: i32 = 200;

const GIPHY_MARK_TEXT: &str = "Powered by GIPHY";

#[derive(Clone)]
enum Fetch {
    Search(String),
    Saved(Vec<String>),
}

pub(super) struct ClearPrompt {
    pub(super) name: String,
    pub(super) heading: String,
    pub(super) body: String,
}

pub(super) fn clear_words(list: crate::gif::saved::List) -> ClearPrompt {
    use crate::gif::saved::List;
    let (name, heading, body) = match list {
        List::Recent => (
            gettextrs::gettext("Remove Recent GIFs"),
            gettextrs::gettext("Remove Recent GIFs?"),
            gettextrs::gettext("Removes your list of recently sent GIFs across all devices."),
        ),
        List::Favourites => (
            gettextrs::gettext("Remove Favorite GIFs"),
            gettextrs::gettext("Remove Favorite GIFs?"),
            gettextrs::gettext("Removes all your favorite GIFs across all devices."),
        ),
    };
    ClearPrompt {
        name,
        heading,
        body,
    }
}

impl super::ChatView {
    pub(super) fn build_gif_tab() -> GifTab {
        let (gif_scroller, gif_flow) = Self::make_picker_grid(2, 3);
        let gif_modes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        gif_modes.add_css_class("linked");
        gif_modes.add_css_class("gif-modes");
        gif_modes.set_halign(gtk::Align::Center);
        let gif_trending_btn = gtk::ToggleButton::with_label(&gettextrs::gettext("Trending"));
        gif_trending_btn.set_active(true);
        let gif_recent_btn = gtk::ToggleButton::with_label(&gettextrs::gettext("Recent"));
        gif_recent_btn.set_group(Some(&gif_trending_btn));
        let gif_fav_btn = gtk::ToggleButton::new();
        gif_fav_btn.set_icon_name("starred-symbolic");
        crate::support::widgets::name_control(&gif_fav_btn, &gettextrs::gettext("Favorites"));
        gif_fav_btn.set_group(Some(&gif_trending_btn));
        gif_modes.append(&gif_trending_btn);
        gif_modes.append(&gif_recent_btn);
        gif_modes.append(&gif_fav_btn);
        let gif_clear_btn = gtk::Button::from_icon_name("user-trash-symbolic");
        gif_clear_btn.add_css_class("flat");
        gif_clear_btn.set_visible(false);
        let gif_bar = gtk::CenterBox::new();
        gif_bar.set_margin_bottom(8);
        gif_bar.set_center_widget(Some(&gif_modes));
        gif_bar.set_end_widget(Some(&gif_clear_btn));
        let footer = giphy_footer();
        let gif_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        gif_box.append(&gif_bar);
        gif_box.append(&gif_scroller);
        // Each mark's clamp keeps its width. Spare height doesn't stretch them.
        gif_box.append(
            &adw::Clamp::builder()
                .maximum_size(GIPHY_MARK_WIDTH)
                .tightening_threshold(GIPHY_MARK_WIDTH)
                .child(&footer)
                .build(),
        );
        let no_key = no_key_page();
        let container = gtk::Stack::new();
        container.add_named(&gif_box, Some("grid"));
        container.add_named(&no_key, Some("no-key"));
        GifTab {
            container,
            flow: gif_flow,
            trending_btn: gif_trending_btn,
            recent_btn: gif_recent_btn,
            fav_btn: gif_fav_btn,
            clear_btn: gif_clear_btn,
            footer,
            no_key,
        }
    }

    /// Fills from search results, a saved list or Trending, as the selector says.
    pub(super) fn picker_refresh_gifs(
        &self,
        tab: &GifTab,
        search: &gtk::SearchEntry,
    ) -> std::rc::Rc<dyn Fn()> {
        let GifTab {
            container,
            flow,
            recent_btn,
            fav_btn,
            footer,
            no_key,
            ..
        } = tab;
        std::rc::Rc::new(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            container,
            #[weak]
            flow,
            #[weak]
            recent_btn,
            #[weak]
            fav_btn,
            #[weak]
            footer,
            #[weak]
            no_key,
            #[weak]
            search,
            #[upgrade_or]
            (),
            move || {
                let provider = crate::gif::active();
                let stamp = view.imp().picker.gif_generation.bump();
                let key = crate::gif::api_key(provider);
                apply_provider(&container, &footer, &no_key, provider, key.is_some());
                let Some(key) = key else {
                    return;
                };
                let query = search.text();
                let which = if !query.trim().is_empty() {
                    None
                } else if recent_btn.is_active() {
                    Some(List::Recent)
                } else if fav_btn.is_active() {
                    Some(List::Favourites)
                } else {
                    None
                };
                match which.map(|which| crate::gif::saved::list(provider, which)) {
                    None => {
                        view.fetch_gifs(&flow, provider, key, Fetch::Search(query.into()), stamp);
                    }
                    Some(Saved::Gifs(gifs)) => view.populate_gifs(&flow, provider, &gifs),
                    Some(Saved::Ids(ids)) if ids.is_empty() => flow.remove_all(),
                    Some(Saved::Ids(ids)) => {
                        view.fetch_gifs(&flow, provider, key, Fetch::Saved(ids), stamp);
                    }
                }
            }
        ))
    }

    // Waits for one-time consent before the first request (the provider is a third party).
    // Drops a page that arrives after a newer fill (stale `stamp`) or a provider change.
    fn fetch_gifs(
        &self,
        flow: &gtk::FlowBox,
        provider: &'static Provider,
        key: String,
        fetch: Fetch,
        stamp: u64,
    ) {
        if !crate::gif::has_consent(provider) {
            self.request_gif_consent(
                provider,
                glib::clone!(
                    #[weak(rename_to = view)]
                    self,
                    #[weak]
                    flow,
                    move || {
                        // The dialog can close the picker, which retires `stamp`.
                        let stamp = view.imp().picker.consent_stamp(stamp);
                        view.fetch_gifs(&flow, provider, key.clone(), fetch.clone(), stamp);
                    }
                ),
            );
            return;
        }
        let work = crate::support::runtime::spawn_tokio_try(async move {
            match fetch {
                Fetch::Search(query) => crate::gif::search(provider, &key, &query).await,
                Fetch::Saved(ids) => crate::gif::giphy_gifs(&key, &ids).await,
            }
        });
        let flow = flow.downgrade();
        crate::support::widgets::when_ready(self, work, move |view, results| {
            if let Some(flow) = flow.upgrade() {
                view.land_gifs(&flow, provider, stamp, results);
            }
        });
    }

    pub(super) fn land_gifs(
        &self,
        flow: &gtk::FlowBox,
        provider: &'static Provider,
        stamp: u64,
        results: Result<Vec<Gif>, String>,
    ) {
        if !self.imp().picker.gif_generation.is_current(stamp)
            || crate::gif::active().id != provider.id
        {
            return;
        }
        match results {
            Ok(gifs) => self.populate_gifs(flow, provider, &gifs),
            Err(error) => {
                flow.remove_all();
                tracing::warn!(%error, "GIF search failed");
                self.toast(&gettextrs::gettext("Couldn't search GIFs"));
            }
        }
    }

    fn request_gif_consent(&self, provider: &'static Provider, then: impl Fn() + 'static) {
        crate::support::widgets::ask(
            self,
            &gettextrs::gettext("Search GIFs?"),
            &consent_words(provider),
            &gettextrs::gettext("Search GIFs"),
            move || {
                crate::gif::give_consent(provider);
                then();
            },
        );
    }

    fn populate_gifs(&self, flow: &gtk::FlowBox, provider: &'static Provider, gifs: &[Gif]) {
        flow.remove_all();
        let tiles: Vec<_> = gifs
            .iter()
            .map(|gif| self.add_gif_item(flow, provider, gif))
            .collect();
        glib::spawn_future_local(super::expression_search::fill_image_tiles(
            tiles,
            super::expression_search::THUMBNAIL_FETCHES,
            super::expression_search::load_thumbnail,
        ));
    }

    // Sending adds the GIF to Recent. The caller loads the returned image from its preview URL.
    fn add_gif_item(
        &self,
        flow: &gtk::FlowBox,
        provider: &'static Provider,
        gif: &Gif,
    ) -> (glib::WeakRef<gtk::Picture>, String) {
        let (button, picture) = gif_tile(gif);
        let sent = gif.clone();
        button.connect_clicked(weak!(self as view, move |button| {
            crate::gif::saved::record_recent(provider, &sent);
            view.use_gif(&sent);
            Self::close_containing_popover(button);
        }));
        let overlay = gtk::Overlay::new();
        overlay.add_css_class("gif-tile-overlay");
        overlay.set_child(Some(&button));
        overlay.add_overlay(&gif_star(provider, gif));
        if provider.id == GIPHY.id {
            let tile = gtk::Box::new(gtk::Orientation::Vertical, 2);
            tile.append(&overlay);
            tile.append(&creator_label(gif.creator.as_deref()));
            flow.insert(&tile, -1);
        } else {
            flow.insert(&overlay, -1);
        }

        (picture.downgrade(), gif.preview_url.clone())
    }

    // Sends `gif` as a message, or its small preview as a reaction (icon size, so the full file
    // isn't needed). This is the one place that sends a GIF, and it uploads the file. Both
    // providers forbid copying their media without written approval. If approval is refused,
    // this must send a link.
    fn use_gif(&self, gif: &Gif) {
        let name = crate::gif::upload_name(gif);
        match self.imp().picker.target() {
            PickTarget::Send => {
                self.stage_remote_image(&gif.full_url, name.as_deref(), ConfirmTarget::Message);
            }
            PickTarget::React(id) => {
                self.stage_remote_image(
                    &gif.preview_url,
                    name.as_deref(),
                    ConfirmTarget::React(id),
                );
            }
        }
    }
}

fn gif_tile(gif: &Gif) -> (gtk::Button, gtk::Picture) {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_size_request(120, 96);
    let button = gtk::Button::new();
    button.set_child(Some(&picture));
    button.set_has_frame(false);
    button.add_css_class("gif-tile");
    button.set_overflow(gtk::Overflow::Hidden);
    let label = if gif.title.is_empty() {
        gettextrs::gettext("GIF")
    } else {
        gif.title.clone()
    };
    button.set_tooltip_text(Some(&label));
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    (button, picture)
}

fn gif_star(provider: &'static Provider, gif: &Gif) -> gtk::ToggleButton {
    let icon = |on: bool| {
        if on {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        }
    };
    let favourite = crate::gif::saved::is_favourite(provider, gif);
    let star = gtk::ToggleButton::new();
    star.set_icon_name(icon(favourite));
    star.set_active(favourite);
    star.set_halign(gtk::Align::End);
    star.set_valign(gtk::Align::Start);
    star.set_margin_top(4);
    star.set_margin_end(4);
    star.set_tooltip_text(Some(&gettextrs::gettext("Favorite")));
    star.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Favorite",
    ))]);
    star.add_css_class("flat");
    star.add_css_class("circular");
    star.add_css_class("gif-star");
    let gif = gif.clone();
    star.connect_toggled(move |star| {
        let on = star.is_active();
        if !crate::gif::saved::set_favourite(provider, &gif, on) {
            crate::support::widgets::toast_near(star, &not_loaded());
            // The save failed, so revert the star to match the list. Reverting fires `toggled`
            // again, with a state the list already has.
            star.set_active(!on);
        }
        star.set_icon_name(icon(star.is_active()));
    });
    star
}

fn not_loaded() -> String {
    gettextrs::gettext("Saved items aren't ready yet. Try again in a moment.")
}

fn creator_label(creator: Option<&str>) -> gtk::Label {
    let creator = creator.unwrap_or_default();
    let label = gtk::Label::builder()
        .label(creator)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(14)
        .css_classes(["caption", "dimmed"])
        .build();
    if !creator.is_empty() {
        label.set_tooltip_text(Some(creator));
        label.update_property(&[gtk::accessible::Property::Description(creator)]);
    }
    label
}

fn giphy_footer() -> gtk::Picture {
    let manager = adw::StyleManager::default();
    let picture = gtk::Picture::for_resource(&giphy_mark(manager.is_dark()));
    picture.set_can_shrink(true);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_margin_top(4);
    picture.set_margin_bottom(2);
    picture.set_alternative_text(Some(GIPHY_MARK_TEXT));
    picture.update_property(&[gtk::accessible::Property::Label(GIPHY_MARK_TEXT)]);
    picture.set_visible(false);
    let handler = manager.connect_dark_notify(weak!(picture, move |manager| {
        picture.set_resource(Some(&giphy_mark(manager.is_dark())));
    }));
    crate::support::widgets::on_destroy(&picture, move || {
        adw::StyleManager::default().disconnect(handler);
    });
    picture
}

// Shows the grid when a key is set and the page on how to get one otherwise. It runs on each
// refresh, so a key or provider chosen in Settings applies at once.
fn apply_provider(
    stack: &gtk::Stack,
    footer: &gtk::Picture,
    no_key: &adw::StatusPage,
    provider: &Provider,
    has_key: bool,
) {
    footer.set_visible(provider.id == GIPHY.id);
    no_key.set_description(Some(&no_key_words(provider)));
    stack.set_visible_child_name(if has_key { "grid" } else { "no-key" });
}

fn consent_words(provider: &Provider) -> String {
    gettextrs::gettext(
        "Searching for GIFs sends your query, device language, and country to {provider}, \
         a third-party service. Your recent and favorite GIFs are saved to your account \
         to sync across devices. Continue?",
    )
    .replace("{provider}", provider.name)
}

fn no_key_words(provider: &Provider) -> String {
    gettextrs::gettext(
        "GIF search uses {provider}, which requires your own free API key in Settings. \
         Your search queries are sent to {provider}.",
    )
    .replace("{provider}", provider.name)
}

fn no_key_page() -> adw::StatusPage {
    let add = gtk::Button::with_label(&gettextrs::gettext("Add API Key"));
    add.add_css_class("pill");
    add.add_css_class("suggested-action");
    add.set_halign(gtk::Align::Center);
    add.set_action_name(Some("app.preferences-page"));
    add.set_action_target_value(Some(&"privacy".to_variant()));
    adw::StatusPage::builder()
        .icon_name("dialog-password-symbolic")
        .title(gettextrs::gettext("GIF Search Requires an API Key"))
        .child(&add)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gif::provider::KLIPY;

    fn gif(creator: Option<&str>) -> Gif {
        Gif {
            id: "id-1".to_owned(),
            title: "Happy Dog GIF".to_owned(),
            preview_url: "fw-1".to_owned(),
            full_url: "original-1".to_owned(),
            creator: creator.map(str::to_owned),
        }
    }

    #[test]
    fn saved_lists_have_own_clear() {
        use crate::gif::saved::List;
        let recent = clear_words(List::Recent);
        let favorites = clear_words(List::Favourites);
        assert_ne!(recent.name, favorites.name);
        assert_ne!(recent.heading, favorites.heading);
        assert!(!recent.body.is_empty() && !favorites.body.is_empty());
    }

    #[test]
    fn keyless_gif_tab_says_how() {
        skip_without_gtk!();
        let tab = crate::chat::ChatView::build_gif_tab();
        apply_provider(&tab.container, &tab.footer, &tab.no_key, &GIPHY, false);
        assert_eq!(
            tab.container.visible_child_name().as_deref(),
            Some("no-key")
        );
        assert!(tab
            .no_key
            .description()
            .is_some_and(|d| d.contains("GIPHY")));
        apply_provider(&tab.container, &tab.footer, &tab.no_key, &KLIPY, true);
        assert_eq!(tab.container.visible_child_name().as_deref(), Some("grid"));
        assert!(tab
            .no_key
            .description()
            .is_some_and(|d| d.contains("KLIPY")));
    }

    #[test]
    fn giphy_tab_shows_mark() {
        skip_without_gtk!();
        let tab = crate::chat::ChatView::build_gif_tab();
        apply_provider(&tab.container, &tab.footer, &tab.no_key, &GIPHY, true);
        assert!(tab.footer.is_visible());
        assert_eq!(
            tab.footer.alternative_text().as_deref(),
            Some("Powered by GIPHY")
        );
        apply_provider(&tab.container, &tab.footer, &tab.no_key, &KLIPY, true);
        assert!(!tab.footer.is_visible());
    }

    #[test]
    fn marks_are_in_resource() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let xml =
            std::fs::read_to_string(root.join("src/breve.gresource.xml")).expect("the gresource");
        for dark in [false, true] {
            let path = giphy_mark(dark);
            let file = path.trim_start_matches("/io/github/ceearrbee/Breve/");
            assert!(xml.contains(&format!("<file>{file}</file>")), "{file}");
            assert!(root.join("src").join(file).is_file(), "{file}");
        }
    }

    #[test]
    fn giphy_tile_names_its_creator() {
        skip_without_gtk!();
        let view = crate::chat::ChatView::default();
        let flow = gtk::FlowBox::new();
        view.add_gif_item(&flow, &GIPHY, &gif(Some("Some Studio")));
        view.add_gif_item(&flow, &GIPHY, &gif(None));
        view.add_gif_item(&flow, &KLIPY, &gif(None));
        let tile = |n: i32| flow.child_at_index(n).and_then(|child| child.child());
        let caption = |n: i32| {
            tile(n)
                .and_downcast::<gtk::Box>()
                .and_then(|tile| tile.last_child())
                .and_downcast::<gtk::Label>()
        };
        assert_eq!(
            caption(0).map(|l| l.label()).as_deref(),
            Some("Some Studio")
        );
        assert_eq!(caption(1).map(|l| l.label()).as_deref(), Some(""));
        assert!(
            tile(2).and_downcast::<gtk::Overlay>().is_some(),
            "no caption"
        );
    }

    #[test]
    fn consent_names_provider() {
        let words = consent_words(&GIPHY);
        assert!(words.contains("to GIPHY,"));
        assert!(words.contains("device language, and country"));
        assert!(!words.contains("stay on this device"));
        assert!(consent_words(&KLIPY).contains("to KLIPY,"));
    }

    #[test]
    fn no_key_opens_privacy_page() {
        skip_without_gtk!();
        let page = no_key_page();
        let button = page
            .child()
            .and_downcast::<gtk::Button>()
            .expect("the page holds a button");
        assert_eq!(
            button.action_name().as_deref(),
            Some("app.preferences-page")
        );
        assert_eq!(
            button
                .action_target_value()
                .and_then(|v| v.str().map(str::to_owned)),
            Some("privacy".to_owned())
        );
    }

    #[test]
    #[ignore = "writes PNG files; run it to look at the picker"]
    fn render_gif_tab_figure() {
        skip_without_gtk!();
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        crate::home::figures::load_style();
        let manager = adw::StyleManager::default();
        for (scheme, name) in [
            (adw::ColorScheme::ForceLight, "light"),
            (adw::ColorScheme::ForceDark, "dark"),
        ] {
            manager.set_color_scheme(scheme);
            let tab = crate::chat::ChatView::build_gif_tab();
            for index in 0..6 {
                let (button, picture) = gif_tile(&gif(None));
                if index % 3 != 1 {
                    picture.set_paintable(Some(&crate::chat::tests::solid_paintable(200, 112)));
                }
                let overlay = gtk::Overlay::new();
                overlay.add_css_class("gif-tile-overlay");
                overlay.set_child(Some(&button));
                overlay.add_overlay(&gif_star(&KLIPY, &gif(None)));
                tab.flow.insert(&overlay, -1);
            }
            let popover = gtk::Box::new(gtk::Orientation::Vertical, 0);
            popover.add_css_class("expression-popover");
            popover.add_css_class("view");
            popover.set_margin_top(12);
            popover.set_margin_start(12);
            popover.set_margin_end(12);
            popover.append(&tab.container);
            crate::home::figures::render(
                &popover,
                420,
                420,
                &format!("{directory}/gif-tab-{name}.png"),
            );
        }
    }
}
