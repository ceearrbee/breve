use adw::prelude::*;
use gtk::gdk;

pub(crate) use super::owner_tasks::{
    after_request, on_tokio, on_tokio_ok, on_tokio_try, shown, when_ready,
};
pub(crate) use super::toast::toast_in_active_window;

/// A list box with no selection, in the `boxed-list` style.
pub(crate) fn boxed_list() -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    list
}

/// Adds or removes a CSS class by a flag.
pub(crate) trait SetClass: IsA<gtk::Widget> {
    fn set_class(&self, class: &str, on: bool) {
        if on {
            self.add_css_class(class);
        } else {
            self.remove_css_class(class);
        }
    }
}

impl<T: IsA<gtk::Widget>> SetClass for T {}

/// Names an icon-only control with a tooltip and the same text as the accessible label.
/// A screen reader reads a tooltip as a description and never as a name.
pub(crate) fn name_control(widget: &impl IsA<gtk::Widget>, name: &str) {
    widget.set_tooltip_text(Some(name));
    widget
        .as_ref()
        .update_property(&[gtk::accessible::Property::Label(name)]);
}

pub(crate) fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    name_control(&button, label);
    button
}

/// Label that a screen reader reads as a heading of `level` (1 for a page title).
pub(crate) fn heading_label(text: &str, level: i32) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    label.update_property(&[gtk::accessible::Property::Level(level)]);
    label
}

/// Adds a flat Copy button to an ID [`adw::ActionRow`]. A click copies the subtitle as it
/// stands then. A value set late is copied too.
pub(crate) fn add_copy_suffix(row: &adw::ActionRow) {
    let button = icon_button("edit-copy-symbolic", &gettextrs::gettext("Copy"));
    button.connect_clicked(weak!(row, move |button| {
        if let Some(text) = row.subtitle() {
            button.clipboard().set_text(&text);
            toast_near(button, &gettextrs::gettext("Text copied"));
        }
    }));
    row.add_suffix(&button);
}

/// Runs `callback` when one of `keys` changes while `owner` lives. The process-wide
/// `gio::Settings` walks every listener on each write. A closed widget must remove its own.
pub(crate) fn settings_listener_for(
    owner: &impl IsA<gtk::Widget>,
    what: &'static str,
    keys: &'static [&'static str],
    callback: impl Fn(&[&'static str]) + 'static,
) {
    let Some(id) = crate::settings::connect_changed(what, keys, callback) else {
        return;
    };
    on_destroy(owner, move || crate::settings::disconnect(id));
}

/// Runs `cleanup` once when `owner` is destroyed. The closure sits in a cell:
/// `connect_destroy` takes a `Fn`.
pub(crate) fn on_destroy(owner: &impl IsA<gtk::Widget>, cleanup: impl FnOnce() + 'static) {
    let cleanup = std::cell::RefCell::new(Some(cleanup));
    owner.connect_destroy(move |_| {
        if let Some(cleanup) = cleanup.borrow_mut().take() {
            cleanup();
        }
    });
}

// Runs `then` once when `window` next closes. A hide doesn't count: it keeps the window realized.
pub(crate) fn on_close(window: &impl IsA<gtk::Widget>, then: impl FnOnce() + 'static) {
    let then = std::cell::RefCell::new(Some(then));
    window.connect_unrealize(move |_| {
        if let Some(then) = then.borrow_mut().take() {
            then();
        }
    });
}

/// Keeps `value` alive while `window` is open and drops it on close. For state that the
/// window's closures reach only through a `Weak`. `unrealize` fires on `close()`, but `destroy`
/// waits for the last reference, which `value` can hold.
pub(crate) fn hold_while_open<T: 'static>(window: &impl IsA<gtk::Widget>, value: T) {
    let held = std::cell::RefCell::new(Some(value));
    window.connect_unrealize(move |_| {
        let value = held.borrow_mut().take();
        drop(value);
    });
}

pub(crate) fn loading_row() -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(gettextrs::gettext("Loading…"))
        .build();
    row.add_suffix(&adw::Spinner::new());
    row
}

pub(crate) fn note_row(text: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(text))
        .css_classes(["dimmed"])
        .build();
    row.set_activatable(false);
    row
}

