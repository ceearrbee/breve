//! Pins tab of the side panel, from [`crate::matrix::pinned_with_earlier`]. Unpin acts at once and
//! offers Undo. The title shows the pin count from room state until loaded.

use crate::support::generation::Generation;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomTab;
use crate::matrix::{HitTarget, PinnedMessage};
use crate::support::list_state::{self, Phase};

mod row;
pub(crate) mod text;

pub(super) const PAGE: &str = "pins";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Open,
    Thread,
    Reply,
    Quote,
    CopyText,
    CopyLink,
    Unpin,
}

// Where a reply to a pin goes: the room composer, or the composer of the pin's thread.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ReplyIn {
    Room(matrix_sdk::ruma::OwnedEventId),
    Thread {
        root: matrix_sdk::ruma::OwnedEventId,
        id: matrix_sdk::ruma::OwnedEventId,
    },
}

fn reply_place(pin: &PinnedMessage) -> Option<ReplyIn> {
    let id = matrix_sdk::ruma::OwnedEventId::try_from(pin.event_id.as_str()).ok()?;
    match pin.thread_root.as_deref() {
        None => Some(ReplyIn::Room(id)),
        Some(root) => {
            let root = matrix_sdk::ruma::OwnedEventId::try_from(root).ok()?;
            Some(ReplyIn::Thread { root, id })
        }
    }
}

