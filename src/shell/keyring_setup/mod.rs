//! Keyring Steps dialog: the steps this host needs to get a keyring. Check Again probes it again.

mod probe;

pub(crate) use probe::running_package;

use std::cell::{Cell, RefCell};
use std::time::Duration;

// A probe that takes longer than this, such as on a bus whose daemon doesn't answer, is treated as
// finding nothing.
const PROBE_LIMIT: Duration = Duration::from_secs(12);

thread_local! {
    // The result of the last probe. True until a probe answers.
    static LAST_READY: Cell<bool> = const { Cell::new(true) };
    static OPEN: RefCell<glib::WeakRef<adw::Dialog>> = RefCell::default();
    // True while a dialog waits for its probe and a second request opens no second dialog.
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// Probes the host, within [`PROBE_LIMIT`], and stores the result for [`last_ready`].
pub(crate) async fn probe() -> Facts {
    if let Ok(facts) = glib::future_with_timeout(PROBE_LIMIT, probe::probe()).await {
        LAST_READY.set(keyring_setup::ready(facts));
        facts
    } else {
        // A probe that timed out tells nothing about the keyring and the notice keeps its state.
        tracing::warn!("keyring probe timed out");
        probe::fallback()
    }
}

/// Whether the last probe found a keyring Breve can use. It is true before any probe.
pub(crate) fn last_ready() -> bool {
    LAST_READY.get()
}

use adw::prelude::*;

use crate::domain::keyring_setup::{self, Facts};

pub(crate) fn present(parent: &impl IsA<gtk::Widget>) {
    if let Some(open) = OPEN.with_borrow(glib::WeakRef::upgrade) {
        open.present(Some(parent));
        return;
    }
    if PENDING.replace(true) {
        return;
    }
    let parent = parent.as_ref().downgrade();
    glib::spawn_future_local(async move {
        let facts = probe().await;
        PENDING.set(false);
        // The window that asked may have closed during the probe.
        if let Some(parent) = parent.upgrade().filter(crate::support::widgets::shown) {
            show(&parent, facts);
        }
    });
}

fn show(parent: &gtk::Widget, facts: Facts) {
    let form = crate::support::dialog::Form::new(
        &gettextrs::gettext("Keyring Steps"),
        &gettextrs::gettext("Your session is stored in the system keyring"),
        &gettextrs::gettext("_Check Again"),
    );
    form.cancel.set_label(&gettextrs::gettext("Cl_ose"));
    form.action.set_sensitive(true);
    form.set_body(&body(facts));
    let toolbar = form.toolbar.downgrade();
    form.action.connect_clicked(move |button| {
        button.set_sensitive(false);
        let (button, toolbar) = (button.downgrade(), toolbar.clone());
        glib::spawn_future_local(async move {
            let facts = probe().await;
            if let (Some(button), Some(toolbar)) = (button.upgrade(), toolbar.upgrade()) {
                toolbar.set_content(Some(&body(facts)));
                button.set_sensitive(true);
            }
        });
    });
    OPEN.with_borrow(|open| open.set(Some(&form.dialog)));
    form.dialog.present(Some(parent));
}

fn body(facts: Facts) -> gtk::Widget {
    let steps = keyring_setup::steps(facts);
    if steps.is_empty() {
        return adw::StatusPage::builder()
            .icon_name("checkbox-checked-symbolic")
            .title(gettextrs::gettext("Keyring Found"))
            .description(gettextrs::gettext("Sign in again or restart Breve."))
            .build()
            .upcast();
    }
    let page = adw::PreferencesPage::new();
    for (index, step) in steps.iter().enumerate() {
        let (title, text, copy) = keyring_setup::text(step, facts.distro);
        let group = adw::PreferencesGroup::builder()
            .title(format!(
                "{}. {}",
                index + 1,
                glib::markup_escape_text(&title)
            ))
            .description(glib::markup_escape_text(&text))
            .build();
        if let Some(copy) = copy {
            let row = adw::ActionRow::builder()
                .subtitle(copy)
                .use_markup(false)
                .subtitle_selectable(true)
                .css_classes(["property", "monospace"])
                .build();
            crate::support::widgets::add_copy_suffix(&row);
            group.add(&row);
        }
        page.add(&group);
    }
    page.upcast()
}

pub(crate) fn status_line(facts: Facts) -> String {
    if keyring_setup::ready(facts) {
        gettextrs::gettext("Found")
    } else {
        gettextrs::gettext("Not found")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::keyring_setup::{Distro, Package};

    fn groups(widget: &gtk::Widget) -> usize {
        let mut count = 0;
        let mut stack = vec![widget.clone()];
        while let Some(next) = stack.pop() {
            if next.is::<adw::PreferencesGroup>() {
                count += 1;
            }
            let mut child = next.first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                stack.push(widget);
            }
        }
        count
    }

    // Check Again held the toolbar that holds it.
    #[test]
    fn closed_form_releases_toolbar() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        show(window.upcast_ref(), Facts::default());
        let dialog = OPEN
            .with_borrow(glib::WeakRef::upgrade)
            .expect("the form is open");
        let toolbar = dialog.child().expect("the form has a toolbar");
        dialog.force_close();
        drop(dialog);
        window.destroy();
        crate::test_support::assert_dropped(toolbar);
    }

    #[test]
    fn body_groups_steps_reports_found() {
        skip_without_gtk!();
        let bare = Facts {
            wsl: true,
            package: Package::AppImage,
            distro: Distro::Apt,
            ..Facts::default()
        };
        let shown = body(bare);
        assert_eq!(groups(&shown), keyring_setup::steps(bare).len());
        let ready = Facts {
            bus: true,
            secret_service: true,
            ..bare
        };
        assert!(body(ready).is::<adw::StatusPage>());
        assert_eq!(status_line(ready), "Found");
        assert_eq!(status_line(bare), "Not found");
    }
}