pub(crate) fn retry_row(text: &str, retry: impl Fn() + 'static) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(text))
        .build();
    row.set_activatable(false);
    let button = gtk::Button::with_label(&gettextrs::gettext("Try Again"));
    button.set_valign(gtk::Align::Center);
    button.connect_clicked(move |_| retry());
    row.add_suffix(&button);
    row
}

/// Runs `load` the first time the user selects `page` in `stack`, and never again. A page already
/// on screen loads at once: the stack shows its first page before any handler connects.
/// The handler holds the page weakly and goes with the window.
pub(crate) fn load_on_first_selection(
    stack: &adw::ViewStack,
    page: &impl IsA<gtk::Widget>,
    load: impl Fn() + 'static,
) {
    let page = page.clone().upcast::<gtk::Widget>();
    let shown = stack.visible_child().as_ref() == Some(&page);
    if shown {
        load();
    }
    let loaded = std::rc::Rc::new(std::cell::Cell::new(shown));
    stack.connect_visible_child_notify(glib::clone!(
        #[weak]
        page,
        #[strong]
        loaded,
        move |stack| {
            if stack.visible_child().as_ref() != Some(&page) || loaded.replace(true) {
                return;
            }
            load();
        }
    ));
}

/// Removes every child of `container`. A list box and a flow box have `remove_all`;
/// a box doesn't.
pub(crate) fn empty_box(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

#[expect(clippy::expect_used, reason = "build invariant")]
pub(crate) fn list_item(item: &glib::Object) -> &gtk::ListItem {
    item.downcast_ref::<gtk::ListItem>()
        .expect("a list factory item is a ListItem")
}

/// Keeps the widgets a list factory built on `item` for `bind` to read by type.
pub(crate) fn keep_parts<T: Clone + 'static>(item: &gtk::ListItem, parts: T) {
    // SAFETY: the key names `T`, so only `kept_parts::<T>` reads it, as `T`.
    unsafe { item.set_data(&parts_key::<T>(), parts) };
}

pub(crate) fn kept_parts<T: Clone + 'static>(item: &gtk::ListItem) -> Option<T> {
    // SAFETY: `keep_parts::<T>` is the one writer of this key, and stores a `T`.
    let parts = unsafe { item.data::<T>(&parts_key::<T>()) }?;
    // SAFETY: the data lives as long as `item`, which outlives this borrow.
    Some(unsafe { parts.as_ref() }.clone())
}

/// Replaces the property bindings of `item`; `unbind_all` drops them on a recycle.
pub(crate) fn keep_bindings(item: &gtk::ListItem, bindings: Vec<glib::Binding>) {
    unbind_all(item);
    // SAFETY: `BINDINGS` is private here, and `unbind_all` reads it as the same type.
    unsafe { item.set_data(BINDINGS, bindings) };
}

pub(crate) fn unbind_all(item: &gtk::ListItem) {
    // SAFETY: `keep_bindings` stores only `Vec<glib::Binding>` under `BINDINGS`.
    if let Some(bindings) = unsafe { item.steal_data::<Vec<glib::Binding>>(BINDINGS) } {
        bindings.iter().for_each(glib::Binding::unbind);
    }
}

const BINDINGS: &str = "breve-item-bindings";

fn parts_key<T: 'static>() -> String {
    format!("breve-parts-{:?}", std::any::TypeId::of::<T>())
}

/// Lists "Anyone" and then `names` (one per entry of `ids`) in `dropdown`, keeping `chosen`
/// selected while it is still listed.
pub(crate) fn fill_senders(
    dropdown: &gtk::DropDown,
    ids: &[String],
    names: impl IntoIterator<Item = String>,
    chosen: Option<String>,
) {
    let mut all = vec![gettextrs::gettext("Anyone")];
    all.extend(names);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    dropdown.set_model(Some(&gtk::StringList::new(&all)));
    let at = chosen
        .and_then(|id| ids.iter().position(|seen| *seen == id))
        .map_or(0, |at| at + 1);
    dropdown.set_selected(u32::try_from(at).unwrap_or(0));
}