pub(super) struct Pins {
    stack: gtk::Stack,
    list: gtk::ListBox,
    failed: adw::StatusPage,
    page: RefCell<Option<adw::ViewStackPage>>,
    tab: glib::WeakRef<RoomTab>,
    phase: Cell<Phase>,
    rows: RefCell<Vec<PinnedMessage>>,
    stale: Cell<bool>,
    round: Generation,
    watch: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Pins {
    pub(super) fn new(tab: &RoomTab) -> Rc<Self> {
        let stack = gtk::Stack::new();
        let spinner = adw::Spinner::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .width_request(32)
            .height_request(32)
            .build();
        stack.add_named(&spinner, Some(list_state::Page::Loading.name()));
        let empty = adw::StatusPage::builder()
            .icon_name("view-pin-symbolic")
            .title(gettextrs::gettext("No Pinned Messages"))
            .description(gettextrs::gettext(
                "Pin a message from its menu to keep it here.",
            ))
            .css_classes(["compact"])
            .build();
        stack.add_named(&empty, Some(list_state::Page::Empty.name()));
        let retry = gtk::Button::builder()
            .label(gettextrs::gettext("_Try Again"))
            .use_underline(true)
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        let failed = adw::StatusPage::builder()
            .icon_name("dialog-warning-symbolic")
            .title(gettextrs::gettext("Couldn't Load the Pins"))
            .child(&retry)
            .css_classes(["compact"])
            .build();
        stack.add_named(&failed, Some(list_state::Page::Failed.name()));
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .css_classes(["navigation-sidebar"])
            .build();
        list.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Pinned messages",
        ))]);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();
        stack.add_named(&scrolled, Some(list_state::Page::List.name()));
        let pins = Rc::new(Self {
            stack,
            list,
            failed,
            page: RefCell::default(),
            tab: tab.downgrade(),
            phase: Cell::new(Phase::Loading),
            rows: RefCell::default(),
            stale: Cell::new(true),
            round: Generation::default(),
            watch: RefCell::default(),
        });
        pins.list.connect_row_activated(weak!(pins, move |_, row| {
            let pin = usize::try_from(row.index())
                .ok()
                .and_then(|at| pins.rows.borrow().get(at).cloned());
            if let Some(pin) = pin {
                pins.act(Act::Open, &pin);
            }
        }));
        retry.connect_clicked(weak!(pins, move |_| {
            pins.reload();
        }));
        pins.show_page();
        pins
    }

    pub(super) fn widget(&self) -> &gtk::Stack {
        &self.stack
    }

    pub(super) fn set_page(&self, page: adw::ViewStackPage) {
        page.set_title(Some(&text::title(None)));
        self.page.replace(Some(page));
    }

    pub(super) fn watch(self: &Rc<Self>, room: matrix_sdk::Room) {
        let weak = Rc::downgrade(self);
        let handle = glib::spawn_future_local(async move {
            let Ok(mut ids) = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::watch_pinned_ids(room)
            })
            .await
            else {
                return;
            };
            while let Some(ids) = ids.recv().await {
                let Some(pins) = weak.upgrade() else {
                    break;
                };
                pins.set_count(Some(ids.len()));
                pins.stale.set(true);
                if pins.is_shown() {
                    pins.reload();
                }
            }
        });
        if let Some(previous) = self.watch.replace(Some(handle)) {
            previous.abort();
        }
    }

    pub(super) fn stop(&self) {
        if let Some(watch) = self.watch.take() {
            watch.abort();
        }
    }

    pub(super) fn ensure_loaded(self: &Rc<Self>) {
        if self.stale.get() {
            self.reload();
        }
    }

    fn is_shown(&self) -> bool {
        self.tab.upgrade().is_some_and(|tab| {
            let imp = tab.imp();
            imp.side_split.shows_sidebar()
                && imp.side_stack.visible_child_name().as_deref() == Some(PAGE)
        })
    }

    fn set_count(&self, count: Option<usize>) {
        if let Some(page) = self.page.borrow().as_ref() {
            page.set_title(Some(&text::title(count)));
        }
        if let (Some(count), Some(tab)) = (count, self.tab.upgrade()) {
            tab.show_pin_count(count);
        }
    }

    fn room(&self) -> Option<matrix_sdk::Room> {
        self.tab.upgrade()?.room_object()?.room()
    }

    fn room_of(&self, pin: &PinnedMessage) -> Option<matrix_sdk::Room> {
        crate::matrix::room_of_row(&self.room()?, pin.earlier_room.as_deref())
    }

    fn reload(self: &Rc<Self>) {
        let Some(room) = self.room() else {
            return;
        };
        self.stale.set(false);
        let round = self.round.bump();
        self.phase.set(Phase::Loading);
        self.show_page();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::pinned_with_earlier(&room).await
            })
            .await;
            if let Some(pins) = weak.upgrade().filter(|pins| pins.round.is_current(round)) {
                pins.show(answer);
            }
        });
    }

    fn show(self: &Rc<Self>, answer: Result<Vec<PinnedMessage>, String>) {
        match answer {
            Ok(rows) => {
                self.phase.set(Phase::Loaded);
                self.set_count(Some(rows.len()));
                self.fill(rows);
            }
            Err(reason) => {
                self.phase.set(Phase::Failed);
                self.stale.set(true);
                self.failed.set_description(Some(&reason));
                self.fill(Vec::new());
            }
        }
    }

    fn fill(self: &Rc<Self>, rows: Vec<PinnedMessage>) {
        self.list.remove_all();
        let on_act: row::OnAct = Rc::new(weak!(self as pins, move |act, pin| {
            pins.act(act, pin);
        }));
        for pin in &rows {
            self.list.append(&row::row(pin, &on_act));
        }
        self.rows.replace(rows);
        self.show_page();
    }

    fn show_page(&self) {
        let visible = u32::try_from(self.rows.borrow().len()).unwrap_or(u32::MAX);
        list_state::show(&self.stack, self.phase.get(), visible, false);
    }

    fn act(self: &Rc<Self>, act: Act, pin: &PinnedMessage) {
        let Some(tab) = self.tab.upgrade() else {
            return;
        };
        match act {
            Act::Open => tab.open_pin(pin),
            Act::Thread => {
                let root = text::thread_of(pin)
                    .and_then(|root| matrix_sdk::ruma::OwnedEventId::try_from(root).ok());
                if let Some(root) = root {
                    tab.open_pin_at(pin, Some(root.as_str()));
                }
            }
            Act::Reply => match reply_place(pin) {
                Some(ReplyIn::Room(id)) => {
                    tab.open_pin(pin);
                    tab.chat_view().enter_reply(id);
                }
                Some(ReplyIn::Thread { root, id }) => {
                    crate::support::generation::start_open();
                    tab.reply_in_thread(root, id);
                }
                None => tab.open_pin(pin),
            },
            Act::Quote => tab.quote(&pin.sender, &pin.text),
            Act::CopyText => {
                self.stack.clipboard().set_text(&pin.text);
                crate::support::widgets::toast_near(
                    &self.stack,
                    &gettextrs::gettext("Text copied"),
                );
            }
            Act::CopyLink => {
                if let Some(room) = self.room_of(pin) {
                    crate::search_history::copy_event_link(
                        &room,
                        &pin.event_id,
                        self.stack.upcast_ref(),
                    );
                }
            }
            Act::Unpin => self.unpin(pin),
        }
    }

    // If the homeserver refuses, shows a notice and restores the list.
    fn unpin(self: &Rc<Self>, pin: &PinnedMessage) {
        let Some(room) = self.room_of(pin) else {
            return;
        };
        let event_id = pin.event_id.clone();
        // The order before the unpin, for Undo.
        let before = crate::matrix::pin_order(&room);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let (asked, id) = (room.clone(), event_id.clone());
            let result = crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::unpin(&asked, &id).await
            })
            .await;
            let Some(pins) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(()) => pins.offer_undo(room, event_id, before),
                Err(error) => {
                    tracing::warn!(%error, "failed to unpin message");
                    crate::support::widgets::toast_near(
                        &pins.stack,
                        &error.after(&gettextrs::gettext("Couldn't unpin message")),
                    );
                    pins.reload();
                }
            }
        });
    }

    // Undo pins the message again at its old position in `before`.
    fn offer_undo(&self, room: matrix_sdk::Room, event_id: String, before: Vec<String>) {
        let toast = crate::support::widgets::plain_toast(&gettextrs::gettext("Message unpinned"));
        toast.set_button_label(Some(&gettextrs::gettext("Undo")));
        let near = self.stack.downgrade();
        toast.connect_button_clicked(move |_| {
            let (room, event_id, near) = (room.clone(), event_id.clone(), near.clone());
            let before = before.clone();
            glib::spawn_future_local(async move {
                let result = crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::pin(&room, &event_id, &before).await
                })
                .await;
                if let (Err(error), Some(near)) = (result, near.upgrade()) {
                    tracing::warn!(%error, "failed to pin message again");
                    crate::support::widgets::toast_near(
                        &near,
                        &error.after(&gettextrs::gettext("Couldn't re-pin message")),
                    );
                }
            });
        });
        if let Some(overlay) = crate::support::widgets::toast_overlay_near(&self.stack) {
            overlay.add_toast(toast);
        } else {
            tracing::debug!("no toast overlay to show unpin");
        }
    }
}

