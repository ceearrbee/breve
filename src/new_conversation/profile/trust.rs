//! Encryption group of a profile: verification state and devices. Reads the crypto store on open
//! and after a verification dialog closes. Verify shows only if a flow can start.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Client;

use crate::domain::user_trust::{device_subtitle, device_title, devices_summary, UserDevice};
use crate::matrix::UserTrust;

const TONES: [&str; 2] = ["success", "warning"];

#[derive(Clone)]
pub(super) struct TrustParts {
    group: adw::PreferencesGroup,
    row: adw::ActionRow,
    icon: gtk::Image,
    verify: gtk::Button,
    devices: Rc<RefCell<Option<adw::ExpanderRow>>>,
    // Held weakly, as the row holds a closure that holds these parts.
    failure: Rc<glib::WeakRef<adw::ActionRow>>,
    // An answer from an older read shows nothing.
    round: Rc<crate::support::generation::Generation>,
}

// [`TrustParts`] with weak references, for closures held by a row of the group. Strong references
// would keep the group alive through its own child.
#[derive(Clone)]
struct WeakParts {
    group: glib::WeakRef<adw::PreferencesGroup>,
    row: glib::WeakRef<adw::ActionRow>,
    icon: glib::WeakRef<gtk::Image>,
    verify: glib::WeakRef<gtk::Button>,
    devices: Rc<RefCell<Option<adw::ExpanderRow>>>,
    failure: Rc<glib::WeakRef<adw::ActionRow>>,
    round: Rc<crate::support::generation::Generation>,
}

impl TrustParts {
    pub(super) fn new(
        group: adw::PreferencesGroup,
        row: adw::ActionRow,
        icon: gtk::Image,
        verify: gtk::Button,
    ) -> Self {
        Self {
            group,
            row,
            icon,
            verify,
            devices: Rc::default(),
            failure: Rc::default(),
            round: Rc::default(),
        }
    }

    fn downgrade(&self) -> WeakParts {
        WeakParts {
            group: self.group.downgrade(),
            row: self.row.downgrade(),
            icon: self.icon.downgrade(),
            verify: self.verify.downgrade(),
            devices: self.devices.clone(),
            failure: self.failure.clone(),
            round: Rc::clone(&self.round),
        }
    }
}

impl WeakParts {
    fn upgrade(&self) -> Option<TrustParts> {
        Some(TrustParts {
            group: self.group.upgrade()?,
            row: self.row.upgrade()?,
            icon: self.icon.upgrade()?,
            verify: self.verify.upgrade()?,
            devices: self.devices.clone(),
            failure: self.failure.clone(),
            round: Rc::clone(&self.round),
        })
    }
}

/// Reads the verification state and devices of `user_id` into the group. A failed read shows
/// a Try Again row. Verify still appears so the flow can explain why it didn't start.
pub(super) fn load(parts: &TrustParts, client: &Client, user_id: &str) {
    let Ok(person) = OwnedUserId::try_from(user_id.to_owned()) else {
        return;
    };
    let query = client.clone();
    let (weak, client, user_id) = (parts.downgrade(), client.clone(), user_id.to_owned());
    let stamp = parts.round.bump();
    crate::support::widgets::on_tokio_ok(
        &parts.group,
        async move { crate::matrix::user_trust(&query, &person).await },
        move |_, result| {
            let Some(parts) = weak.upgrade().filter(|parts| parts.round.is_current(stamp)) else {
                return;
            };
            match result {
                Ok(trust) => show(&parts, &trust),
                Err(error) => {
                    tracing::warn!(%error, "failed to load person's verification state");
                    show_failure(&parts, &client, &user_id);
                }
            }
        },
    );
}

fn show(parts: &TrustParts, trust: &UserTrust) {
    drop_failure(parts);
    let state = trust.state;
    parts
        .row
        .set_subtitle(&glib::markup_escape_text(&state.note()));
    parts.row.set_visible(true);
    for tone in TONES {
        parts.icon.remove_css_class(tone);
    }
    parts.icon.set_icon_name(state.icon());
    parts.icon.set_visible(state.icon().is_some());
    if let Some(tone) = state.tone() {
        parts.icon.add_css_class(tone);
    }
    parts.verify.set_visible(state.offers_verify());
    replace_devices(parts, &trust.devices);
    parts.group.set_visible(true);
}

