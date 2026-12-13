//! Widgets tab of Files and Widgets, for pages attached to the room as state or in `m.widgets`.
//! Open uses the browser, and Open Here and Show In run it in Breve (`web-embed`, `widgets_embed`).

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::matrix::{AccountWidget, RoomWidget, TemplateFields};

mod call;
#[cfg(feature = "web-embed")]
mod embed;
mod imp;
mod link;
mod manage;
mod open;
mod order;
mod row_menu;

pub(crate) use call::open_call_button;
#[cfg(feature = "web-embed")]
pub(crate) use embed::{with_embed_url, Question};
pub(crate) use link::resolved_url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Room {
        pinned: bool,
    },
    /// `m.widgets` account data, which shows in every room.
    Account,
}

glib::wrapper! {
    pub struct RoomWidgetsView(ObjectSubclass<imp::RoomWidgetsView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for RoomWidgetsView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RoomWidgetsView {
    /// `room_name` is shown under the form title.
    pub(crate) fn open(&self, room: matrix_sdk::Room, room_name: &str) {
        let imp = self.imp();
        let room_id = room.room_id().to_owned();
        // Another room, or a first open: the old list must not show while the read runs.
        if imp.room_id.replace(Some(room_id.clone())).as_ref() != Some(&room_id) {
            imp.widgets_list.remove_all();
            imp.widgets_stack.set_visible_child_name("loading");
        }
        imp.room_name.replace(room_name.to_owned());
        imp.room.replace(Some(room.clone()));
        self.find_manager(room);
        self.refresh();
    }

    fn find_manager(&self, room: matrix_sdk::Room) {
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let manager = crate::integrations::find_manager(&room).await;
            let Some(view) = weak.upgrade() else {
                return;
            };
            if view.imp().room_id.borrow().as_deref() != Some(room.room_id()) {
                return;
            }
            view.imp()
                .manage_integrations_button
                .set_visible(manager.is_some());
            view.imp().manager.replace(manager);
        });
    }

    fn manage_integrations(&self) {
        let imp = self.imp();
        let (Some(room), Some(manager)) = (imp.room.borrow().clone(), imp.manager.borrow().clone())
        else {
            return;
        };
        let room_name = imp.room_name.borrow().clone();
        crate::integrations::manage(self.upcast_ref(), room, room_name, manager);
    }

    pub(crate) fn refresh(&self) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        if !self.imp().refresh_gate.borrow_mut().begin() {
            return;
        }
        tracing::debug!(
            room = %crate::logging::scoped(room.room_id()),
            "widgets refresh"
        );
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let loaded = crate::support::runtime::spawn_tokio(async move {
                let widgets = crate::matrix::load_room_widgets(&room).await;
                let can_manage = crate::matrix::can_manage_widgets(&room).await;
                // A widget URL must not leave an encrypted room unwarned.
                let encrypted = crate::matrix::encryption_of(&room).await != Some(false);
                // The same memo of the state as the widgets: no second request.
                let layout = crate::matrix::load_room_layout(&room)
                    .await
                    .unwrap_or_default();
                let can_edit_layout = crate::matrix::can_edit_layout(&room).await;
                let account = crate::matrix::load_account_widgets(&room.client()).await;
                (
                    widgets,
                    can_manage,
                    encrypted,
                    layout,
                    can_edit_layout,
                    account,
                )
            })
            .await;
            if let Some(view) = weak.upgrade() {
                let Ok(loaded) = loaded else {
                    view.show_failed(false);
                    let run_again = view.imp().refresh_gate.borrow_mut().finish();
                    if run_again {
                        view.refresh();
                    }
                    return;
                };
                let imp = view.imp();
                imp.encrypted.set(loaded.2);
                imp.layout.replace(loaded.3);
                imp.can_edit_layout.set(loaded.4);
                let account = loaded.5.unwrap_or_else(|error| {
                    tracing::warn!(%error, "failed to read account widgets");
                    Vec::new()
                });
                match &loaded.0 {
                    Ok(widgets) => {
                        view.show_account(&account);
                        view.show(widgets, loaded.1);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to read room widgets");
                        view.show_failed(loaded.1);
                    }
                }
                let run_again = view.imp().refresh_gate.borrow_mut().finish();
                if run_again {
                    view.refresh();
                }
            }
        });
    }

    fn show(&self, widgets: &[RoomWidget], can_manage: bool) {
        let imp = self.imp();
        imp.can_manage.set(can_manage);
        imp.widgets_list.remove_all();
        let room_id = imp
            .room_id
            .borrow()
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        // Any member with the state power can add widgets. The list loads a page at a time.
        // A row reads its URL only when it is built.
        let rows = order::ordered(widgets, &imp.layout.borrow());
        imp.pinned_count
            .set(rows.iter().filter(|(_, pinned)| *pinned).count());
        let view = self.downgrade();
        crate::support::paged::append_paged(
            &*imp.widgets_list,
            std::rc::Rc::new(rows),
            &gettextrs::gettext("Show More Widgets"),
            std::rc::Rc::new(
                move |(widget, pinned): &(RoomWidget, bool)| match view.upgrade() {
                    Some(view) => view
                        .row(
                            widget,
                            &link::fields(widget, &room_id),
                            Place::Room { pinned: *pinned },
                        )
                        .upcast(),
                    None => gtk::Box::default().upcast(),
                },
            ),
        );
        imp.widgets_list.set_visible(!widgets.is_empty());
        let has_account = imp.account_list.row_at_index(0).is_some();
        let empty = widgets.is_empty() && !has_account;
        imp.widgets_stack
            .set_visible_child_name(if empty { "empty" } else { "list" });
        imp.empty_page
            .set_description(Some(&empty_description(can_manage)));
        for button in [&*imp.add_button, &*imp.empty_add_button] {
            button.set_label(&add_label(can_manage));
            button.set_visible(true);
        }
    }

    fn show_account(&self, widgets: &[AccountWidget]) {
        let imp = self.imp();
        imp.account_list.remove_all();
        let room_id = imp
            .room_id
            .borrow()
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        for item in widgets {
            let fields = link::fields(&item.widget, &room_id);
            imp.account_list
                .append(&self.row(&item.widget, &fields, Place::Account));
        }
        imp.account_list.set_visible(!widgets.is_empty());
        imp.account_heading.set_visible(!widgets.is_empty());
    }

    fn show_failed(&self, can_manage: bool) {
        let imp = self.imp();
        imp.can_manage.set(can_manage);
        imp.widgets_list.remove_all();
        imp.widgets_stack.set_visible_child_name("failed");
    }

    // Re-reads the state afterwards, and `account` writes account data instead of room state.
    fn save_widget(
        &self,
        state_key: &str,
        url: &str,
        name: &str,
        widget_type: &str,
        account: bool,
    ) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let (state_key, url) = (state_key.to_owned(), url.to_owned());
        let (name, widget_type) = (name.to_owned(), widget_type.to_owned());
        crate::support::widgets::on_tokio_try(
            self,
            async move {
                if account {
                    crate::matrix::save_account_widget(
                        &room.client(),
                        &state_key,
                        &url,
                        &name,
                        &widget_type,
                    )
                    .await
                } else {
                    crate::matrix::save_widget(&room, &state_key, &url, &name, &widget_type).await
                }
            },
            move |view, done| view.after_write(done, account),
        );
    }

    fn remove_widget(&self, state_key: &str, place: Place) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let state_key = state_key.to_owned();
        crate::support::widgets::on_tokio_try(
            self,
            async move {
                if place == Place::Account {
                    crate::matrix::remove_account_widget(&room.client(), &state_key).await
                } else {
                    crate::matrix::remove_widget(&room, &state_key).await
                }
            },
            move |view, done| view.after_write(done, place == Place::Account),
        );
    }

    // Pins to the top, or moves to the side panel, for every member.
    fn set_pinned(&self, state_key: &str, pin: bool) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let state_key = state_key.to_owned();
        crate::support::widgets::on_tokio_try(
            self,
            async move { crate::matrix::set_widget_pinned(&room, &state_key, pin).await },
            |view, done| view.after_write(done, false),
        );
    }

    // Reports a refusal, then refreshes either way. `account` means account data, not room state.
    fn after_write(&self, done: Result<(), crate::domain::error_text::Failure>, account: bool) {
        if let Err(error) = done {
            tracing::warn!(%error, account, "failed to write widget");
            let body = refusal_words(&error, account);
            let dialog = adw::AlertDialog::new(
                Some(&gettextrs::gettext("Couldn't Change Widget")),
                Some(&body),
            );
            dialog.add_response("close", &gettextrs::gettext("Close"));
            crate::support::dialog::close_on_ctrl_w(&dialog);
            dialog.present(Some(self));
        }
        self.refresh();
    }

    fn row(&self, widget: &RoomWidget, fields: &TemplateFields, place: Place) -> adw::ActionRow {
        let row = adw::ActionRow::new();
        row.set_title(&glib::markup_escape_text(&widget.name));
        row.set_title_lines(1);
        row.set_subtitle(&glib::markup_escape_text(&row_subtitle(widget, place)));
        row.set_subtitle_lines(1);

        let icon = gtk::Image::from_icon_name(widget.kind().icon_name());
        row.add_prefix(&icon);
        let resolved = resolved_url(widget, fields);
        let link = resolved
            .as_ref()
            .map_or_else(|_| widget.url.clone(), ToString::to_string);
        let open = self.open_button(widget, resolved);
        let menu = row_menu_of(
            place,
            self.imp().can_manage.get(),
            self.imp().can_edit_layout.get(),
            self.imp().pinned_count.get(),
            open.is_sensitive(),
        );
        row.insert_action_group(
            row_menu::GROUP,
            Some(&self.row_actions(widget, link, &open, menu, place)),
        );
        row.add_suffix(&open);
        row.add_suffix(&menu_button(widget));
        row_menu::attach(&row);
        row
    }

    fn row_actions(
        &self,
        widget: &RoomWidget,
        link: String,
        open: &gtk::Button,
        menu: row_menu::RowMenu,
        place: Place,
    ) -> gtk::gio::SimpleActionGroup {
        let group = gtk::gio::SimpleActionGroup::new();
        let action = |name: &str| {
            let action = gtk::gio::SimpleAction::new(name, None);
            action.set_enabled(menu.enables(name));
            action
        };
        let open_action = action("open");
        open_action.connect_activate(weak!(open, move |_, _| open.emit_clicked()));
        let embed = action("embed");
        let shown = widget.clone();
        embed.connect_activate(weak!(self as view, move |_, _| view
            .open_here(&shown, None, place)));
        let surface = gtk::gio::SimpleAction::new("surface", Some(glib::VariantTy::STRING));
        surface.set_enabled(menu.enables("surface"));
        let shown = widget.clone();
        surface.connect_activate(weak!(self as view, move |_, target| {
            let chosen = target
                .and_then(glib::Variant::str)
                .and_then(crate::domain::widget_surface::Surface::from_key);
            if chosen.is_some() {
                view.open_here(&shown, chosen, place);
            }
        }));
        let copy = action("copy");
        copy.connect_activate(weak!(self as view, move |_, _| copy_link(&view, &link)));
        let change = action("change");
        let shown = widget.clone();
        change.connect_activate(weak!(self as view, move |_, _| manage::present_form(
            &view,
            Some((&shown, place))
        )));
        let remove = action("remove");
        let shown = widget.clone();
        remove.connect_activate(weak!(self as view, move |_, _| manage::confirm_remove(
            &view, &shown, place
        )));
        let forget = action("forget");
        #[cfg(feature = "web-embed")]
        {
            let of_account = matches!(place, Place::Account);
            let keys = self.imp().room.borrow().as_ref().map(|room| {
                crate::widgets_embed::consent::memory::keys_of(room, widget, of_account)
            });
            forget.connect_activate(move |_, _| {
                if let Some(keys) = &keys {
                    crate::widgets_embed::consent::memory::revoke(&keys.grant_key);
                    crate::widgets_embed::consent::memory::revoke(&keys.sticker_key);
                }
            });
        }
        let pin = action("pin");
        let key = widget.state_key.clone();
        pin.connect_activate(weak!(self as view, move |_, _| view.set_pinned(&key, true)));
        let unpin = action("unpin");
        let key = widget.state_key.clone();
        unpin.connect_activate(weak!(self as view, move |_, _| view.set_pinned(&key, false)));
        for action in [
            open_action,
            embed,
            surface,
            copy,
            forget,
            change,
            remove,
            pin,
            unpin,
        ] {
            group.add_action(&action);
        }
        group
    }

    // Disabled for a URL Breve refuses, and while opening widgets is off in the settings.
    fn open_button(
        &self,
        widget: &RoomWidget,
        resolved: Result<url::Url, crate::matrix::UrlProblem>,
    ) -> gtk::Button {
        let button = gtk::Button::with_label(&gettextrs::gettext("Open"));
        button.set_valign(gtk::Align::Center);
        // Without this a screen reader reads a list of buttons that all say "Open".
        button.update_property(&[gtk::accessible::Property::Label(&format!(
            "{} {}",
            gettextrs::gettext("Open"),
            crate::support::chars::prefix(&widget.name, NAME_IN_LABEL)
        ))]);
        let url = match resolved {
            Ok(url) => url,
            Err(problem) => {
                button.set_sensitive(false);
                button.set_tooltip_text(Some(&gettextrs::gettext(problem.message())));
                return button;
            }
        };
        if !crate::settings::WIDGET_OPEN_EXTERNAL.get() {
            button.set_sensitive(false);
            button.set_tooltip_text(Some(&gettextrs::gettext(
                "Widgets are turned off in settings.",
            )));
            return button;
        }
        let widget = widget.clone();
        button.connect_clicked(weak!(self as view, move |_| {
            // Log the kind (a classified enum), not the URL. A widget URL can name the rooms
            // the user is in.
            tracing::debug!(kind = ?widget.kind(), "widget open requested");
            open::open_widget(
                &view,
                &widget.name,
                (&widget.url, &url),
                view.is_encrypted(),
            );
        }));
        button
    }

    /// Runs the widget in Breve on the surface `chosen` names, else the default.
    #[cfg_attr(
        not(feature = "web-embed"),
        expect(clippy::unused_self, reason = "no web view in this build")
    )]
    fn open_here(
        &self,
        widget: &RoomWidget,
        chosen: Option<crate::domain::widget_surface::Surface>,
        place: Place,
    ) {
        #[cfg(feature = "web-embed")]
        {
            let Some(room) = self.imp().room.borrow().clone() else {
                return;
            };
            let of_account = place == Place::Account;
            embed::open_in_breve(self, &room, widget, self.is_encrypted(), chosen, of_account);
        }
        #[cfg(not(feature = "web-embed"))]
        let _ = (widget, chosen, place);
    }

    pub(crate) fn is_encrypted(&self) -> bool {
        self.imp().encrypted.get()
    }
}

