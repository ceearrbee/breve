//! Link a New Device dialog on the Devices page. [`crate::matrix::link_device`] runs the link.
//! Closing stops the run. The new device is told to cancel only before Open the Page is clicked.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::authentication::oauth::qrcode::ContinuationMessageSender;
use matrix_sdk::Client;

use super::AccountPages;
use crate::matrix::link_device::LinkUpdate;

impl AccountPages {
    pub(super) fn offer_link_device(&self, client: &Client) {
        let group = &self.imp().sessions_group;
        if group.header_suffix().is_some() || !crate::matrix::link_device::available(client) {
            return;
        }
        let button = gtk::Button::builder()
            .label(gettextrs::gettext("Link a New Device…"))
            .valign(gtk::Align::Center)
            .build();
        button.add_css_class("flat");
        let client = client.clone();
        button.connect_clicked(move |button| present(button, &client));
        group.set_header_suffix(Some(&button));
    }
}

struct Parts {
    page: adw::StatusPage,
    picture: gtk::Picture,
    entry: gtk::Entry,
    action: gtk::Button,
    handler: std::cell::RefCell<Option<glib::SignalHandlerId>>,
}

fn present(anchor: &gtk::Button, client: &Client) {
    let dialog = crate::new_conversation::form_window(&gettextrs::gettext("Link a New Device"));
    let parts = parts();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&parts.page);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    dialog.set_child(Some(&toolbar));
    show_waiting(&parts);

    let (updates, mut received) = tokio::sync::mpsc::unbounded_channel();
    let run = crate::support::runtime::spawn_abortable(crate::matrix::link_device::start(
        client.clone(),
        updates,
    ));
    // Approval-step continuation. Closing before Open the Page sends its cancel so the new device
    // learns the user stopped. Open the Page consumes it, and a later close only stops the run.
    let held: std::rc::Rc<std::cell::RefCell<Option<ContinuationMessageSender>>> =
        std::rc::Rc::default();
    dialog.connect_closed(glib::clone!(
        #[strong]
        held,
        move |_| stop(held.borrow_mut().take(), run.clone())
    ));
    let parts = std::rc::Rc::new(parts);
    glib::spawn_future_local(async move {
        while let Some(update) = received.recv().await {
            if let LinkUpdate::Approve { go_on, .. } = &update {
                held.replace(Some(go_on.clone()));
            }
            show(&parts, update);
        }
    });
    dialog.present(Some(anchor));
}

const CANCEL_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

// In the approval step the cancel goes to the new device first. The run then ends on its own.
// The abort follows after `CANCEL_WAIT`, or at once if the cancel fails.
fn stop(go_on: Option<ContinuationMessageSender>, run: tokio::task::AbortHandle) {
    let Some(go_on) = go_on else {
        run.abort();
        return;
    };
    crate::support::runtime::spawn_detached(async move {
        if go_on.cancel().await.is_ok() {
            tokio::time::sleep(CANCEL_WAIT).await;
        }
        run.abort();
    });
}

fn parts() -> Parts {
    let picture = gtk::Picture::builder()
        .can_shrink(false)
        .halign(gtk::Align::Center)
        .visible(false)
        .build();
    picture.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "The QR code for the new device",
    ))]);
    let entry = gtk::Entry::builder()
        .max_length(2)
        .width_chars(4)
        .halign(gtk::Align::Center)
        .input_purpose(gtk::InputPurpose::Digits)
        .visible(false)
        .build();
    entry.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "The two numbers from the new device",
    ))]);
    let action = gtk::Button::builder()
        .halign(gtk::Align::Center)
        .visible(false)
        .css_classes(["pill", "suggested-action"])
        .build();
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 12);
    inner.append(&picture);
    inner.append(&entry);
    inner.append(&action);
    let page = adw::StatusPage::builder().child(&inner).build();
    Parts {
        page,
        picture,
        entry,
        action,
        handler: std::cell::RefCell::default(),
    }
}

fn show_waiting(parts: &Parts) {
    parts.page.set_title(&gettextrs::gettext("Getting a Code"));
    parts.page.set_description(None);
}