/// The sender [`fill_senders`] lists at the selection; `None` is anyone.
pub(crate) fn chosen_sender(dropdown: &gtk::DropDown, ids: &[String]) -> Option<String> {
    let at = usize::try_from(dropdown.selected()).ok()?.checked_sub(1)?;
    ids.get(at).cloned()
}

pub(crate) fn connect_switch_row(row: &adw::SwitchRow, value: bool, store: fn(bool)) {
    row.set_active(value);
    row.connect_active_notify(move |row| store(row.is_active()));
}

pub(crate) fn connect_key_row(row: &adw::SwitchRow, key: crate::settings::Key<bool>) {
    row.set_active(key.get());
    row.connect_active_notify(move |row| key.set(row.is_active()));
}

/// Shows a stored choice on `row`, whose items are in `StoredChoice::ALL` order, and
/// passes each value the user selects to `store`.
pub(crate) fn connect_combo_row<C: crate::settings::StoredChoice>(
    row: &adw::ComboRow,
    value: C,
    store: impl Fn(C) + 'static,
) {
    row.set_selected(value.index());
    row.connect_selected_notify(move |row| {
        if let Some(value) = C::at(row.selected()) {
            store(value);
        }
    });
}

/// An alert whose first response is also its close response. Ctrl+W closes it.
pub(crate) fn alert(
    heading: Option<&str>,
    body: Option<&str>,
    responses: &[(&str, &str)],
) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(heading, body);
    dialog.add_responses(responses);
    if let Some((close, _)) = responses.first() {
        dialog.set_close_response(close);
    }
    crate::support::dialog::close_on_ctrl_w(&dialog);
    dialog
}

/// A dialog that asks before `verb`, with Cancel as the default and the close
/// response (which Escape and Ctrl+W give). `on_yes` runs at most once, on consent
/// and on nothing else. The caller presents it and can add an extra child first.
pub(crate) fn confirm_dialog(
    heading: &str,
    body: &str,
    verb: &str,
    appearance: adw::ResponseAppearance,
    on_yes: impl FnOnce() + 'static,
) -> adw::AlertDialog {
    let cancel = gettextrs::gettext("Cancel");
    let body = (!body.is_empty()).then_some(body);
    let dialog = alert(
        Some(heading),
        body,
        &[("cancel", &cancel), ("confirm", verb)],
    );
    dialog.set_response_appearance("confirm", appearance);
    dialog.set_default_response(Some("cancel"));
    let on_yes = std::cell::Cell::new(Some(on_yes));
    dialog.connect_response(None, move |_, response| {
        if response == "confirm" {
            if let Some(on_yes) = on_yes.take() {
                on_yes();
            }
        }
    });
    dialog
}

/// [`confirm_dialog`] for an action that loses something, presented over `parent`.
pub(crate) fn confirm(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    verb: &str,
    on_yes: impl FnOnce() + 'static,
) {
    confirm_dialog(
        heading,
        body,
        verb,
        adw::ResponseAppearance::Destructive,
        on_yes,
    )
    .present(Some(parent));
}

/// [`confirm_dialog`] for a question the user usually answers yes to. The verb is the
/// suggested default. Presented over `parent`.
pub(crate) fn ask(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    verb: &str,
    on_yes: impl FnOnce() + 'static,
) {
    let dialog = confirm_dialog(
        heading,
        body,
        verb,
        adw::ResponseAppearance::Suggested,
        on_yes,
    );
    dialog.set_default_response(Some("confirm"));
    dialog.present(Some(parent));
}

/// Gives `widget` the keyboard focus that it lost while insensitive, unless the user moved on.
pub(crate) fn refocus(widget: &impl IsA<gtk::Widget>) {
    if widget.root().is_some_and(|root| root.focus().is_none()) {
        widget.grab_focus();
    }
}

const SECRET_ON_CLIPBOARD: u32 = 60;

