//! One path out of Breve to another application. Each open parents the launch on a window with a
//! live surface, or reports the failure at once.

use adw::prelude::*;
use gtk::gio;

/// Schemes of a link that opens without asking: web and mail.
pub(crate) const PLAIN_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

// Fields of a `mailto:` link (RFC 6068) that only fill in a message. A mail
// application can read another field, such as `attach`, as a file to send.
const MAIL_FIELDS: [&str; 5] = ["to", "cc", "bcc", "subject", "body"];

/// Whether a link in a message opens at once. A `file:`, `smb:` or other scheme reaches a
/// handler the sender chose. The user sees it first. A mail link with a field beyond the
/// message text is treated the same.
pub(crate) fn opens_at_once(uri: &str) -> bool {
    url::Url::parse(uri).is_ok_and(|url| {
        PLAIN_SCHEMES.contains(&url.scheme())
            && (url.scheme() != "mailto"
                || url.query_pairs().all(|(field, _)| {
                    MAIL_FIELDS
                        .iter()
                        .any(|known| field.eq_ignore_ascii_case(known))
                }))
    })
}

/// Whether `uri` is an `http` or `https` URL, the only kind a homeserver names.
pub(crate) fn is_web(uri: &str) -> bool {
    url::Url::parse(uri).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

/// Opens a page the homeserver named, such as an account page. Another scheme asks first.
pub(crate) fn open_server_page_from(widget: &impl IsA<gtk::Widget>, uri: &str) {
    if is_web(uri) {
        open_from(widget, uri);
    } else {
        open_link_from(widget, uri);
    }
}

/// Opens a link from a message, from the window of `widget`. Another scheme opens
/// only after the user reads the full URL and agrees.
pub(crate) fn open_link_from(widget: &impl IsA<gtk::Widget>, uri: &str) {
    if opens_at_once(uri) {
        open_from(widget, uri);
        return;
    }
    let owned = uri.to_owned();
    let anchor = widget.as_ref().clone();
    let dialog = crate::support::widgets::confirm_dialog(
        &gettextrs::gettext("Open This Address?"),
        &gettextrs::gettext(
            "This address isn't a web or email address. Another application on this computer will open it.",
        ),
        &gettextrs::gettext("Open"),
        adw::ResponseAppearance::Destructive,
        move || open_from(&anchor, &owned),
    );
    // Strip bidi and invisible characters. The URL then reads in its real order.
    let address = gtk::Label::builder()
        .label(crate::support::chars::visible(uri))
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::Char)
        .selectable(true)
        .css_classes(["monospace"])
        .build();
    dialog.set_extra_child(Some(&address));
    dialog.present(Some(widget.as_ref()));
}

fn is_place(uri: &str) -> bool {
    url::Url::parse(uri).is_ok_and(|url| url.scheme() == "geo")
}

/// Opens the location a message shares. The sender writes it, and a non-`geo:` URI asks first.
pub(crate) fn open_place_from(widget: &impl IsA<gtk::Widget>, uri: &str) {
    if is_place(uri) {
        open_from(widget, uri);
    } else {
        open_link_from(widget, uri);
    }
}

/// Opens `uri` in the application that handles it, from the window of `widget`. A
/// failure goes to the log only.
pub(crate) fn open_from(widget: &impl IsA<gtk::Widget>, uri: &str) {
    let window = widget.as_ref().root().and_downcast::<gtk::Window>();
    launch(uri, window, |_| {});
}

pub(crate) fn open(uri: &str) {
    launch(uri, None, |_| {});
}

/// Opens `uri` and reports whether an application took it. `done` runs once, on the
/// main thread.
pub(crate) fn open_and_report(uri: &str, done: impl FnOnce(bool) + 'static) {
    launch(uri, None, done);
}

fn launch(uri: &str, preferred: Option<gtk::Window>, done: impl FnOnce(bool) + 'static) {
    let parent = parent_for(preferred, application_windows(), usable);
    if crate::support::wsl::windows_first(uri) {
        let owned = uri.to_owned();
        crate::support::wsl::open_on_windows(uri, move |opened| {
            if opened {
                done(true);
            } else {
                launch_gtk(&owned, parent.as_ref(), true, done);
            }
        });
        return;
    }
    launch_gtk(uri, parent.as_ref(), false, done);
}

// Hands `uri` to GTK. Under WSL a refusal goes to Windows, unless Windows already had it.
fn launch_gtk(
    uri: &str,
    parent: Option<&gtk::Window>,
    windows_tried: bool,
    done: impl FnOnce(bool) + 'static,
) {
    let launcher = gtk::UriLauncher::new(uri);
    let owned = uri.to_owned();
    launcher.launch(parent, gio::Cancellable::NONE, move |result| {
        if let Err(ref error) = result {
            tracing::warn!(%error, "no other application accepted address");
            if crate::support::wsl::is_wsl() && !windows_tried {
                crate::support::wsl::open_on_windows(&owned, done);
                return;
            }
        }
        done(result.is_ok());
    });
}