fn show_failure(parts: &TrustParts, client: &Client, user_id: &str) {
    clear_for_failure(parts);
    let (weak, client, user_id) = (parts.downgrade(), client.clone(), user_id.to_owned());
    let row = crate::support::widgets::retry_row(
        &gettextrs::gettext("Couldn't Read the Verification State"),
        move || {
            let Some(parts) = weak.upgrade() else {
                return;
            };
            drop_failure(&parts);
            load(&parts, &client, &user_id);
        },
    );
    parts.group.add(&row);
    parts.failure.set(Some(&row));
    parts.group.set_visible(true);
}

// Empties the group after a failed read. An older device list isn't current.
fn clear_for_failure(parts: &TrustParts) {
    drop_failure(parts);
    replace_devices(parts, &[]);
    parts.row.set_visible(false);
    parts.verify.set_visible(true);
}

fn drop_failure(parts: &TrustParts) {
    if let Some(row) = parts.failure.upgrade() {
        parts.failure.set(None);
        parts.group.remove(&row);
    }
}

fn replace_devices(parts: &TrustParts, devices: &[UserDevice]) {
    if let Some(old) = parts.devices.take() {
        parts.group.remove(&old);
    }
    if devices.is_empty() {
        return;
    }
    let row = adw::ExpanderRow::builder()
        .title(gettextrs::gettext("Devices"))
        .subtitle(glib::markup_escape_text(&devices_summary(devices)))
        .build();
    crate::support::paged::append_paged(
        &row,
        Rc::new(devices.to_vec()),
        &gettextrs::gettext("Show More Devices"),
        Rc::new(|device: &UserDevice| device_row(device).upcast()),
    );
    parts.group.add(&row);
    parts.devices.replace(Some(row));
}