/// Copies `secret` to the clipboard of `widget`, and empties the clipboard after
/// [`SECRET_ON_CLIPBOARD`] seconds if it still holds the secret.
pub(crate) fn copy_secret(widget: &impl IsA<gtk::Widget>, secret: &str) {
    let clipboard = widget.as_ref().clipboard();
    clipboard.set_text(secret);
    // This is Breve's own content. A later copy in Breve, such as an image, has a different one.
    let set = clipboard.content();
    let secret = secret.to_owned();
    glib::timeout_add_seconds_local_once(SECRET_ON_CLIPBOARD, move || {
        glib::spawn_future_local(async move {
            let current = clipboard.read_text_future().await;
            let text = current.as_ref().map(|text| text.as_deref()).map_err(|_| ());
            let ours = set.is_some() && clipboard.content() == set;
            if still_the_secret(text, ours, &secret) {
                clipboard.set_text("");
            }
        });
    });
}

// Whether the clipboard text is the secret Breve set, with no later copy over it.
// A failed read clears while the clipboard still holds what Breve set.
fn still_the_secret(current: Result<Option<&str>, ()>, ours: bool, secret: &str) -> bool {
    match current {
        Ok(text) => text == Some(secret),
        Err(()) => ours,
    }
}

// Whether a key press asks to close the window: Ctrl+W with no Alt or Super. Shift
// and the lock keys don't count: a layout can need Shift for `w`.
fn closes_the_window(keyval: gdk::Key, state: gdk::ModifierType) -> bool {
    keyval.to_lower() == gdk::Key::w
        && state.contains(gdk::ModifierType::CONTROL_MASK)
        && !state.contains(gdk::ModifierType::ALT_MASK)
        && !state.contains(gdk::ModifierType::SUPER_MASK)
}

