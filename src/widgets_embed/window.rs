//! A window of its own for one widget. The page stays in its origin, links elsewhere and new
//! windows go to the browser, and camera, microphone and location requests are refused.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use adw::prelude::*;
use url::Url;
use webkit6::prelude::*;

use super::bridge::Bridge;
use super::host::WidgetHost;
use super::{gesture, protocol};
use crate::matrix::RoomWidget;

// A web view has no natural size, so the window opens at the size of a small browser window.
const WIDTH: i32 = 900;
const HEIGHT: i32 = 640;

thread_local! {
    // One network session per account, kept for the run.
    static SESSIONS: RefCell<HashMap<String, webkit6::NetworkSession>> = RefCell::default();
    // Open widget windows, closed at the end of each session.
    static WINDOWS: RefCell<Vec<glib::WeakRef<adw::Window>>> = RefCell::default();
}

fn track(window: &adw::Window) {
    WINDOWS.with(|open| {
        let mut open = open.borrow_mut();
        open.retain(|weak| weak.upgrade().is_some());
        open.push(window.downgrade());
    });
}

/// Closes each widget window, and its driver ends with the client.
pub(super) fn close_windows() {
    // A close runs the close handler at once, so take the list first.
    let open = WINDOWS.with(RefCell::take);
    for window in open.iter().filter_map(glib::WeakRef::upgrade) {
        window.close();
    }
}

/// Closes the windows and drops the account's session. Returns the session, whose data the
/// network process can still write until a clear.
pub(super) fn forget_account(user_id: &str) -> Option<webkit6::NetworkSession> {
    close_windows();
    SESSIONS.with(|sessions| sessions.borrow_mut().remove(user_id))
}

/// Persistent session of `user`, whose data stays on disk so a widget login survives a restart.
pub(super) fn session_for(user: &str) -> webkit6::NetworkSession {
    SESSIONS.with(|sessions| {
        sessions
            .borrow_mut()
            .entry(user.to_owned())
            .or_insert_with(|| {
                use crate::support::paths::{cache_root, data_root, profile_dir};
                let (data, cache) = super::session::dirs(
                    &profile_dir(&data_root()),
                    &profile_dir(&cache_root()),
                    user,
                );
                // A path that isn't UTF-8 gets an ephemeral session. WebKit would otherwise take
                // its shared directories, which another account can read.
                let (Some(data_dir), Some(cache_dir)) = (data.to_str(), cache.to_str()) else {
                    return crate::support::net::ephemeral_web_session();
                };
                // The cookie file needs its directory before the first load.
                crate::logging::warn_err(
                    "failed to create widget data directory",
                    crate::support::paths::create_private_dir(&data),
                );
                let session = webkit6::NetworkSession::new(Some(data_dir), Some(cache_dir));
                if let (Some(cookies), Some(file)) = (
                    session.cookie_manager(),
                    super::session::cookie_file(&data).to_str(),
                ) {
                    cookies.set_persistent_storage(file, webkit6::CookiePersistentStorage::Sqlite);
                }
                crate::support::net::apply_to_web(&session);
                session
            })
            .clone()
    })
}

/// Opens `widget` of `room` at `url` (placeholders filled) in its own window over `parent`. A view
/// on another surface moves into the window. `of_account` marks an `m.widgets` widget.
pub(crate) fn present(
    parent: &impl IsA<gtk::Widget>,
    room: &matrix_sdk::Room,
    widget: &RoomWidget,
    url: &Url,
    of_account: bool,
) {
    let host = if of_account {
        super::host::account_widget_host(parent, room, widget, url)
    } else {
        super::host::widget_host(parent, room, widget, url)
    };
    if let Some(host) = host {
        host_in_window(parent, &host);
    }
}