fn device_row(device: &UserDevice) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(device_title(device)))
        .subtitle(glib::markup_escape_text(&device_subtitle(device)))
        .subtitle_selectable(true)
        .activatable(false)
        .build();
    if device.verified {
        // A screen reader skips the icon. The subtitle says the same.
        let mark = gtk::Image::builder()
            .icon_name("security-high-symbolic")
            .css_classes(["success"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        row.add_prefix(&mark);
    }
    row
}

pub(super) fn connect_verify(
    parts: &TrustParts,
    window: &adw::Window,
    client: &Client,
    user_id: &str,
) {
    let (weak, client, user_id) = (parts.downgrade(), client.clone(), user_id.to_owned());
    parts.verify.connect_clicked(weak!(window, move |_| {
        let Ok(id) = OwnedUserId::try_from(user_id.clone()) else {
            return;
        };
        let (weak, client, user_id) = (weak.clone(), client.clone(), user_id.clone());
        let asked = id.clone();
        let asking = client.clone();
        let parent = window.downgrade();
        crate::dialogs::verification::confirm_user_verification(
            &window,
            &asking,
            &asked,
            move || {
                if let Some(window) = parent.upgrade() {
                    start_verification(
                        &window,
                        weak.clone(),
                        client.clone(),
                        user_id.clone(),
                        id.clone(),
                    );
                }
            },
        );
    }));
}

fn start_verification(
    window: &adw::Window,
    weak: WeakParts,
    client: Client,
    user_id: String,
    id: OwnedUserId,
) {
    glib::spawn_future_local(weak!(window, async move {
        let start = client.clone();
        match crate::support::runtime::spawn_tokio_try(async move {
            crate::matrix::start_user_verification(start, id).await
        })
        .await
        {
            Ok((updates, control)) => {
                let dialog = crate::dialogs::verification::VerificationDialog::default();
                dialog.start(updates, control);
                dialog.connect_closed(move |_| {
                    if let Some(parts) = weak.upgrade() {
                        load(&parts, &client, &user_id);
                    }
                });
                dialog.present(Some(&window));
            }
            Err(error) => {
                // Without the toast, the user waits for a dialog that never opens.
                tracing::warn!(%error, "failed to start verification");
                crate::support::widgets::toast_near(
                    &window,
                    &gettextrs::gettext("Couldn't start verification"),
                );
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::user_trust::TrustState;

    fn parts() -> TrustParts {
        TrustParts::new(
            adw::PreferencesGroup::new(),
            adw::ActionRow::new(),
            gtk::Image::new(),
            gtk::Button::new(),
        )
    }

    fn device(id: &str, verified: bool) -> UserDevice {
        UserDevice {
            id: id.to_owned(),
            name: String::new(),
            verified,
            current: false,
        }
    }

    fn trust(state: TrustState, devices: Vec<UserDevice>) -> UserTrust {
        UserTrust { state, devices }
    }

    #[test]
    fn failed_read_drops_devices() {
        skip_without_gtk!();
        let parts = parts();
        show(
            &parts,
            &trust(TrustState::Unverified, vec![device("A", false)]),
        );
        assert!(parts.devices.borrow().is_some());
        clear_for_failure(&parts);
        assert!(parts.devices.borrow().is_none());
        assert!(!parts.row.is_visible());
    }

    #[test]
    fn verified_person_hides_button() {
        skip_without_gtk!();
        let parts = parts();
        parts.verify.set_visible(true);
        show(&parts, &trust(TrustState::Verified, Vec::new()));
        assert!(!parts.verify.is_visible());
        assert_eq!(parts.row.subtitle().as_deref(), Some("Verified"));
        assert!(parts.icon.has_css_class("success"));
        assert!(parts.group.is_visible());
    }

    #[test]
    fn button_and_icon_follow_state() {
        skip_without_gtk!();
        let parts = parts();
        show(&parts, &trust(TrustState::Unverified, Vec::new()));
        assert!(parts.verify.is_visible());
        show(&parts, &trust(TrustState::Verified, Vec::new()));
        assert!(parts.icon.has_css_class("success"));
        show(&parts, &trust(TrustState::NoIdentity, Vec::new()));
        assert!(!parts.verify.is_visible());
        assert!(!parts.icon.is_visible());
        assert!(!parts.icon.has_css_class("success"));
        show(&parts, &trust(TrustState::WasVerified, Vec::new()));
        assert!(parts.verify.is_visible());
        assert!(parts.icon.has_css_class("warning"));
    }

    #[test]
    fn new_read_replaces_devices_row() {
        skip_without_gtk!();
        let parts = parts();
        show(
            &parts,
            &trust(TrustState::Verified, vec![device("A", true)]),
        );
        let first = parts.devices.borrow().clone().expect("a Devices row");
        assert_eq!(first.subtitle().as_str(), "1 device · 1 verified");
        show(
            &parts,
            &trust(
                TrustState::Verified,
                vec![device("A", true), device("B", false)],
            ),
        );
        let second = parts.devices.borrow().clone().expect("a Devices row");
        assert_ne!(first, second);
        assert!(first.parent().is_none());
        assert_eq!(second.subtitle().as_str(), "2 devices · 1 verified");
        show(&parts, &trust(TrustState::Verified, Vec::new()));
        assert!(parts.devices.borrow().is_none());
        assert!(second.parent().is_none());
    }

    #[test]
    fn failed_read_leaves_retry_row() {
        skip_without_gtk!();
        let parts = parts();
        let context = glib::MainContext::new();
        let (_server, client) = context.block_on(crate::test_support::on_runtime(async move {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            (server, client)
        }));
        show_failure(&parts, &client, "@bob:localhost");
        assert!(parts.verify.is_visible());
        assert!(!parts.row.is_visible());
        assert!(parts.group.is_visible());
    }

    fn offline_client() -> (matrix_sdk::test_utils::mocks::MatrixMockServer, Client) {
        glib::MainContext::new().block_on(crate::test_support::on_runtime(async move {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            (server, client)
        }))
    }

    #[test]
    fn good_read_removes_failure_row() {
        skip_without_gtk!();
        let parts = parts();
        let (_server, client) = offline_client();
        show_failure(&parts, &client, "@bob:localhost");
        let row = parts.failure.upgrade().expect("a failure row");
        show(&parts, &trust(TrustState::Unverified, Vec::new()));
        assert!(row.parent().is_none());
        assert!(parts.failure.upgrade().is_none());
    }

    #[test]
    fn second_failure_replaces_row() {
        skip_without_gtk!();
        let parts = parts();
        let (_server, client) = offline_client();
        show_failure(&parts, &client, "@bob:localhost");
        let first = parts.failure.upgrade().expect("a failure row");
        show_failure(&parts, &client, "@bob:localhost");
        let second = parts.failure.upgrade().expect("a failure row");
        assert!(first.parent().is_none());
        assert!(second.parent().is_some());
    }
}
