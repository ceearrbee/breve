//! Application-wide signals that keep every window in sync. A listener lasts as long as the
//! widget it belongs to.

use super::*;

/// The running application. `None` in a test with no application.
pub(crate) fn instance() -> Option<MatrixClientApplication> {
    gio::Application::default().and_downcast::<MatrixClientApplication>()
}

/// Notifies windows that the sender doesn't own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Profile,
    /// A contact card (nickname or note) changed.
    Contacts,
    Identities,
    /// See [`unread_total`].
    Unread,
    /// See [`crate::appearance::interface_scale`].
    InterfaceScale,
    SpaceOrder,
    /// Drafts from the last session loaded. See [`crate::chat::load_drafts`].
    Drafts,
    /// A composer saved its draft. Another view of the same room or thread shows it.
    DraftChanged,
    /// An invite or a knock changed. See [`crate::requests`].
    Knocks,
    /// Account media preview settings changed. See [`crate::matrix::media_preview`].
    MediaPreview,
    /// The homeserver connection went up or down. See [`crate::shell::connection::current`].
    Connection,
    /// The desktop's 12/24-hour clock changed, or the computer woke from sleep. See
    /// [`crate::support::desktop_clock`].
    Clock,
    /// The desktop changed between light and dark, or changed its contrast.
    Look,
}

impl Signal {
    pub(super) const ALL: [Self; 13] = [
        Self::Profile,
        Self::Contacts,
        Self::Identities,
        Self::Unread,
        Self::InterfaceScale,
        Self::SpaceOrder,
        Self::Drafts,
        Self::DraftChanged,
        Self::Knocks,
        Self::MediaPreview,
        Self::Connection,
        Self::Clock,
        Self::Look,
    ];

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Profile => "profile-changed",
            Self::Contacts => "contacts-changed",
            Self::Identities => "identities-changed",
            Self::Unread => "unread-changed",
            Self::InterfaceScale => "interface-scale-changed",
            Self::SpaceOrder => "space-order-changed",
            Self::Drafts => "drafts-loaded",
            Self::DraftChanged => "draft-changed",
            Self::Knocks => "requests-changed",
            Self::MediaPreview => "media-preview-changed",
            Self::Connection => "connection-changed",
            Self::Clock => "clock-changed",
            Self::Look => "look-changed",
        }
    }
}

pub(super) const UPDATE_AVAILABLE: &str = "update-available";

pub(crate) fn emit(signal: Signal) {
    if let Some(app) = instance() {
        app.emit_by_name::<()>(signal.name(), &[]);
    }
}

/// A muted conversation counts only its mentions.
pub(crate) fn unread_total() -> u32 {
    instance().map_or(0, |app| app.imp().unread_total.get())
}

pub(crate) fn publish_unread_total(total: u32) {
    let Some(app) = instance() else {
        return;
    };
    if app.imp().unread_total.replace(total) != total {
        emit(Signal::Unread);
        crate::shell::launcher::show(total);
        crate::shell::tray::show(total);
    }
}

pub(crate) fn listen(owner: &impl IsA<gtk::Widget>, signal: Signal, callback: impl Fn() + 'static) {
    listen_to(owner, signal.name(), move |_| callback());
}

pub(crate) fn update_listener_for(
    owner: &impl IsA<gtk::Widget>,
    callback: impl Fn(String) + 'static,
) {
    listen_to(owner, UPDATE_AVAILABLE, move |values| {
        if let Some(version) = values.get(1).and_then(|value| value.get::<String>().ok()) {
            callback(version);
        }
    });
}

// The application outlives every window, so the handler disconnects when `owner` is destroyed.
fn listen_to(
    owner: &impl IsA<gtk::Widget>,
    name: &'static str,
    callback: impl Fn(&[glib::Value]) + 'static,
) {
    let Some(app) = instance() else {
        return;
    };
    let id = app.connect_local(name, false, move |values| {
        callback(values);
        None
    });
    crate::support::widgets::on_destroy(owner, move || {
        if let Some(app) = instance() {
            app.disconnect(id);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;

    #[test]
    fn listener_stops_after_widget_drop() {
        skip_without_gtk!();
        let app = MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gio::ApplicationFlags::NON_UNIQUE,
        );
        app.set_default();
        let owner = gtk::Label::new(None);
        let heard = Rc::new(Cell::new(0));
        let counter = heard.clone();
        listen(&owner, Signal::Contacts, move || {
            counter.set(counter.get() + 1);
        });

        emit(Signal::Contacts);
        emit(Signal::Profile);
        assert_eq!(heard.get(), 1);

        drop(owner);
        emit(Signal::Contacts);
        assert_eq!(heard.get(), 1);
    }

    #[test]
    fn every_signal_name_is_distinct() {
        let names: std::collections::HashSet<_> =
            Signal::ALL.iter().map(|signal| signal.name()).collect();
        assert_eq!(names.len(), Signal::ALL.len());
        assert!(!names.contains(UPDATE_AVAILABLE));
    }
}