fn show(parts: &std::rc::Rc<Parts>, update: LinkUpdate) {
    parts.picture.set_visible(false);
    parts.entry.set_visible(false);
    parts.action.set_visible(false);
    // Sending a check code disables the entry and action, so each step starts with both enabled.
    parts.entry.set_sensitive(true);
    parts.action.set_sensitive(true);
    match update {
        LinkUpdate::Qr { width, modules } => {
            parts.page.set_title(&gettextrs::gettext("Scan This Code"));
            parts.page.set_description(Some(&gettextrs::gettext(
                "On the new device, select Sign in with QR code, then scan this code.",
            )));
            parts
                .picture
                .set_paintable(Some(&crate::dialogs::qr_code::texture(width, &modules)));
            parts.picture.set_visible(true);
        }
        LinkUpdate::AskCode(sender) => ask_code(parts, sender),
        LinkUpdate::Approve { url, go_on } => {
            parts
                .page
                .set_title(&gettextrs::gettext("Approve the New Device"));
            parts.page.set_description(Some(&gettextrs::gettext(
                "Approve the new device on your homeserver's web page.",
            )));
            parts.action.set_label(&gettextrs::gettext("Open the Page"));
            parts.action.set_visible(true);
            let opened = std::cell::Cell::new(false);
            connect_once(parts, move |_| {
                crate::support::uri::open(&url);
                if !opened.replace(true) {
                    let go_on = go_on.clone();
                    crate::support::runtime::spawn_detached(async move {
                        if let Err(error) = go_on.confirm().await {
                            tracing::warn!(%error, "link failed to continue after approval page");
                        }
                    });
                }
            });
        }
        LinkUpdate::Sending => {
            parts.page.set_title(&gettextrs::gettext("Sending Keys"));
            parts.page.set_description(Some(&gettextrs::gettext(
                "Sending your account's encryption keys to the new device.",
            )));
        }
        LinkUpdate::Done => {
            parts.page.set_icon_name(Some("object-select-symbolic"));
            parts
                .page
                .set_title(&gettextrs::gettext("New Device Signed In"));
            parts.page.set_description(Some(&gettextrs::gettext(
                "The new device is verified, and it can read your encrypted messages.",
            )));
        }
        LinkUpdate::Failed(failure) => {
            parts.page.set_icon_name(Some("dialog-warning-symbolic"));
            parts
                .page
                .set_title(&gettextrs::gettext("Linking Canceled"));
            parts
                .page
                .set_description(Some(&crate::domain::link_device::words(failure)));
        }
    }
}

fn ask_code(
    parts: &std::rc::Rc<Parts>,
    sender: matrix_sdk::authentication::oauth::qrcode::CheckCodeSender,
) {
    parts
        .page
        .set_title(&gettextrs::gettext("Enter Confirmation Numbers"));
    parts.page.set_description(Some(&gettextrs::gettext(
        "The new device shows two numbers. Type them here.",
    )));
    parts.entry.set_text("");
    parts.entry.set_visible(true);
    parts.action.set_label(&gettextrs::gettext("Continue"));
    parts.action.set_visible(true);
    parts.action.set_sensitive(false);
    let action = parts.action.downgrade();
    parts.entry.connect_changed(move |entry| {
        if let Some(action) = action.upgrade() {
            action.set_sensitive(crate::domain::link_device::check_code(&entry.text()).is_some());
        }
    });
    let weak = std::rc::Rc::downgrade(parts);
    let send = move || {
        let Some(parts) = weak.upgrade() else {
            return;
        };
        let Some(code) = crate::domain::link_device::check_code(&parts.entry.text()) else {
            return;
        };
        parts.entry.set_sensitive(false);
        parts.action.set_sensitive(false);
        let sender = sender.clone();
        crate::support::runtime::spawn_detached(async move {
            if let Err(error) = sender.send(code).await {
                tracing::warn!(%error, "failed to send check code to link");
            }
        });
    };
    let send = std::rc::Rc::new(send);
    let on_enter = send.clone();
    parts.entry.connect_activate(move |_| on_enter());
    connect_once(parts, move |_| send());
}

fn connect_once(parts: &Parts, handler: impl Fn(&gtk::Button) + 'static) {
    if let Some(old) = parts.handler.take() {
        parts.action.disconnect(old);
    }
    parts
        .handler
        .replace(Some(parts.action.connect_clicked(handler)));
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;

    #[test]
    fn check_code_step_enables_button() {
        skip_without_gtk!();
        let parts = std::rc::Rc::new(super::parts());
        parts.entry.set_sensitive(false);
        parts.action.set_sensitive(false);
        super::show(&parts, super::LinkUpdate::Sending);
        assert!(parts.action.is_sensitive());
        assert!(parts.entry.is_sensitive());
    }
}