/// Pops a docked view into its own window over `parent`. The live page moves. Closing ends it.
pub(crate) fn host_in_window(parent: &impl IsA<gtk::Widget>, host: &Rc<WidgetHost>) {
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(host.title(), host.page_host())));
    let slot = adw::Bin::new();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&slot));
    let window = adw::Window::builder()
        .title(host.title())
        .default_width(WIDTH)
        .default_height(HEIGHT)
        .content(&toolbar)
        .build();
    if let Some(root) = parent.as_ref().root().and_downcast::<gtk::Window>() {
        window.set_transient_for(Some(&root));
    }
    host.show_in(&slot);
    // A close ends the driver, unless the view moved on.
    let held = Rc::clone(host);
    let shown = slot.clone();
    window.connect_close_request(move |_| {
        if held.is_in(&shown) {
            super::host::end(&held);
        }
        glib::Propagation::Proceed
    });
    let weak = window.downgrade();
    slot.connect_child_notify(move |slot| {
        if slot.child().is_none() {
            // Not inside a close request of the window itself.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(window) = weak.upgrade() {
                    window.close();
                }
            });
        }
    });
    track(&window);
    window.present();
}

/// The view of the page at `url`. The scripts of a bridge go only into pages that match its pattern
/// (`protocol::origin_pattern`). A plain page gets no script and no handler.
pub(super) fn widget_view(
    session: &webkit6::NetworkSession,
    url: &Url,
    bridge: Option<(&str, &Rc<RefCell<Bridge>>)>,
) -> webkit6::WebView {
    let settings = webkit6::Settings::new();
    settings.set_enable_developer_extras(false);
    settings.set_enable_write_console_messages_to_stdout(false);
    settings.set_javascript_can_open_windows_automatically(false);
    settings.set_enable_back_forward_navigation_gestures(false);
    let content = content_manager(bridge.map(|(pattern, _)| pattern));
    let view = webkit6::WebView::builder()
        .network_session(session)
        .settings(&settings)
        .user_content_manager(&content)
        .vexpand(true)
        .hexpand(true)
        .build();
    view.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Widget",
    ))]);
    let bridge = bridge.map(|(_, bridge)| Rc::clone(bridge));
    if let Some(bridge) = bridge.clone() {
        content.connect_script_message_received(
            Some(protocol::HANDLER),
            weak!(view, move |_, value| {
                bridge
                    .borrow()
                    .on_page_message(&view, value.to_str().as_str());
            }),
        );
    }
    // A main-frame load off the widget's origin stops, a sign-in on another host included. It goes
    // to the browser only after a user gesture, which keeps a `location` loop from opening
    // anything. Redirects keep their load's answer. One gesture opens one page, at most one a
    // second.
    let opens = Rc::new(gesture::Opens::default());
    let origin = url.clone();
    view.connect_load_changed(glib::clone!(
        #[strong]
        bridge,
        #[strong]
        origin,
        #[strong]
        opens,
        move |view, event| {
            let step = match event {
                webkit6::LoadEvent::Started => protocol::Load::Started,
                webkit6::LoadEvent::Redirected => protocol::Load::Redirected,
                webkit6::LoadEvent::Committed => protocol::Load::Committed,
                webkit6::LoadEvent::Finished => protocol::Load::Finished,
                _ => return,
            };
            let uri = view.uri();
            let inside = protocol::same_origin(&origin, uri.as_deref());
            let action = protocol::on_load(step, inside, opens.kept());
            if action.leave {
                view.stop_loading();
            }
            if action.open && opens.take(Instant::now()) {
                if let Some(uri) = uri.as_deref() {
                    crate::support::uri::open_link_from(view, uri);
                }
            }
            let Some(bridge) = bridge.as_ref() else {
                return;
            };
            match action.driver {
                protocol::Driver::Keep => {}
                protocol::Driver::Renew => bridge.borrow_mut().renew(),
                protocol::Driver::Start => bridge.borrow_mut().start(view),
            }
        }
    ));
    let origin = url.clone();
    let create_opens = opens.clone();
    view.connect_decide_policy(move |view, decision, kind| {
        decide(view, decision, kind, &origin, &opens)
    });
    view.connect_create(move |view, action| {
        if let Some(uri) = action.request().and_then(|request| request.uri()) {
            if create_opens.take(Instant::now()) {
                crate::support::uri::open_link_from(view, &uri);
            }
        }
        None
    });
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    view.load_uri(url.as_str());
    view
}

