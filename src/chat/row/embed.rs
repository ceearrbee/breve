//! Official `YouTube` or Vimeo player in a row, in a `WebKit` view built on click. All views share
//! one ephemeral session, so no cookie or storage outlives the run.

use std::cell::OnceCell;

use adw::subclass::prelude::*;
use gtk::prelude::*;
use webkit6::prelude::*;

use super::ChatRow;
use crate::domain::video_site::player::{own_page, stays_in_player, PLAY, READY_HANDLER};
use crate::domain::video_site::SiteVideo;

const WIDTH: i32 = 392;
const HEIGHT: i32 = 220;
const NARROWEST: i32 = 200;

// Largest player size that fits `available` pixels, else the column width at 16:9.
// A non-positive width (not laid out yet) gets the largest size.
fn player_size(available: i32) -> (i32, i32) {
    if available <= 0 {
        return (WIDTH, HEIGHT);
    }
    let width = available.clamp(NARROWEST, WIDTH);
    (width, crate::player::state::height_at(WIDTH, HEIGHT, width))
}

thread_local! {
    static SESSION: OnceCell<webkit6::NetworkSession> = const { OnceCell::new() };
}

impl ChatRow {
    /// Replaces any player in the link slot. If it can't start, `url` opens in the browser.
    pub(super) fn embed_site_video(&self, video: &SiteVideo, url: &str) {
        self.stop_embed();
        let imp = self.imp();
        let view = player_view();
        let (width, height) = player_size(imp.content_overlay.width());
        view.set_size_request(width, height);
        let url = url.to_owned();
        view.connect_web_process_terminated(weak!(self as row, move |view, reason| {
            if reason == webkit6::WebProcessTerminationReason::TerminatedByApi {
                return;
            }
            // A recycled row may show another player by now.
            if !row.is_showing_embed(view.upcast_ref()) {
                return;
            }
            tracing::warn!(?reason, "video site player stopped");
            row.stop_embed();
            crate::support::widgets::toast_near(
                &row,
                &gettextrs::gettext("The player stopped. The video opens in the web browser."),
            );
            row.open_uri(&url);
        }));
        view.load_html(
            &video.page(crate::config::WEBSITE),
            Some(crate::config::WEBSITE),
        );
        let slot = self.extras().link_video_slot.get();
        slot.append(&view);
        super::video::show_only(&slot, view.upcast_ref());
        slot.set_visible(true);
        imp.link_embed.replace(Some(view.upcast()));
    }
}