const NAME_IN_LABEL: usize = 80;

// Shows the same menu as a right-click.
fn menu_button(widget: &RoomWidget) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .menu_model(&row_menu::model())
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.set_tooltip_text(Some(&gettextrs::gettext("Widget menu")));
    // Without the name, each button reads the same to a screen reader.
    button.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("Widget menu for {name}").replace(
            "{name}",
            crate::support::chars::prefix(&widget.name, NAME_IN_LABEL),
        ),
    )]);
    button
}

fn copy_link(near: &impl IsA<gtk::Widget>, link: &str) {
    near.clipboard().set_text(link);
    crate::support::widgets::toast_near(near, &gettextrs::gettext("Link copied"));
}

// Account widgets always allow Change and Remove, and have no layout position.
fn row_menu_of(
    place: Place,
    can_manage: bool,
    can_edit_layout: bool,
    pinned_count: usize,
    opens: bool,
) -> row_menu::RowMenu {
    match place {
        Place::Room { pinned } => row_menu::RowMenu::of(can_manage, opens).with_pin(
            can_edit_layout,
            pinned,
            order::can_pin_more(pinned_count),
        ),
        Place::Account => row_menu::RowMenu::of(true, opens),
    }
}

// "Pinned" first for a pinned widget, the kind, and who added a room widget. A sticker picker of
// the account says so.
fn row_subtitle(widget: &RoomWidget, place: Place) -> String {
    let kind = widget.kind_label();
    match place {
        Place::Account if crate::matrix::is_sticker_picker(widget) => {
            gettextrs::gettext("Sticker picker · All your rooms")
        }
        Place::Account => format!("{kind} · {}", gettextrs::gettext("All your rooms")),
        Place::Room { pinned } => {
            let base = match widget.sender.as_deref() {
                Some(sender) => format!(
                    "{kind} · {}",
                    gettextrs::gettext("Added by {name}").replace("{name}", sender)
                ),
                None => kind,
            };
            if pinned {
                format!("{} · {base}", gettextrs::gettext("Pinned"))
            } else {
                base
            }
        }
    }
}

