//! Connection chip in each window's header bar for offline, lost or failed-to-start sync, with a
//! Try Now button (`app.reconnect`). The state is application-wide.

use std::cell::{Cell, RefCell};

use adw::prelude::*;

use crate::matrix::connection::Connection;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    pub(crate) word: String,
    pub(crate) sentence: String,
    pub(crate) button: String,
}

type Shown = Option<Status>;

thread_local! {
    static STATE: RefCell<Shown> = const { RefCell::new(None) };
    static CONNECTION: Cell<Option<Connection>> = const { Cell::new(None) };
    static CHIPS: RefCell<Vec<glib::WeakRef<gtk::Box>>> = const { RefCell::new(Vec::new()) };
}

// Only the start of a failure is announced and a flapping network doesn't talk over the user.
fn announces(before: &Shown, after: &Shown) -> bool {
    before.is_none() && after.is_some()
}

/// `None` until sync reports. Follows each report immediately, without the chip's grace period.
pub(crate) fn current() -> Option<Connection> {
    CONNECTION.with(Cell::get)
}

/// Controls that need the homeserver follow it through [`crate::application::Signal::Connection`].
pub(crate) fn record(connection: Connection) {
    set(Some(connection));
}

/// Clears the state when a new sync starts, before it has reported.
pub(crate) fn forget() {
    set(None);
}

fn set(connection: Option<Connection>) {
    if CONNECTION.with(|state| state.replace(connection)) != connection {
        crate::application::emit(crate::application::Signal::Connection);
    }
}

/// Starts from the current state.
pub(crate) fn chip() -> gtk::Box {
    let chip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    chip.add_css_class("connection-chip");
    chip.set_valign(gtk::Align::Center);
    let word = gtk::Label::new(None);
    word.add_css_class("connection-word");
    let button = gtk::Button::builder()
        .action_name("app.reconnect")
        .css_classes(["flat", "notice-link"])
        .build();
    chip.append(&word);
    chip.append(&button);
    let copy = STATE.with(|state| state.borrow().clone());
    draw(&chip, copy.as_ref());
    CHIPS.with(|chips| {
        let mut chips = chips.borrow_mut();
        chips.retain(|weak| weak.upgrade().is_some());
        chips.push(chip.downgrade());
    });
    chip
}

/// `None` hides every chip.
pub(crate) fn show(copy: Shown) {
    let before = STATE.with(|state| state.replace(copy.clone()));
    let chips: Vec<gtk::Box> = CHIPS.with(|chips| {
        chips
            .borrow()
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    });
    for chip in &chips {
        draw(chip, copy.as_ref());
    }
    if !announces(&before, &copy) {
        return;
    }
    let Some(status) = copy else {
        return;
    };
    // Announce once, from a chip that is on screen. A hidden window stays silent and shows the
    // chip when it next appears.
    if let Some(speaker) = chips.iter().find(|chip| chip.is_mapped()) {
        crate::support::announce::announce(
            speaker.upcast_ref::<gtk::Widget>(),
            &status.sentence,
            gtk::AccessibleAnnouncementPriority::High,
        );
    }
}

fn draw(chip: &gtk::Box, status: Option<&Status>) {
    chip.set_visible(status.is_some());
    let Some(status) = status else {
        return;
    };
    if let Some(word) = chip.first_child().and_downcast::<gtk::Label>() {
        word.set_label(&status.word);
    }
    if let Some(button) = chip.last_child().and_downcast::<gtk::Button>() {
        button.set_label(&status.button);
    }
    chip.set_tooltip_text(Some(&status.sentence));
    chip.update_property(&[gtk::accessible::Property::Description(&status.sentence)]);
}

#[cfg(test)]
pub(crate) fn chip_word(chip: &gtk::Box) -> Option<String> {
    chip.property::<bool>("visible")
        .then(|| chip.first_child().and_downcast::<gtk::Label>())
        .flatten()
        .map(|word| word.label().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(clippy::unnecessary_wraps, reason = "the chip state is an Option")]
    fn copy(title: &str) -> Shown {
        Some(Status {
            word: title.to_owned(),
            sentence: format!("{title}, in a sentence"),
            button: "Try Now".to_owned(),
        })
    }

    #[test]
    fn only_new_failure_announced() {
        assert!(announces(&None, &copy("lost")));
        assert!(
            !announces(&copy("offline"), &copy("lost")),
            "a flap is silent"
        );
        assert!(!announces(&copy("lost"), &copy("lost")), "no repeat");
        assert!(!announces(&copy("lost"), &None), "online is silent");
        assert!(!announces(&None, &None));
    }

    #[test]
    fn unknown_until_sync_reports() {
        assert_eq!(current(), None);
        assert!(!crate::matrix::connection::reachable(current()));
        record(Connection::Offline);
        assert_eq!(current(), Some(Connection::Offline));
        record(Connection::Online);
        assert_eq!(current(), Some(Connection::Online));
        forget();
        assert_eq!(current(), None, "starts unknown");
    }

    #[test]
    fn connection_change_reaches_listener() {
        skip_without_gtk!();
        let app = crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.set_default();
        let owner = gtk::Label::new(None);
        let heard = std::rc::Rc::new(Cell::new(0));
        let counter = heard.clone();
        crate::application::listen(&owner, crate::application::Signal::Connection, move || {
            counter.set(counter.get() + 1);
        });
        record(Connection::Lost);
        record(Connection::Lost);
        assert_eq!(heard.get(), 1, "repeat ignored");
        record(Connection::Online);
        assert_eq!(heard.get(), 2);
    }

    #[test]
    fn new_chip_starts_from_state() {
        skip_without_gtk!();
        let first = chip();
        assert!(!first.is_visible(), "a chip starts hidden");

        show(copy("offline"));
        assert_eq!(chip_word(&first).as_deref(), Some("offline"));
        assert_eq!(
            first.tooltip_text().as_deref(),
            Some("offline, in a sentence"),
            "full sentence tooltip"
        );
        let button = first
            .last_child()
            .and_downcast::<gtk::Button>()
            .expect("a button");
        assert_eq!(button.action_name().as_deref(), Some("app.reconnect"));
        assert_eq!(button.label().as_deref(), Some("Try Now"));

        let second = chip();
        assert_eq!(
            chip_word(&second).as_deref(),
            Some("offline"),
            "new window shows it"
        );

        show(None);
        assert!(!first.is_visible() && !second.is_visible());
    }
}
