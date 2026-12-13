//! Verification dialog for an incoming or user-started request. Shows a QR code to scan, or emoji
//! to compare. The actor in `crate::matrix::verification` drives it over channels.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::matrix::{
    VerificationControl, VerificationControlSender, VerificationUpdate, VerificationUpdateReceiver,
};

/// Names the requester by display name and always adds the user ID. Anyone can set their name to
/// "this device".
pub(crate) fn requester_label(name: Option<&str>, user_id: &str) -> String {
    match name
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != user_id)
    {
        Some(name) => format!("{name} ({user_id})"),
        None => user_id.to_owned(),
    }
}

// Description for a request from another device of the same account. That session picks the
// device ID, which goes into the markup escaped.
fn device_description(description: &str, other_device: &str) -> String {
    format!("{description} ({})", glib::markup_escape_text(other_device))
}

/// Returns `(title, description)` for the request page. `requester` is `None` for a device of this
/// account, otherwise the other user's name. The description is markup, the title plain text.
pub(crate) fn request_copy(requester: Option<&str>) -> (String, String) {
    match requester {
        None => (
            gettextrs::gettext("Verify this device"),
            gettextrs::gettext("Another device of your account asked to verify this one."),
        ),
        Some(name) => (
            gettextrs::gettext("Verify {name}").replace("{name}", name),
            // The description and the notification body are markup.
            gettextrs::gettext(
                "{name} asked to verify you. Compare the emoji with them to make sure you're each talking to the right person.",
            )
            .replace("{name}", &glib::markup_escape_text(name)),
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    /// The request is out and the other side has not taken part yet.
    Answer,
    /// The user confirmed the emoji or the scan. The other side confirms next.
    Confirm,
}

/// Returns `(title, description)` for the waiting page. `person` is true for another user, false
/// for a device of this account.
pub(crate) fn waiting_copy(person: bool, step: Wait) -> (String, String) {
    match (person, step) {
        (false, Wait::Answer) => (
            gettextrs::gettext("Waiting for the other device…"),
            gettextrs::gettext(
                "Open Breve or another Matrix app on your other device, then follow its steps.",
            ),
        ),
        (false, Wait::Confirm) => (
            gettextrs::gettext("Waiting for the other device to confirm…"),
            gettextrs::gettext("Your other device asks the same question. Confirm there too."),
        ),
        (true, Wait::Answer) => (
            gettextrs::gettext("Waiting for the other person…"),
            gettextrs::gettext(
                "They need to accept the request in their Matrix app, then follow its steps.",
            ),
        ),
        (true, Wait::Confirm) => (
            gettextrs::gettext("Waiting for the other person to confirm…"),
            gettextrs::gettext("They need to confirm that the emoji match on their side."),
        ),
    }
}

/// `own` is true for a device of this account, false for another user.
pub(crate) fn done_copy(own: bool) -> (String, String) {
    if own {
        (
            gettextrs::gettext("Device verified"),
            gettextrs::gettext("Your other devices now trust this one."),
        )
    } else {
        (
            gettextrs::gettext("Person verified"),
            gettextrs::gettext("You now trust this person's identity."),
        )
    }
}

/// The request is sent in a DM. If none exists, the SDK creates one and invites the user.
pub(crate) fn start_words(has_direct_message: bool) -> (String, String) {
    let body = if has_direct_message {
        gettextrs::gettext(
            "Sends the verification request in your direct message with this person.",
        )
    } else {
        gettextrs::gettext(
            "Creates a direct message with this person, invites them, and sends the verification request there.",
        )
    };
    (gettextrs::gettext("Verify This Person?"), body)
}

/// Parents the dialog on the window holding `asker` when it opens. A tab can move to
/// another window while the confirmation and the request are pending. `earlier`, the window of the
/// confirmation, is used only if `asker` is gone or in no window.
pub(crate) fn dialog_parent(
    asker: Option<&gtk::Widget>,
    earlier: Option<gtk::Window>,
) -> Option<gtk::Window> {
    asker
        .and_then(gtk::Widget::root)
        .and_downcast::<gtk::Window>()
        .or(earlier)
}

pub(crate) fn confirm_user_verification(
    parent: &impl IsA<gtk::Widget>,
    client: &matrix_sdk::Client,
    user_id: &matrix_sdk::ruma::UserId,
    start: impl Fn() + 'static,
) {
    // A device on the user's own account gets a request without a direct message.
    if client.user_id() == Some(user_id) {
        start();
        return;
    }
    let (heading, body) = start_words(client.get_dm_room(user_id).is_some());
    let dialog = crate::support::widgets::confirm_dialog(
        &heading,
        &body,
        &gettextrs::gettext("Verify"),
        adw::ResponseAppearance::Suggested,
        start,
    );
    dialog.present(Some(parent));
}

fn update_page_name(update: &VerificationUpdate) -> &'static str {
    match update {
        VerificationUpdate::Requested { .. } => "request",
        VerificationUpdate::Asked | VerificationUpdate::Ready => "waiting",
        VerificationUpdate::Qr { .. } => "qr",
        // Only a note on the code page. If a scan came first, that page stays.
        VerificationUpdate::NoEmoji => "",
        VerificationUpdate::QrScanned => "qr-scanned",
        VerificationUpdate::Sas { .. } => "sas",
        VerificationUpdate::Done { .. } => "done",
        VerificationUpdate::Cancelled { .. } | VerificationUpdate::Failed { .. } => "cancelled",
    }
}

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/verification.ui")]
    pub struct VerificationDialog {
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub request_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub waiting_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub accept_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub decline_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub qr_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub emoji_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub qr_yes_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub qr_no_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub sas_box: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub match_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub mismatch_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub cancelled_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub cancel_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub done_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub done_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub close_button: TemplateChild<gtk::Button>,
        pub(crate) control: RefCell<Option<VerificationControlSender>>,
        /// `None` for a device of this account.
        pub(crate) requester: RefCell<Option<String>>,
        /// The other side is another user, not a device of this account.
        pub(crate) person: std::cell::Cell<bool>,
    }

    impl std::fmt::Debug for VerificationDialog {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("VerificationDialog").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for VerificationDialog {
        const NAME: &'static str = "VerificationDialog";
        type Type = super::VerificationDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for VerificationDialog {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            self.accept_button
                .connect_clicked(weak!(obj, move |_| obj.send(VerificationControl::Accept)));
            self.match_button.connect_clicked(weak!(obj, move |_| {
                // Show the waiting page first. A flow that already ended then shows that.
                obj.show_waiting(Wait::Confirm);
                obj.send(VerificationControl::Confirm);
            }));
            self.mismatch_button
                .connect_clicked(weak!(obj, move |_| obj.send(VerificationControl::Mismatch)));
            for (button, control, step) in [
                (
                    &self.emoji_button,
                    VerificationControl::UseEmoji,
                    Wait::Answer,
                ),
                (
                    &self.qr_yes_button,
                    VerificationControl::Confirm,
                    Wait::Confirm,
                ),
            ] {
                button.connect_clicked(weak!(obj, move |_| {
                    obj.show_waiting(step);
                    obj.send(control);
                }));
            }
            self.qr_no_button
                .connect_clicked(weak!(obj, move |_| obj.send(VerificationControl::Mismatch)));
            // Each close button cancels the flow, and after it ends, cancelling does nothing.
            for button in [
                &self.decline_button,
                &self.cancel_button,
                &self.close_button,
                &self.done_button,
            ] {
                button.connect_clicked(weak!(obj, move |_| {
                    obj.send(VerificationControl::Cancel);
                    obj.close();
                }));
            }
            // Escape and a click outside reach no button, which is why `closed` cancels too. The
            // actor would wait forever otherwise. A second Cancel is harmless.
            obj.connect_closed(|obj| obj.send(VerificationControl::Cancel));
            crate::support::dialog::close_on_ctrl_w(&*obj);
        }
    }

    impl WidgetImpl for VerificationDialog {}
    impl AdwDialogImpl for VerificationDialog {}
}

glib::wrapper! {
    pub struct VerificationDialog(ObjectSubclass<imp::VerificationDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl Default for VerificationDialog {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl VerificationDialog {
    /// Call before [`Self::start`].
    pub(crate) fn set_requester(&self, requester: Option<String>) {
        self.imp().person.set(requester.is_some());
        self.imp().requester.replace(requester);
    }

    /// Call before [`Self::start`] when this side began the verification. `true` for another user,
    /// `false` for a device of this account.
    pub(crate) fn set_other_user(&self, person: bool) {
        self.imp().person.set(person);
    }

    fn show_waiting(&self, step: Wait) {
        let imp = self.imp();
        let (title, description) = waiting_copy(imp.person.get(), step);
        imp.waiting_page.set_title(&title);
        imp.waiting_page.set_description(Some(&description));
        imp.stack.set_visible_child_name("waiting");
    }

    pub(crate) fn start(
        &self,
        mut updates: VerificationUpdateReceiver,
        control: VerificationControlSender,
    ) {
        self.imp().control.replace(Some(control));
        // Upgrade on each iteration. The actor holds the update sender until a cancel, and a strong
        // reference across the whole loop would keep a closed dialog alive.
        let weak_dialog = self.downgrade();
        glib::spawn_future_local(async move {
            while let Some(update) = updates.recv().await {
                let Some(dialog) = weak_dialog.upgrade() else {
                    break;
                };
                dialog.apply(&update);
            }
        });
    }

    pub(crate) fn apply(&self, update: &VerificationUpdate) {
        let imp = self.imp();
        let page = update_page_name(update);
        if matches!(
            update,
            VerificationUpdate::Asked | VerificationUpdate::Ready
        ) {
            self.show_waiting(Wait::Answer);
        } else if !page.is_empty() {
            imp.stack.set_visible_child_name(page);
        }
        match update {
            VerificationUpdate::Requested { other_device } => {
                let requester = imp.requester.borrow().clone();
                let (title, description) = request_copy(requester.as_deref());
                imp.request_page.set_title(&title);
                let description = if requester.is_some() {
                    description
                } else {
                    device_description(&description, other_device.as_ref())
                };
                imp.request_page.set_description(Some(&description));
            }
            VerificationUpdate::Qr { width, modules } => {
                let texture = crate::dialogs::qr_code::texture(*width, modules);
                imp.qr_picture.set_paintable(Some(&texture));
            }
            VerificationUpdate::Sas { emojis } => self.show_emojis(emojis),
            VerificationUpdate::NoEmoji => {
                imp.emoji_button.set_visible(false);
                crate::support::widgets::toast_near(
                    self,
                    &gettextrs::gettext(
                        "The other device can't compare emoji. Scan this code with it.",
                    ),
                );
            }
            VerificationUpdate::Done { own } => {
                let (title, description) = done_copy(*own);
                imp.done_page.set_title(&title);
                imp.done_page.set_description(Some(&description));
            }
            VerificationUpdate::Cancelled { reason } => {
                imp.cancelled_page.set_description(Some(reason));
            }
            VerificationUpdate::Failed { error } => {
                let words = crate::domain::error_text::reason(error);
                imp.cancelled_page.set_description(Some(&words));
            }
            _ => {}
        }
    }

    fn show_emojis(&self, emojis: &[(String, String)]) {
        let flow = &self.imp().sas_box;
        flow.remove_all();
        for (symbol, description) in emojis {
            let cell = gtk::Box::new(gtk::Orientation::Vertical, 2);
            // Screen readers read only the caption, not both the glyph and the caption.
            let glyph = gtk::Label::builder()
                .label(symbol)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            glyph.add_css_class("title-1");
            let caption = gtk::Label::new(Some(description));
            caption.add_css_class("dimmed");
            caption.add_css_class("caption");
            cell.append(&glyph);
            cell.append(&caption);
            flow.insert(&cell, -1);
        }
    }

    fn send(&self, control: VerificationControl) {
        let cancel = matches!(control, VerificationControl::Cancel);
        let sent = self
            .imp()
            .control
            .borrow()
            .as_ref()
            .is_some_and(|sender| sender.send(control).is_ok());
        // The flow already ended, so say so here. A button that does nothing looks like a hang.
        if !sent && !cancel {
            self.apply(&VerificationUpdate::Cancelled {
                reason: gettextrs::gettext("The verification ended. Start it again."),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_opens_in_tab_window() {
        skip_without_gtk!();
        let tab = gtk::Label::new(None);
        let (before, now) = (gtk::Window::new(), gtk::Window::new());
        before.set_child(Some(&tab));
        before.set_child(None::<&gtk::Widget>);
        now.set_child(Some(&tab));
        assert_eq!(
            dialog_parent(Some(tab.upcast_ref()), Some(before.clone())),
            Some(now.clone())
        );
        assert_eq!(
            dialog_parent(None, Some(before.clone())),
            Some(before.clone())
        );
        now.set_child(None::<&gtk::Widget>);
        assert_eq!(
            dialog_parent(Some(tab.upcast_ref()), Some(before.clone())),
            Some(before.clone()),
            "a closed tab"
        );
        before.destroy();
        now.destroy();
    }

    #[test]
    fn request_names_person_who_asked() {
        assert_eq!(
            requester_label(Some("this device"), "@alice:example.org"),
            "this device (@alice:example.org)",
            "name plus user ID"
        );
        assert_eq!(
            requester_label(Some(" "), "@alice:example.org"),
            "@alice:example.org"
        );
        assert_eq!(
            requester_label(Some("@alice:example.org"), "@alice:example.org"),
            "@alice:example.org"
        );
        let (own_title, own_body) = request_copy(None);
        assert_eq!(own_title, "Verify this device");
        assert!(own_body.contains("your account"));
        let (title, body) = request_copy(Some("Alice"));
        assert_eq!(title, "Verify Alice");
        assert!(body.starts_with("Alice asked to verify you"));
    }

    // The description and notification body are markup, but a display name is text a remote user
    // chose.
    #[test]
    fn name_markup_plain_in_description() {
        let name = r#"<a href="smb://x">Bob</a> & co"#;
        let (title, body) = request_copy(Some(name));
        assert_eq!(title, format!("Verify {name}"), "plain text title");
        assert!(body.starts_with("&lt;a href=&quot;smb://x&quot;&gt;Bob&lt;/a&gt; &amp; co asked"));
    }

    #[test]
    fn waiting_page_names_user_step() {
        let (device, _) = waiting_copy(false, Wait::Answer);
        let (device_confirm, _) = waiting_copy(false, Wait::Confirm);
        let (person, body) = waiting_copy(true, Wait::Answer);
        let (person_confirm, _) = waiting_copy(true, Wait::Confirm);
        assert_eq!(device, "Waiting for the other device…");
        assert_eq!(device_confirm, "Waiting for the other device to confirm…");
        assert_eq!(person, "Waiting for the other person…");
        assert_eq!(person_confirm, "Waiting for the other person to confirm…");
        assert!(!body.contains("your other device"), "{body}");
    }

    #[test]
    fn match_switches_waiting_to_confirm() {
        skip_without_gtk!();
        let (_update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        let (control_tx, _control_rx) = tokio::sync::mpsc::unbounded_channel();
        let dialog = VerificationDialog::default();
        dialog.set_other_user(true);
        dialog.start(update_rx, control_tx);
        dialog.apply(&VerificationUpdate::Asked);
        assert_eq!(
            dialog.imp().waiting_page.title(),
            "Waiting for the other person…"
        );
        dialog.imp().match_button.emit_clicked();
        assert_eq!(
            dialog.imp().waiting_page.title(),
            "Waiting for the other person to confirm…"
        );
    }

    #[test]
    fn device_id_plain_in_description() {
        let description = device_description("Asked.", "<b>X</b>");
        assert_eq!(description, "Asked. (&lt;b&gt;X&lt;/b&gt;)");
    }

    // The seven emoji wrap in a narrow window: seven cells in one line need about 600 pixels.
    #[test]
    fn seven_emoji_fit_narrow_window() {
        skip_without_gtk!();
        let dialog = VerificationDialog::default();
        let seven: Vec<(String, String)> = [
            "Headphones",
            "Strawberry",
            "Light Bulb",
            "Paperclip",
            "Thumbs Up",
            "Aeroplane",
            "Butterfly",
        ]
        .iter()
        .map(|name| ("🎧".to_owned(), (*name).to_owned()))
        .collect();
        dialog.show_emojis(&seven);
        let (min, _, _, _) = dialog
            .imp()
            .sas_box
            .measure(gtk::Orientation::Horizontal, -1);
        assert!(min <= 360 - 36, "the emoji need {min}px");
    }

    #[test]
    fn page_name_covers_every_state() {
        assert_eq!(
            update_page_name(&VerificationUpdate::Requested {
                other_device: "DEV".into()
            }),
            "request"
        );
        assert_eq!(update_page_name(&VerificationUpdate::Ready), "waiting");
        assert_eq!(
            update_page_name(&VerificationUpdate::Qr {
                width: 1,
                modules: vec![true]
            }),
            "qr"
        );
        assert_eq!(
            update_page_name(&VerificationUpdate::QrScanned),
            "qr-scanned"
        );
        assert_eq!(
            update_page_name(&VerificationUpdate::Sas { emojis: vec![] }),
            "sas"
        );
        assert_eq!(update_page_name(&VerificationUpdate::Asked), "waiting");
        assert_eq!(
            update_page_name(&VerificationUpdate::Done { own: false }),
            "done"
        );
        assert_eq!(
            update_page_name(&VerificationUpdate::Cancelled { reason: "x".into() }),
            "cancelled"
        );
        assert_eq!(
            update_page_name(&VerificationUpdate::Failed { error: "x".into() }),
            "cancelled"
        );
    }

    #[test]
    fn step_after_end_says_so() {
        skip_without_gtk!();
        let dialog = VerificationDialog::default();
        let (control, receiver) = tokio::sync::mpsc::unbounded_channel();
        drop(receiver);
        dialog.imp().control.replace(Some(control));
        dialog.imp().match_button.emit_clicked();
        assert_eq!(
            dialog.imp().stack.visible_child_name().as_deref(),
            Some("cancelled")
        );
    }

    #[test]
    fn failed_step_says_why() {
        skip_without_gtk!();
        let dialog = VerificationDialog::default();
        dialog.apply(&VerificationUpdate::Failed {
            error: "[429 / M_LIMIT_EXCEEDED] Too many requests".into(),
        });
        let imp = dialog.imp();
        assert_eq!(imp.stack.visible_child_name().as_deref(), Some("cancelled"));
        let description = imp.cancelled_page.description().unwrap_or_default();
        assert!(description.contains("Too many requests"), "{description}");
        assert!(!description.contains("M_LIMIT_EXCEEDED"), "{description}");
    }

    #[test]
    fn verification_dialog_builds_its_template() {
        skip_without_gtk!();
        let dialog = VerificationDialog::default();
        assert_eq!(
            dialog.imp().stack.visible_child_name().as_deref(),
            Some("request")
        );
    }

    #[test]
    fn every_page_fits_short_window() {
        skip_without_gtk!();
        let dialog = VerificationDialog::default();
        dialog.apply(&VerificationUpdate::Qr {
            width: 57,
            modules: vec![true; 57 * 57],
        });
        let imp = dialog.imp();
        assert!(!imp.stack.is_vhomogeneous() && !imp.stack.is_hhomogeneous());
        for page in [
            "request",
            "waiting",
            "qr",
            "qr-scanned",
            "sas",
            "done",
            "cancelled",
        ] {
            imp.stack.set_visible_child_name(page);
            let (floor, _, _, _) = imp.stack.measure(gtk::Orientation::Vertical, 400);
            assert!(floor < 600, "{page} page {floor} px");
        }
        // A 57-module code is 390 px on a side, but the page can be shorter.
        imp.stack.set_visible_child_name("qr");
        let (page_floor, _, _, _) = imp.stack.measure(gtk::Orientation::Vertical, 400);
        let (code_floor, _, _, _) = imp.qr_picture.measure(gtk::Orientation::Vertical, -1);
        assert!(page_floor < 390, "code page {page_floor} px");
        assert!(
            (200..390).contains(&code_floor),
            "code floor {code_floor} px"
        );
    }

    fn settle_until(mut done: impl FnMut() -> bool) -> bool {
        for _ in 0..400 {
            crate::test_support::pump();
            if done() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn dismissing_stops_update_pump() {
        use gtk::prelude::ObjectExt;

        skip_without_gtk!();
        let (update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        let (control_tx, _control_rx) = tokio::sync::mpsc::unbounded_channel();

        let dialog = VerificationDialog::default();
        let weak = dialog.downgrade();
        dialog.start(update_rx, control_tx);
        // Let the pump run first. A strong reference starts at the first poll.
        let _ = update_tx.send(VerificationUpdate::Ready);
        assert!(
            settle_until(|| dialog.imp().stack.visible_child_name().as_deref() == Some("waiting")),
            "pump never started"
        );

        drop(dialog);
        // The actor still holds the sender.
        let _ = update_tx.send(VerificationUpdate::Ready);
        assert!(
            settle_until(|| weak.upgrade().is_none()),
            "pump keeps dialog alive"
        );
    }

    #[test]
    fn closing_dialog_cancels_verification() {
        use gtk::prelude::ObjectExt;

        skip_without_gtk!();
        let (_update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        let (control_tx, mut control_rx) = tokio::sync::mpsc::unbounded_channel();

        let dialog = VerificationDialog::default();
        dialog.start(update_rx, control_tx);
        // `close()` does nothing on a dialog that isn't presented. Emit the signal instead.
        dialog.emit_by_name::<()>("closed", &[]);

        assert!(
            matches!(control_rx.try_recv(), Ok(VerificationControl::Cancel)),
            "close didn't cancel"
        );
    }

    #[test]
    fn waiting_page_can_cancel() {
        skip_without_gtk!();
        let (_update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        let (control_tx, mut control_rx) = tokio::sync::mpsc::unbounded_channel();
        let dialog = VerificationDialog::default();
        dialog.start(update_rx, control_tx);
        dialog.apply(&VerificationUpdate::Asked);
        let imp = dialog.imp();
        assert_eq!(imp.stack.visible_child_name().as_deref(), Some("waiting"));
        let page = imp
            .stack
            .visible_child()
            .and_downcast::<adw::StatusPage>()
            .expect("a status page");
        assert!(page.description().is_some_and(|text| !text.is_empty()));
        imp.cancel_button.emit_clicked();
        assert!(matches!(
            control_rx.try_recv(),
            Ok(VerificationControl::Cancel)
        ));
    }

    #[test]
    fn code_shows_buttons_answer() {
        skip_without_gtk!();
        let (_update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        let (control_tx, mut control_rx) = tokio::sync::mpsc::unbounded_channel();
        let dialog = VerificationDialog::default();
        dialog.start(update_rx, control_tx);

        dialog.apply(&VerificationUpdate::Qr {
            width: 21,
            modules: vec![true; 21 * 21],
        });
        let imp = dialog.imp();
        assert_eq!(imp.stack.visible_child_name().as_deref(), Some("qr"));
        assert!(imp.qr_picture.paintable().is_some());

        imp.emoji_button.emit_clicked();
        assert!(matches!(
            control_rx.try_recv(),
            Ok(VerificationControl::UseEmoji)
        ));

        dialog.apply(&VerificationUpdate::QrScanned);
        imp.qr_yes_button.emit_clicked();
        assert!(matches!(
            control_rx.try_recv(),
            Ok(VerificationControl::Confirm)
        ));
        imp.qr_no_button.emit_clicked();
        assert!(matches!(
            control_rx.try_recv(),
            Ok(VerificationControl::Mismatch)
        ));
    }

    #[test]
    fn confirmation_states_whether_dm_created() {
        let (heading, made) = start_words(false);
        assert!(!heading.is_empty());
        assert!(made.contains("invites"), "{made}");
        let (_, used) = start_words(true);
        assert!(!used.contains("invites"), "{used}");
    }

    #[test]
    fn no_emoji_leaves_qr_showing() {
        skip_without_gtk!();
        let (_update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        let (control_tx, _control_rx) = tokio::sync::mpsc::unbounded_channel();
        let dialog = VerificationDialog::default();
        dialog.start(update_rx, control_tx);
        dialog.apply(&VerificationUpdate::Qr {
            width: 21,
            modules: vec![true; 21 * 21],
        });
        dialog.apply(&VerificationUpdate::NoEmoji);
        let imp = dialog.imp();
        assert_eq!(imp.stack.visible_child_name().as_deref(), Some("qr"));
        assert!(!imp.emoji_button.is_visible());
        dialog.apply(&VerificationUpdate::QrScanned);
        dialog.apply(&VerificationUpdate::NoEmoji);
        assert_eq!(
            imp.stack.visible_child_name().as_deref(),
            Some("qr-scanned")
        );
    }

    #[test]
    fn end_names_what_was_verified() {
        skip_without_gtk!();
        let (own_title, _) = done_copy(true);
        let (person_title, person_body) = done_copy(false);
        assert_ne!(own_title, person_title);
        assert!(person_body.contains("person"));
        let dialog = VerificationDialog::default();
        dialog.apply(&VerificationUpdate::Done { own: false });
        assert_eq!(dialog.imp().done_page.title(), person_title);
    }
}