/// Lets one refresh run and queues asks arriving meanwhile for one more round.
#[derive(Default)]
pub(crate) struct RefreshGate {
    loading: bool,
    queued: bool,
}

impl RefreshGate {
    // `false` means one runs and the gate keeps the ask.
    fn begin(&mut self) -> bool {
        if self.loading {
            self.queued = true;
            return false;
        }
        self.loading = true;
        true
    }

    // `true` asks for one more round.
    fn finish(&mut self) -> bool {
        self.loading = false;
        std::mem::take(&mut self.queued)
    }
}

// The power level applies to room state only.
fn refusal_body(account: bool) -> String {
    if account {
        gettextrs::gettext(
            "Your homeserver refused the change to your widgets. Check that you're \
             connected, then try again.",
        )
    } else {
        gettextrs::gettext(
            "Your homeserver refused the change. Your power level in this room might \
             be too low.",
        )
    }
}

// A permission refusal in a room names the power level, while other known reasons explain
// themselves.
fn refusal_words(error: &crate::domain::error_text::Failure, account: bool) -> String {
    use crate::domain::error_text::Reason;
    match error.reason {
        Some(Reason::Forbidden) if !account => refusal_body(false),
        _ => error.words().unwrap_or_else(|| refusal_body(account)),
    }
}

fn empty_description(can_manage: bool) -> String {
    if can_manage {
        gettextrs::gettext("No widgets in this room yet.")
    } else {
        gettextrs::gettext(
            "No widgets in this room yet. You can add a personal widget for all your rooms.",
        )
    }
}

// Without the room power, users add to their account.
fn add_label(can_manage: bool) -> String {
    if can_manage {
        gettextrs::gettext("Add Widget…")
    } else {
        gettextrs::gettext("Add Your Own Widget…")
    }
}

#[cfg(test)]
pub(crate) fn test_widget(url: &str, name: &str, widget_type: &str) -> RoomWidget {
    RoomWidget {
        state_key: "w1".to_owned(),
        url: url.to_owned(),
        widget_type: widget_type.to_owned(),
        name: name.to_owned(),
        title: None,
        data: serde_json::Value::Null,
        sender: Some("@alice:example.org".to_owned()),
        timestamp: Some(1),
    }
}

#[cfg(test)]
mod tests;