// A window's surface exists only after it is mapped, so a launch can't name it earlier.
fn usable(window: &gtk::Window) -> bool {
    window.is_mapped()
}

// The window the launch names: one with a surface, else any window. A window
// without a surface is no worse than none.
fn parent_for<T: Clone>(
    preferred: Option<T>,
    others: Vec<T>,
    usable: impl Fn(&T) -> bool,
) -> Option<T> {
    choose(preferred.clone(), others.clone(), usable)
        .or_else(|| choose(preferred, others, |_| true))
}

fn choose<T: Clone>(
    preferred: Option<T>,
    others: impl IntoIterator<Item = T>,
    usable: impl Fn(&T) -> bool,
) -> Option<T> {
    if let Some(window) = preferred.filter(|window| usable(window)) {
        return Some(window);
    }
    others.into_iter().find(|window| usable(window))
}

fn application_windows() -> Vec<gtk::Window> {
    let Some(app) = gio::Application::default().and_downcast::<gtk::Application>() else {
        return Vec::new();
    };
    let active = app.active_window();
    let mut windows: Vec<gtk::Window> = active.clone().into_iter().collect();
    windows.extend(
        app.windows()
            .into_iter()
            .filter(|window| Some(window) != active.as_ref()),
    );
    windows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_https_are_web() {
        assert!(is_web("https://matrix.example/account"));
        assert!(is_web(
            "http://localhost:8008/_matrix/client/v3/login/sso/redirect"
        ));
        for other in [
            "mailto:a@example.org",
            "magnet:?xt=1",
            "file:///etc",
            "x-handler:run",
            "",
        ] {
            assert!(!is_web(other), "{other}");
        }
    }

    #[test]
    fn web_or_mail_opens_now() {
        assert!(opens_at_once("https://example.org/a"));
        assert!(opens_at_once("HTTP://example.org"));
        assert!(opens_at_once("mailto:a@example.org"));
        for asked in [
            "file:///etc/passwd",
            "smb://host/share",
            "sftp://host/x",
            "javascript:alert(1)",
            "ms-settings:",
            "no scheme",
            "",
        ] {
            assert!(!opens_at_once(asked), "{asked}");
        }
    }

    #[test]
    fn mail_extra_fields_ask_first() {
        assert!(opens_at_once("mailto:a@example.org?subject=Hi&body=Text"));
        assert!(opens_at_once("mailto:a@example.org?cc=b@example.org"));
        for asked in [
            "mailto:a@example.org?attach=/home/u/.ssh/id_rsa",
            "mailto:a@example.org?subject=x&Attachment=file:///etc/passwd",
            "mailto:a@example.org?x-unknown=1",
        ] {
            assert!(!opens_at_once(asked), "{asked}");
        }
    }

    #[test]
    fn only_geo_address_is_place() {
        assert!(is_place("geo:51.05,-114.07"));
        assert!(is_place("GEO:51.05,-114.07;u=35"));
        for other in [
            "file:///etc/passwd",
            "smb://host/share",
            "https://maps.example.org/?q=1",
            "geo",
            "",
        ] {
            assert!(!is_place(other), "{other}");
        }
    }

    #[test]
    fn preferred_window_wins() {
        let chosen = choose(Some("dialog"), vec!["main"], |_| true);
        assert_eq!(chosen, Some("dialog"));
    }

    #[test]
    fn unmapped_preference_falls_through() {
        let chosen = choose(Some("hidden"), vec!["also-hidden", "main"], |window| {
            *window == "main"
        });
        assert_eq!(chosen, Some("main"));
    }

    #[test]
    fn first_serving_window_answers() {
        let chosen = choose(None, vec!["hidden", "main", "other"], |window| {
            *window != "hidden"
        });
        assert_eq!(chosen, Some("main"));
    }

    #[test]
    fn no_server_window_no_parent() {
        let chosen = choose(Some("hidden"), vec!["also-hidden"], |_| false);
        assert_eq!(chosen, None);
    }

    #[test]
    fn surfaceless_window_answers_last() {
        let chosen = parent_for(None, vec!["hidden"], |_| false);
        assert_eq!(chosen, Some("hidden"));
    }

    #[test]
    fn no_windows_gives_no_parent() {
        let chosen: Option<&str> = parent_for(None, Vec::new(), |_| true);
        assert_eq!(chosen, None);
    }
}