fn close_on_key(
    window: &impl IsA<gtk::Window>,
    phase: gtk::PropagationPhase,
    closes: fn(gdk::Key, gdk::ModifierType) -> bool,
) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(phase);
    keys.connect_key_pressed(glib::clone!(
        #[weak(rename_to = window)]
        window.as_ref(),
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _, state| {
            if closes(keyval, state) {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.as_ref().add_controller(keys);
}

/// Closes a secondary `window` on Ctrl+W (in a window with tabs, Ctrl+W closes the
/// tab). The controller captures and answers before a widget in the window takes
/// the key.
pub(crate) fn close_on_ctrl_w(window: &impl IsA<gtk::Window>) {
    close_on_key(window, gtk::PropagationPhase::Capture, closes_the_window);
}

// Escape with no Ctrl, Alt or Super. The lock keys don't count.
fn dismisses_the_window(keyval: gdk::Key, state: gdk::ModifierType) -> bool {
    keyval == gdk::Key::Escape
        && !state.contains(gdk::ModifierType::CONTROL_MASK)
        && !state.contains(gdk::ModifierType::ALT_MASK)
        && !state.contains(gdk::ModifierType::SUPER_MASK)
}

/// Closes a secondary `window` on Escape. A plain `Adw.Window` doesn't bind Escape itself.
///
/// The controller bubbles, so a popover, a search bar or a dialog in the window gets Escape first.
pub(crate) fn close_on_escape(window: &impl IsA<gtk::Window>) {
    close_on_key(window, gtk::PropagationPhase::Bubble, dismisses_the_window);
}

pub(crate) fn activates_the_control(keyval: gdk::Key) -> bool {
    matches!(
        keyval,
        gdk::Key::Return | gdk::Key::space | gdk::Key::KP_Enter
    )
}

/// Makes `widget` reachable by pointer and keyboard: button role, name, focus, pointer cursor and
/// one `action`. Call before it enters a rooted parent; GTK won't change the role once the
/// accessible context is realized.
pub(crate) fn make_activatable(
    widget: &impl IsA<gtk::Widget>,
    label: &str,
    action: impl Fn() + 'static,
) {
    let widget = widget.as_ref();
    let action = std::rc::Rc::new(action);
    widget.set_focusable(true);
    widget.set_cursor_from_name(Some("pointer"));
    widget.set_accessible_role(gtk::AccessibleRole::Button);
    widget.update_property(&[gtk::accessible::Property::Label(label)]);

    let click = gtk::GestureClick::new();
    click.connect_released({
        let action = action.clone();
        move |_, _, _, _| action()
    });
    widget.add_controller(click);

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, keyval, _, _| {
        if activates_the_control(keyval) {
            action();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    widget.add_controller(keys);
}

/// The first descendant of `widget` of type `T`, `widget` itself included. GTK wraps a list
/// row in an item widget, so the search walks down.
pub(crate) fn descendant<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Option<T> {
    if let Some(found) = widget.downcast_ref::<T>() {
        return Some(found.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = descendant::<T>(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// A toast that shows `message` as plain text. A toast title reads Pango markup by
/// default, and a message can hold a display name or a server's words.
pub(crate) fn plain_toast(message: &str) -> adw::Toast {
    adw::Toast::builder()
        .title(message)
        .use_markup(false)
        .build()
}

/// Tells the user on the nearest `Adw.ToastOverlay` above `widget`. Use it for each
/// action the user asked for that didn't happen.
pub(crate) fn toast_near(widget: &impl IsA<gtk::Widget>, message: &str) {
    if let Some(overlay) = toast_overlay_near(widget) {
        overlay.add_toast(plain_toast(message));
    } else {
        // The message can contain a display name, and logs must not contain one.
        tracing::debug!("no toast overlay for message");
    }
}

/// Overlay for a toast about `widget`: the dialog's own, else the nearest above `widget`,
/// else the first below it.
pub(crate) fn toast_overlay_near(widget: &impl IsA<gtk::Widget>) -> Option<adw::ToastOverlay> {
    let widget = widget.as_ref();
    // The overlay of a dialog comes first. An `Adw.Dialog` keeps its child out of the
    // widget tree until it is presented, so the walk starts at `child()`.
    let in_dialog = widget
        .downcast_ref::<adw::Dialog>()
        .and_then(adw::prelude::AdwDialogExt::child)
        .and_then(|child| descendant::<adw::ToastOverlay>(&child));
    // A row action is under the overlay of the view that holds it.
    in_dialog.or_else(|| {
        widget
            .ancestor(adw::ToastOverlay::static_type())
            .and_downcast::<adw::ToastOverlay>()
            .or_else(|| descendant::<adw::ToastOverlay>(widget))
    })
}

pub(crate) const PROSE: gtk::InputHints = gtk::InputHints::SPELLCHECK
    .union(gtk::InputHints::WORD_COMPLETION)
    .union(gtk::InputHints::UPPERCASE_SENTENCES);

/// Input hints for a URL or ID: no spellcheck, no capitals.
pub(crate) const IDENTIFIER: gtk::InputHints =
    gtk::InputHints::NO_SPELLCHECK.union(gtk::InputHints::LOWERCASE);

/// Unparents each popover on `widget`. Call it from the `dispose` of a widget that parents a
/// popover. GTK must not finalize a widget that holds a child.
pub(crate) fn unparent_popovers(widget: &impl IsA<gtk::Widget>) {
    let mut child = widget.as_ref().first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        if current.is::<gtk::Popover>() {
            current.unparent();
        }
    }
}

/// Unparents `popover` after it closes. GTK emits `closed` before it activates the
/// menu item, so an unparent there would cut the item off from the parent's actions.
/// A parent disposed first lets go of the popover in `destroy`, before GTK frees it.
pub(crate) fn unparent_when_closed(popover: &impl IsA<gtk::Popover>) {
    let popover = popover.as_ref();
    if let Some(parent) = popover.parent() {
        let weak = popover.downgrade();
        let id = parent.connect_destroy(move |parent| {
            let popover = weak.upgrade();
            if let Some(popover) = popover.filter(|p| p.parent().as_ref() == Some(parent)) {
                popover.unparent();
            }
        });
        let guard = std::cell::RefCell::new(Some((parent.downgrade(), id)));
        // Any unparent, with or without `closed`, drops the destroy handler.
        popover.connect_parent_notify(move |popover| {
            if popover.parent().is_some() {
                return;
            }
            if let Some((parent, id)) = guard.take() {
                if let Some(parent) = parent.upgrade() {
                    parent.disconnect(id);
                }
            }
        });
    }
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        glib::idle_add_local_once(move || {
            if popover.parent().is_some() {
                popover.unparent();
            }
        });
    });
}

#[cfg(test)]
mod tests;
