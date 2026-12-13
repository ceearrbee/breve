//! Picker tab of the expression popover. It hosts the account's sticker picker widget
//! (`m.stickerpicker` in `m.widgets`). Its `m.sticker` sends use the composer, never reactions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::*;

pub(super) const PAGE: &str = "picker";

struct Picker {
    slot: adw::Bin,
    stack: gtk::Stack,
    widget: RefCell<Option<crate::matrix::RoomWidget>>,
    host: RefCell<Option<Rc<crate::widgets_embed::WidgetHost>>>,
    // True while a load waits on the manager, its token or a question.
    loading: Cell<bool>,
    // A view that became ready while the popover was closed shows on the next map.
    pending: RefCell<Option<Box<dyn FnOnce()>>>,
}

// Clears `Picker::loading` when the last closure of one load is dropped.
struct Loading(Rc<Picker>);

impl Drop for Loading {
    fn drop(&mut self) {
        self.0.loading.set(false);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Place {
    // A view is live already.
    Skip,
    Show,
    // The popover is closed, so wait for the next map rather than run a hidden web view.
    Defer,
}

fn place(live: bool, mapped: bool) -> Place {
    match (live, mapped) {
        (true, _) => Place::Skip,
        (false, true) => Place::Show,
        (false, false) => Place::Defer,
    }
}

impl ChatView {
    /// Hidden until a read finds a sticker picker widget for the account.
    pub(super) fn add_sticker_picker_page(
        &self,
        stack: &adw::ViewStack,
        shell: &super::expression_shell::PickerShell,
        target: &PickTarget,
    ) {
        if !matches!(target, PickTarget::Send) || !crate::settings::WIDGET_OPEN_EXTERNAL.get() {
            return;
        }
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let picker = Rc::new(picker_page());
        let page = stack.add_titled_with_icon(
            &picker.stack,
            Some(PAGE),
            &gettextrs::gettext("Picker"),
            "application-x-addon-symbolic",
        );
        page.set_visible(false);
        let client = room.client();
        let weak = Rc::downgrade(&picker);
        crate::support::widgets::when_ready(
            &picker.stack,
            async move {
                crate::matrix::load_account_widgets(&client)
                    .await
                    .ok()
                    .and_then(|widgets| {
                        widgets
                            .into_iter()
                            .map(|account| account.widget)
                            .find(crate::matrix::is_sticker_picker)
                    })
            },
            move |_, found| {
                if let (Some(picker), Some(widget)) = (weak.upgrade(), found) {
                    picker.widget.replace(Some(widget));
                    page.set_visible(true);
                }
            },
        );
        let view = self.downgrade();
        let shown = Rc::clone(&picker);
        let room_for_page = room.clone();
        stack.connect_visible_child_name_notify(move |stack| {
            if stack.visible_child_name().as_deref() != Some(PAGE) {
                return;
            }
            if let Some(view) = view.upgrade() {
                view.load_picker(
                    &shown,
                    &room_for_page,
                    crate::room_widgets::Question::OnlyAllowed,
                );
            }
        });
        if let Some(show) = picker
            .stack
            .child_by_name("wait")
            .and_then(|wait| wait.last_child())
            .and_downcast::<gtk::Button>()
        {
            let view = self.downgrade();
            // Weak ref: the button lives in the Picker's own stack, so a strong one is a cycle.
            let shown = Rc::downgrade(&picker);
            show.connect_clicked(move |_| {
                if let (Some(view), Some(shown)) = (view.upgrade(), shown.upgrade()) {
                    view.load_picker(&shown, &room, crate::room_widgets::Question::Ask);
                }
            });
        }
        let mapped = Rc::downgrade(&picker);
        picker.stack.connect_map(move |_| {
            if let Some(show) = mapped.upgrade().and_then(|picker| picker.pending.take()) {
                show();
            }
        });
        // End the picker's view when the popover closes. A consent dialog opens over the window
        // and a click on it closes the popover, so wait for the answer first.
        let popover = shell.0.downgrade();
        shell.connect_closed(move || end_after_questions(Rc::clone(&picker), popover.clone()));
    }

    fn load_picker(
        &self,
        picker: &Rc<Picker>,
        room: &matrix_sdk::Room,
        question: crate::room_widgets::Question,
    ) {
        if picker
            .host
            .borrow()
            .as_ref()
            .is_some_and(|host| !host.is_stopped())
        {
            return;
        }
        // Only a Show click holds the guard. A quiet load from a tab switch never asks, and a click
        // during it still gets its question.
        let asks = question == crate::room_widgets::Question::Ask;
        if picker.loading.get() {
            return;
        }
        picker.loading.set(asks);
        let loading = asks.then(|| Rc::new(Loading(Rc::clone(picker))));
        let Some(widget) = picker.widget.borrow().clone() else {
            return;
        };
        // An unknown state counts as encrypted, so the consent question then warns that the widget
        // isn't.
        let state = room.encryption_state();
        let encrypted = state.is_encrypted() || state.is_unknown();
        let view = self.downgrade();
        let shown = Rc::clone(picker);
        let (target_room, account_widget) = (room.clone(), widget.clone());
        crate::room_widgets::with_embed_url(
            &picker.stack,
            room,
            &widget,
            encrypted,
            question,
            move |parent, url| {
                let (view, shown) = (view.clone(), Rc::clone(&shown));
                let (room, widget) = (target_room.clone(), account_widget.clone());
                let loading = loading.clone();
                // The manager's picker needs the manager token, else its API answers 403.
                crate::integrations::open_with_token(parent, &room.clone(), url, asks, {
                    move |parent, url| {
                        let _loading = &loading;
                        show_picker(&view, &shown, parent, &room, &widget, url);
                    }
                });
            },
        );
    }

    // Goes through the same send as a sticker from a pack.
    fn send_picked_sticker(&self, sticker: &crate::widgets_embed::Picked) {
        let url = matrix_sdk::ruma::OwnedMxcUri::from(sticker.url.as_str());
        let info: matrix_sdk::ruma::events::room::ImageInfo =
            serde_json::from_value(sticker.info.clone()).unwrap_or_default();
        self.imp().picker.close_shell();
        self.send_sticker_content(&sticker.body, &url, &info);
    }
}

// With the popover closed, as after a question's dialog, wait for the next map so no web view
// runs hidden with the token.
fn show_picker(
    view: &glib::WeakRef<ChatView>,
    shown: &Rc<Picker>,
    parent: &gtk::Widget,
    room: &matrix_sdk::Room,
    widget: &crate::matrix::RoomWidget,
    url: &url::Url,
) {
    let live = shown
        .host
        .borrow()
        .as_ref()
        .is_some_and(|host| !host.is_stopped());
    match place(live, shown.stack.is_mapped()) {
        Place::Skip => return,
        Place::Show => {}
        Place::Defer => {
            let (view, weak, parent) = (view.clone(), Rc::downgrade(shown), parent.downgrade());
            let (room, widget, url) = (room.clone(), widget.clone(), url.clone());
            shown.pending.replace(Some(Box::new(move || {
                if let (Some(shown), Some(parent)) = (weak.upgrade(), parent.upgrade()) {
                    show_picker(&view, &shown, &parent, &room, &widget, &url);
                }
            })));
            return;
        }
    }
    let Some(host) = crate::widgets_embed::account_widget_host(parent, room, widget, url) else {
        return;
    };
    let sink_view = view.clone();
    host.set_sticker_sink(Rc::new(move |sticker| {
        if let Some(view) = sink_view.upgrade() {
            view.send_picked_sticker(&sticker);
        }
    }));
    host.show_in(&shown.slot);
    shown.stack.set_visible_child_name("live");
    shown.host.replace(Some(host));
}

const RECHECK_DELAY: std::time::Duration = std::time::Duration::from_millis(250);

fn end_after_questions(picker: Rc<Picker>, popover: glib::WeakRef<gtk::Popover>) {
    let reopened = popover
        .upgrade()
        .is_some_and(|popover| popover.is_visible());
    if reopened {
        return;
    }
    let asks = picker
        .host
        .borrow()
        .as_ref()
        .is_some_and(|host| host.asks());
    if asks {
        glib::timeout_add_local_once(RECHECK_DELAY, move || end_after_questions(picker, popover));
        return;
    }
    if let Some(host) = picker.host.take() {
        crate::widgets_embed::end(&host);
    }
    picker.stack.set_visible_child_name("wait");
}

fn picker_page() -> Picker {
    let label = gtk::Label::builder()
        .label(gettextrs::gettext(
            "Your account's sticker picker is a web page. Show it here?",
        ))
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    label.add_css_class("dim-label");
    let show = gtk::Button::with_label(&gettextrs::gettext("Show"));
    show.set_halign(gtk::Align::Center);
    show.add_css_class("pill");
    let wait = gtk::Box::new(gtk::Orientation::Vertical, 12);
    wait.set_valign(gtk::Align::Center);
    wait.set_margin_start(12);
    wait.set_margin_end(12);
    wait.append(&label);
    wait.append(&show);
    let slot = adw::Bin::builder()
        .hexpand(true)
        .vexpand(true)
        .height_request(300)
        .build();
    let stack = gtk::Stack::new();
    stack.add_named(&wait, Some("wait"));
    stack.add_named(&slot, Some("live"));
    stack.set_visible_child_name("wait");
    Picker {
        slot,
        stack,
        widget: RefCell::default(),
        host: RefCell::default(),
        loading: Cell::new(false),
        pending: RefCell::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_view_waits_for_popover() {
        assert_eq!(place(false, false), Place::Defer);
        assert_eq!(place(false, true), Place::Show);
        assert_eq!(place(true, true), Place::Skip);
        assert_eq!(place(true, false), Place::Skip);
    }

    #[gtk::test]
    fn second_show_waits_for_load() {
        let picker = Rc::new(picker_page());
        assert!(!picker.loading.replace(true));
        let guard = Rc::new(Loading(Rc::clone(&picker)));
        assert!(picker.loading.get(), "second load");
        drop(guard);
        assert!(!picker.loading.get(), "load end");
    }
}