// The scripts and the handler of a bridge, for pages that match `pattern`. None for a plain page.
fn content_manager(pattern: Option<&str>) -> webkit6::UserContentManager {
    let content = webkit6::UserContentManager::new();
    if let Some(pattern) = pattern {
        content.add_script(&webkit6::UserScript::new(
            &protocol::page_script(),
            webkit6::UserContentInjectedFrames::TopFrame,
            webkit6::UserScriptInjectionTime::Start,
            &[pattern],
            &[],
        ));
        // The handler lives in a world of its own that no script of the page or a frame can reach.
        content.add_script(&webkit6::UserScript::for_world(
            &protocol::bridge_script(),
            webkit6::UserContentInjectedFrames::TopFrame,
            webkit6::UserScriptInjectionTime::Start,
            protocol::WORLD,
            &[pattern],
            &[],
        ));
        content.register_script_message_handler(protocol::HANDLER, Some(protocol::WORLD));
    }
    content
}

// A link or form to another origin goes to the browser, as does a new window. A load the page
// starts itself, such as a frame, stays. A download the widget starts stays out of the browser.
fn decide(
    view: &webkit6::WebView,
    decision: &webkit6::PolicyDecision,
    kind: webkit6::PolicyDecisionType,
    widget: &Url,
    opens: &gesture::Opens,
) -> bool {
    let action = decision
        .downcast_ref::<webkit6::NavigationPolicyDecision>()
        .and_then(webkit6::NavigationPolicyDecision::navigation_action);
    if kind == webkit6::PolicyDecisionType::NavigationAction {
        if let Some(action) = action.as_ref().filter(|action| !action.is_redirect()) {
            opens.note(action.is_user_gesture());
        }
    }
    let uri = action
        .as_ref()
        .and_then(webkit6::NavigationAction::request)
        .and_then(|request| request.uri())
        .map(String::from);
    let step = match kind {
        webkit6::PolicyDecisionType::NewWindowAction => protocol::Move::NewWindow,
        webkit6::PolicyDecisionType::NavigationAction => match action
            .as_ref()
            .map(webkit6::NavigationAction::navigation_type)
        {
            Some(webkit6::NavigationType::LinkClicked) => protocol::Move::Link,
            Some(
                webkit6::NavigationType::FormSubmitted | webkit6::NavigationType::FormResubmitted,
            ) => protocol::Move::Form,
            _ => protocol::Move::Other,
        },
        _ => protocol::Move::Other,
    };
    let leaves = protocol::navigates_away(step, protocol::same_origin(widget, uri.as_deref()));
    let gesture = action.as_ref().is_some_and(|action| {
        gesture::gesture_of(action.is_redirect(), action.is_user_gesture(), opens.kept())
    });
    match protocol::on_navigation(leaves, gesture) {
        protocol::Navigation::Stay => return false,
        protocol::Navigation::Browser => {
            if let Some(uri) = uri.filter(|_| opens.take(Instant::now())) {
                crate::support::uri::open_link_from(view, &uri);
            }
        }
        protocol::Navigation::Drop => {}
    }
    decision.ignore();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_end_closes_widget_windows() {
        skip_without_gtk!();
        let window = adw::Window::new();
        track(&window);
        window.present();
        crate::test_support::pump();
        close_windows();
        crate::test_support::pump();
        assert!(!window.is_visible());
        assert!(WINDOWS.with(|open| open.borrow().is_empty()));
    }
}