impl RoomTab {
    pub(super) fn open_pin(&self, pin: &PinnedMessage) {
        self.open_pin_at(pin, pin.thread_root.as_deref());
    }

    // A pin of the earlier room opens that room.
    fn open_pin_at(&self, pin: &PinnedMessage, thread_root: Option<&str>) {
        crate::support::generation::start_open();
        let target = |room_id| HitTarget::of(room_id, &pin.event_id, thread_root);
        match (&pin.earlier_room, crate::application::instance()) {
            (None, _) => self.open_target(target(&self.room_id())),
            (Some(room_id), Some(app)) => app.open_target(target(room_id)),
            (Some(_), None) => {}
        }
    }

    pub(super) fn reply_in_thread(
        &self,
        root: matrix_sdk::ruma::OwnedEventId,
        id: matrix_sdk::ruma::OwnedEventId,
    ) {
        if self.panel_switch_asks(&root) {
            self.after_leaving_panel_recording(move |tab| {
                tab.reply_in_thread(root.clone(), id.clone());
            });
            return;
        }
        self.open_thread_panel(root);
        self.imp().thread_chat.enter_reply(id);
    }

    pub(super) fn open_pins_panel(&self) {
        self.open_side_panel_at(PAGE);
    }

    pub(super) fn add_pins_page(&self) {
        let pins = Pins::new(self);
        let page = self.imp().side_stack.add_titled_with_icon(
            pins.widget(),
            Some(PAGE),
            &text::title(None),
            "view-pin-symbolic",
        );
        pins.set_page(page);
        let _ = self.imp().pins.set(pins);
    }