// In an `AppImage`, the player and its libraries live in the image mount, which the `WebKit`
// sandbox can't see. Share the mount read-only before the first player starts.
fn add_appdir_to_sandbox() {
    thread_local! {
        static SHARED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if SHARED.with(|shared| shared.replace(true)) {
        return;
    }
    let Some(bundle) = std::env::var_os("APPDIR").filter(|dir| std::path::Path::new(dir).is_dir())
    else {
        return;
    };
    if let Some(context) = webkit6::WebContext::default() {
        context.add_path_to_sandbox(bundle, true);
    }
}

fn player_view() -> webkit6::WebView {
    add_appdir_to_sandbox();
    let session = SESSION.with(|cell| {
        cell.get_or_init(crate::support::net::ephemeral_web_session)
            .clone()
    });
    let settings = webkit6::Settings::new();
    settings.set_enable_developer_extras(false);
    settings.set_enable_write_console_messages_to_stdout(false);
    settings.set_javascript_can_open_windows_automatically(false);
    settings.set_enable_back_forward_navigation_gestures(false);
    settings.set_media_playback_requires_user_gesture(false);
    // Allows autoplay with sound, as the click on the row is the user gesture.
    let policies = webkit6::WebsitePolicies::builder()
        .autoplay(webkit6::AutoplayPolicy::Allow)
        .build();
    let content = webkit6::UserContentManager::new();
    content.register_script_message_handler(READY_HANDLER, None);
    let view = webkit6::WebView::builder()
        .network_session(&session)
        .settings(&settings)
        .website_policies(&policies)
        .user_content_manager(&content)
        .build();
    // Breve runs the play call, which gives the player the click gesture it waits for.
    content.connect_script_message_received(
        Some(READY_HANDLER),
        weak!(view, move |_, _| {
            view.evaluate_javascript(PLAY, None, None, gtk::gio::Cancellable::NONE, |_| {});
        }),
    );
    view.set_halign(gtk::Align::Start);
    view.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Video player",
    ))]);
    view.connect_decide_policy(|view, decision, kind| {
        let action = decision
            .downcast_ref::<webkit6::NavigationPolicyDecision>()
            .and_then(webkit6::NavigationPolicyDecision::navigation_action);
        let uri = action.as_ref().and_then(target);
        let link_clicked = action
            .as_ref()
            .is_some_and(|action| action.navigation_type() == webkit6::NavigationType::LinkClicked);
        if !goes_to_browser(kind, link_clicked, uri.as_deref()) {
            return false;
        }
        if let Some(uri) = uri {
            crate::support::uri::open_link_from(view, &uri);
        }
        decision.ignore();
        true
    });
    // A main-frame navigation the policy let through, such as a script setting `top.location`,
    // goes to the browser.
    view.connect_load_changed(|view, event| {
        if event != webkit6::LoadEvent::Started {
            return;
        }
        let uri = view.uri();
        if own_page(uri.as_deref(), crate::config::WEBSITE) {
            return;
        }
        view.stop_loading();
        if let Some(uri) = uri {
            crate::support::uri::open_link_from(view, &uri);
        }
    });
    view.connect_create(|view, action| {
        if let Some(uri) = target(action) {
            crate::support::uri::open_link_from(view, &uri);
        }
        None
    });
    view
}

// A new window, or a clicked link to a page that isn't the player, goes to the browser.
fn goes_to_browser(
    kind: webkit6::PolicyDecisionType,
    link_clicked: bool,
    uri: Option<&str>,
) -> bool {
    match kind {
        webkit6::PolicyDecisionType::NewWindowAction => true,
        webkit6::PolicyDecisionType::NavigationAction => {
            link_clicked && !uri.is_some_and(stays_in_player)
        }
        _ => false,
    }
}

fn target(action: &webkit6::NavigationAction) -> Option<String> {
    action.request()?.uri().map(Into::into)
}

pub(super) fn close(widget: &gtk::Widget) {
    if let Some(view) = widget.downcast_ref::<webkit6::WebView>() {
        view.try_close();
    }
}

impl super::ChatRow {
    fn is_showing_embed(&self, view: &gtk::Widget) -> bool {
        self.imp().link_embed.borrow().as_ref() == Some(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_fits_its_column() {
        assert_eq!(player_size(800), (WIDTH, HEIGHT));
        assert_eq!(player_size(300), (300, HEIGHT * 300 / WIDTH));
        assert_eq!(player_size(50).0, NARROWEST);
        assert_eq!(player_size(0), (WIDTH, HEIGHT));
    }

    #[test]
    fn clicked_link_goes_to_browser() {
        use webkit6::PolicyDecisionType as Kind;
        let video_page = Some("https://www.youtube.com/watch?v=abc");
        let own = Some("https://www.youtube-nocookie.com/embed/abc");
        assert!(goes_to_browser(Kind::NavigationAction, true, video_page));
        assert!(goes_to_browser(Kind::NavigationAction, true, None));
        assert!(!goes_to_browser(Kind::NavigationAction, true, own));
        assert!(!goes_to_browser(Kind::NavigationAction, false, video_page));
    }

    #[test]
    fn new_window_goes_to_browser() {
        use webkit6::PolicyDecisionType as Kind;
        assert!(goes_to_browser(Kind::NewWindowAction, false, None));
        assert!(goes_to_browser(
            Kind::NewWindowAction,
            false,
            Some("https://player.vimeo.com/video/1")
        ));
        assert!(!goes_to_browser(
            Kind::Response,
            true,
            Some("https://a.test")
        ));
    }
}