    pub(super) fn watch_pins(&self, room: &crate::models::RoomObject) {
        if let (Some(pins), Some(sdk_room)) = (self.imp().pins.get(), room.room()) {
            pins.watch(sdk_room);
        }
    }

    pub(super) fn ensure_pins_loaded(&self) {
        if let Some(pins) = self.imp().pins.get() {
            pins.ensure_loaded();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_reply_targets_thread_root() {
        let pin = PinnedMessage {
            event_id: "$m:example.org".to_owned(),
            ..PinnedMessage::default()
        };
        let id = matrix_sdk::ruma::owned_event_id!("$m:example.org");
        assert_eq!(reply_place(&pin), Some(ReplyIn::Room(id.clone())));
        let threaded = PinnedMessage {
            thread_root: Some("$root:example.org".to_owned()),
            ..pin.clone()
        };
        assert_eq!(
            reply_place(&threaded),
            Some(ReplyIn::Thread {
                root: matrix_sdk::ruma::owned_event_id!("$root:example.org"),
                id
            })
        );
        let bad = PinnedMessage {
            event_id: "bad".to_owned(),
            ..pin
        };
        assert_eq!(reply_place(&bad), None);
    }

    #[test]
    fn earlier_pin_leaves_tab_alone() {
        skip_without_gtk!();
        let app = crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.set_default();
        let tab = RoomTab::new(&crate::test_support::room_object(
            "!new:example.org",
            "Room",
        ));
        let pin = |earlier: bool| PinnedMessage {
            event_id: "$m:example.org".to_owned(),
            thread_root: Some("$root:example.org".to_owned()),
            earlier_room: earlier.then(|| "!old:example.org".to_owned()),
            ..PinnedMessage::default()
        };
        let before = crate::support::generation::start_open();
        tab.open_pin(&pin(true));
        assert!(!crate::support::generation::is_latest_open(before));
        assert!(tab.imp().panel_thread_root.borrow().is_none());
        tab.open_pin(&pin(false));
        assert!(tab.imp().panel_thread_root.borrow().is_some());
        tab.shutdown();
    }

    #[test]
    fn tab_shows_each_state() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        let pins = Pins::new(&tab);
        let page = || pins.stack.visible_child_name().map(String::from);
        assert_eq!(page().as_deref(), Some("loading"));
        pins.show(Ok(Vec::new()));
        assert_eq!(page().as_deref(), Some("empty"));
        pins.show(Err("M_FORBIDDEN".to_owned()));
        assert_eq!(page().as_deref(), Some("failed"));
        assert_eq!(pins.failed.description().as_deref(), Some("M_FORBIDDEN"));
        assert!(pins.stale.get());
        pins.show(Ok(vec![PinnedMessage {
            event_id: "$a".to_owned(),
            sender: "Mira".to_owned(),
            body: "the rules".to_owned(),
            has_words: true,
            ..PinnedMessage::default()
        }]));
        assert_eq!(page().as_deref(), Some("list"));
        assert!(pins.list.row_at_index(0).is_some());
    }

    #[test]
    fn side_panel_pins_with_count() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        let imp = tab.imp();
        let page = imp
            .side_stack
            .page(imp.pins.get().expect("the tab").widget());
        assert_eq!(page.name().as_deref(), Some(PAGE));
        assert_eq!(page.title().as_deref(), Some("Pins"));
        imp.pins.get().expect("the tab").set_count(Some(3));
        assert_eq!(page.title().as_deref(), Some("Pins · 3"));
    }

    #[test]
    fn pins_action_shows_tab() {
        skip_without_gtk!();
        let tab: RoomTab = glib::Object::new();
        tab.activate_action("room.pinned", None).ok();
        let imp = tab.imp();
        assert!(imp.side_split.shows_sidebar());
        assert_eq!(imp.side_stack.visible_child_name().as_deref(), Some(PAGE));
    }
}
