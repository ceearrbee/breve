//! Lists, opens, creates and deletes profiles, and picks the default. Entry point: [`present`].
//! Rules live in `crate::profile`.

use adw::prelude::*;

use crate::profile::store::{self, Entry, Roots};
use crate::profile::{launcher, Profile, ProfileName};
use crate::support::widgets::icon_button;

pub(crate) fn present(parent: Option<&gtk::Widget>) {
    let dialog = adw::Dialog::builder()
        .title(gettextrs::gettext("Profiles"))
        .content_width(crate::support::dialog::FORM_WIDTH)
        .build();
    crate::support::dialog::close_on_ctrl_w(&dialog);
    let toasts = adw::ToastOverlay::new();
    let page = adw::PreferencesPage::new();
    toasts.set_child(Some(&page));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&toasts));
    dialog.set_child(Some(&toolbar));

    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Profiles"))
        .description(gettextrs::gettext(
            "Each profile signs in to one account and keeps its own settings. You can open several profiles at the same time.",
        ))
        .build();
    let list = crate::support::widgets::boxed_list();
    group.add(&list);
    page.add(&group);
    page.add(&new_profile_group(&list, &toasts));
    fill(&list, &toasts);
    dialog.present(parent);
}

fn fill(list: &gtk::ListBox, toasts: &adw::ToastOverlay) {
    list.remove_all();
    let roots = Roots::live();
    let chosen = store::default_name(&roots);
    list.append(&profile_row(None, chosen.as_ref(), list, toasts));
    for entry in store::list(&roots) {
        list.append(&profile_row(Some(&entry), chosen.as_ref(), list, toasts));
    }
}

fn profile_row(
    entry: Option<&Entry>,
    chosen: Option<&ProfileName>,
    list: &gtk::ListBox,
    toasts: &adw::ToastOverlay,
) -> adw::ActionRow {
    let profile = entry.map_or_else(Profile::default, Entry::profile);
    let this = crate::profile::current().name() == profile.name();
    let default = chosen == profile.name();
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(if profile.is_default() {
            gettextrs::gettext("Main")
        } else {
            profile.label()
        })
        .subtitle(subtitle(&profile, this, default))
        .build();
    row.add_suffix(&default_button(profile.name(), default, list, toasts));
    if !this {
        let open = gtk::Button::builder()
            .label(gettextrs::gettext("Open"))
            .valign(gtk::Align::Center)
            .build();
        let shown = profile.clone();
        open.connect_clicked(weak!(toasts, move |_| open_watched(shown.clone(), &toasts)));
        row.add_suffix(&open);
    }
    if let Some(name) = profile.name().cloned() {
        row.add_suffix(&rename_button(&name, &profile.label(), this, list, toasts));
    }
    if let (Some(name), false) = (profile.name().cloned(), this) {
        let delete = icon_button("user-trash-symbolic", &gettextrs::gettext("Delete profile"));
        let label = profile.label();
        delete.connect_clicked(glib::clone!(
            #[weak]
            list,
            #[weak]
            toasts,
            move |button| ask_delete(button, &name, &label, &list, &toasts)
        ));
        row.add_suffix(&delete);
    }
    row
}

fn subtitle(profile: &Profile, this: bool, default: bool) -> String {
    let mut parts = Vec::new();
    if this {
        parts.push(gettextrs::gettext("This profile"));
    }
    if default {
        parts.push(gettextrs::gettext("Default"));
    }
    if let Some(name) = profile.name() {
        parts.push(name.to_string());
    }
    if profile.isolated() {
        parts.push(gettextrs::gettext("Separate GIF keys"));
    }
    parts.join(" · ")
}

fn new_profile_group(list: &gtk::ListBox, toasts: &adw::ToastOverlay) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("New Profile"))
        .build();
    let name = adw::EntryRow::builder()
        .title(gettextrs::gettext("Name"))
        .build();
    let isolated = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Separate GIF keys"))
        .subtitle(gettextrs::gettext(
            "Keep this profile's GIF keys apart from other profiles. You can't change this later.",
        ))
        .build();
    let create = gtk::Button::builder()
        .label(gettextrs::gettext("Make and Open"))
        .halign(gtk::Align::End)
        .margin_top(12)
        .sensitive(false)
        .css_classes(["suggested-action", "pill"])
        .build();
    name.connect_changed(weak!(create, move |name| create
        .set_sensitive(ProfileName::from_label(&name.text()).is_some())));
    create.connect_clicked(glib::clone!(
        #[weak]
        name,
        #[weak]
        isolated,
        #[weak]
        list,
        #[weak]
        toasts,
        move |_| {
            // A refused name stays in the field so the user can correct it.
            if make(&name.text(), isolated.is_active(), &list, &toasts) {
                name.set_text("");
            }
        }
    ));
    group.add(&name);
    group.add(&isolated);
    group.add(&create);
    group
}

// Creates the profile, installs its launcher and opens it. Returns whether it was created.
fn make(label: &str, isolated: bool, list: &gtk::ListBox, toasts: &adw::ToastOverlay) -> bool {
    let entry = match store::create(&Roots::live(), label, isolated) {
        Ok(entry) => entry,
        Err(error) => {
            tracing::warn!(%error, "failed to create profile");
            toast(toasts, &failure_words("create", &create_cause(&error)));
            return false;
        }
    };
    fill(list, toasts);
    let profile = entry.profile();
    let toasts = toasts.clone();
    glib::spawn_future_local(async move {
        // Install the launcher first. The new process then finds it and notifications show its
        // name. In a Flatpak this prompts the user.
        let shown = profile.clone();
        let installed =
            crate::support::runtime::spawn_tokio(async move { launcher::install(&shown).await })
                .await;
        if let Err(error) = installed {
            tracing::warn!(%error, "failed to add profile launcher");
            toast(
                &toasts,
                &gettextrs::gettext("The profile has no launcher in the application list."),
            );
        }
        open_watched(profile, &toasts);
    });
    true
}

// Starts `profile` and toasts the reason if it exits within its first few seconds.
fn open_watched(profile: Profile, toasts: &adw::ToastOverlay) {
    use crate::profile::OpenOutcome;
    let toasts = toasts.clone();
    glib::spawn_future_local(async move {
        let finished = crate::support::runtime::spawn_blocking_tokio(move || {
            launcher::spawn_and_watch(&profile, None)
        })
        .await
        .unwrap_or_else(|panicked| Err(std::io::Error::other(panicked)));
        let text = match finished.map(crate::profile::open_outcome) {
            Ok(OpenOutcome::Started) => return,
            Ok(OpenOutcome::NoProfile) => gettextrs::gettext("This profile no longer exists."),
            Ok(OpenOutcome::Busy) => gettextrs::gettext(
                "Couldn't open the profile because it's already in use or being deleted.",
            ),
            Ok(OpenOutcome::Failed) => gettextrs::gettext("The profile didn't open."),
            Err(error) => {
                tracing::warn!(%error, "failed to start profile");
                gettextrs::gettext("The profile didn't open.")
            }
        };
        toast(&toasts, &text);
    });
}

fn default_button(
    name: Option<&ProfileName>,
    default: bool,
    list: &gtk::ListBox,
    toasts: &adw::ToastOverlay,
) -> gtk::Button {
    let icon = if default {
        "starred-symbolic"
    } else {
        "non-starred-symbolic"
    };
    let button = icon_button(icon, &gettextrs::gettext("Make default"));
    button.set_sensitive(!default);
    let name = name.cloned();
    button.connect_clicked(glib::clone!(
        #[weak]
        list,
        #[weak]
        toasts,
        move |_| match store::set_default(&Roots::live(), name.as_ref()) {
            Ok(()) => fill(&list, &toasts),
            Err(error) => {
                tracing::warn!(%error, "failed to set default profile");
                toast(&toasts, &failure_words("default", &io_cause(error.kind())));
            }
        }
    ));
    button
}

fn rename_button(
    name: &ProfileName,
    label: &str,
    this: bool,
    list: &gtk::ListBox,
    toasts: &adw::ToastOverlay,
) -> gtk::Button {
    let button = icon_button(
        "document-edit-symbolic",
        &gettextrs::gettext("Rename profile"),
    );
    let (name, label) = (name.clone(), label.to_owned());
    button.connect_clicked(glib::clone!(
        #[weak]
        list,
        #[weak]
        toasts,
        move |button| ask_rename(button, &name, &label, this, &list, &toasts)
    ));
    button
}

// The folder name stays and the profile keeps its store and sign-in.
fn ask_rename(
    button: &gtk::Button,
    name: &ProfileName,
    label: &str,
    this: bool,
    list: &gtk::ListBox,
    toasts: &adw::ToastOverlay,
) {
    let dialog = adw::AlertDialog::new(Some(&gettextrs::gettext("Rename Profile")), None);
    let entry = adw::EntryRow::builder()
        .title(gettextrs::gettext("Name"))
        .text(label)
        .activates_default(true)
        .build();
    let fields = crate::support::widgets::boxed_list();
    fields.append(&entry);
    dialog.set_extra_child(Some(&fields));
    dialog.add_response("cancel", &gettextrs::gettext("_Cancel"));
    dialog.add_response("rename", &gettextrs::gettext("_Rename"));
    dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("rename"));
    dialog.set_close_response("cancel");
    let renamable = |text: &str| crate::profile::clean_label(text).is_some();
    dialog.set_response_enabled("rename", renamable(label));
    entry.connect_changed(weak!(dialog, move |entry| dialog
        .set_response_enabled("rename", renamable(&entry.text()))));
    let (name, list, toasts) = (name.clone(), list.clone(), toasts.clone());
    dialog.connect_response(Some("rename"), move |_, _| {
        rename(&name, &entry.text(), this, &list, &toasts);
    });
    crate::support::dialog::close_on_ctrl_w(&dialog);
    dialog.present(Some(button));
}

fn rename(
    name: &ProfileName,
    label: &str,
    this: bool,
    list: &gtk::ListBox,
    toasts: &adw::ToastOverlay,
) {
    match store::rename(&Roots::live(), name, label) {
        Ok(entry) => {
            launcher::rename(&entry.profile());
            if this {
                toast(
                    toasts,
                    &gettextrs::gettext("The window title shows the new name after a restart."),
                );
            }
        }
        Err(error) => {
            tracing::warn!(%error, "failed to rename profile");
            toast(toasts, &failure_words("rename", &rename_cause(&error)));
        }
    }
    fill(list, toasts);
}

fn ask_delete(
    button: &gtk::Button,
    name: &ProfileName,
    label: &str,
    list: &gtk::ListBox,
    toasts: &adw::ToastOverlay,
) {
    // No process runs this profile and the key backup check that sign-out does can't run. The
    // dialog body states the risk instead.
    let dialog = crate::support::widgets::alert(Some(&gettextrs::gettext("Delete Profile?")),
        Some(
            &gettextrs::gettext(
                "This signs out “{}” and deletes its settings and files on this device. The account and its messages stay on the homeserver. If this device has the only copy of your encryption keys, you won't be able to read your encrypted messages again. To back up the keys first, open the profile and go to Encryption.",
            )
            .replace("{}", label),
        ), &[("cancel", &gettextrs::gettext("_Cancel")), ("delete", &gettextrs::gettext("_Delete"))]);
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    let (name, list, toasts) = (name.clone(), list.clone(), toasts.clone());
    // Keep the row insensitive until the list is rebuilt. The user can't then start a second
    // Delete or an Open during the delete.
    let row = button.ancestor(adw::ActionRow::static_type());
    dialog.connect_response(Some("delete"), move |_, _| {
        if let Some(row) = &row {
            row.set_sensitive(false);
        }
        delete(&name, &list, &toasts);
    });
    dialog.present(Some(button));
}

fn delete(name: &ProfileName, list: &gtk::ListBox, toasts: &adw::ToastOverlay) {
    let deletion = match store::begin_delete(&Roots::live(), name) {
        Ok(deletion) => deletion,
        Err(store::DeleteError::Running) => {
            toast(toasts, &gettextrs::gettext("Close this profile first."));
            fill(list, toasts);
            return;
        }
        Err(error) => {
            tracing::warn!(%error, "failed to delete profile");
            toast(toasts, &failure_words("delete", &delete_cause(&error)));
            fill(list, toasts);
            return;
        }
    };
    toast(toasts, &gettextrs::gettext("Signing out of the profile…"));
    let (list, toasts) = (list.clone(), toasts.clone());
    glib::spawn_future_local(async move {
        // Sign out first, while the lock is held, to remove the device from the account's device
        // list.
        let name = deletion.name().clone();
        let signed = crate::support::runtime::spawn_tokio_try(async move {
            crate::matrix::sign_out_profile(&name)
                .await
                .map_err(|error| error.to_string())
        })
        .await;
        match signed {
            Ok(signed) => {
                let other_home = crate::matrix::retains_keyring(&signed);
                finish_delete(deletion, other_home, &list, &toasts).await;
            }
            Err(error) => {
                tracing::warn!(%error, "failed to sign out profile session");
                ask_delete_anyway(deletion, &list, &toasts);
            }
        }
    });
}

// Sign-out failed (for example, offline). Asks before deleting a profile whose session would
// stay in the device list. The lock is held until the user answers.
fn ask_delete_anyway(deletion: store::Deletion, list: &gtk::ListBox, toasts: &adw::ToastOverlay) {
    let dialog = crate::support::widgets::alert(Some(&gettextrs::gettext("Delete Without Sign-Out?")),
        Some(&gettextrs::gettext(
            "This profile's session didn't sign out. If you delete the profile now, the session stays in your account's device list. Sign it out from another device.",
        )), &[("cancel", &gettextrs::gettext("_Cancel")), ("delete", &gettextrs::gettext("_Delete Anyway"))]);
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    let held = std::rc::Rc::new(std::cell::RefCell::new(Some(deletion)));
    dialog.connect_response(
        None,
        glib::clone!(
            #[weak]
            list,
            #[weak]
            toasts,
            move |_, response| {
                // Every answer releases the lock. Cancel drops it here.
                let Some(deletion) = held.borrow_mut().take() else {
                    return;
                };
                if response == "delete" {
                    glib::spawn_future_local(async move {
                        finish_delete(deletion, false, &list, &toasts).await;
                    });
                } else {
                    drop(deletion);
                    fill(&list, &toasts);
                }
            }
        ),
    );
    dialog.present(Some(list));
}

async fn finish_delete(
    deletion: store::Deletion,
    other_home: bool,
    list: &gtk::ListBox,
    toasts: &adw::ToastOverlay,
) {
    // Hold the lock through every step. The profile then can't start and write a keyring item
    // that the delete removes.
    let outcome = crate::support::runtime::spawn_tokio(async move {
        let mut deletion = deletion;
        // Move the directories aside first. If that fails, nothing has changed.
        if let Err(error) = deletion.retire() {
            return (Err(error), Ok(()));
        }
        let profile = Profile::named(deletion.name().clone(), false, None);
        // Another home of this user uses the keyring items, so keep them.
        let keys = if other_home {
            Ok(())
        } else {
            crate::profile::keyring::forget_profile(deletion.name())
                .await
                .map_err(|error| error.to_string())
        };
        let launcher = launcher::remove(&profile)
            .await
            .map_err(|error| error.to_string());
        // An SDK store can be gigabytes in size and removing it blocks. Run it on a blocking
        // thread.
        let dirs = tokio::task::spawn_blocking(move || deletion.finish())
            .await
            .map_err(|error| store::DeleteError::Io(crate::support::runtime::join_failure(&error)))
            .and_then(std::convert::identity);
        (dirs, keys.and(launcher))
    })
    .await
    .unwrap_or_else(|panicked| {
        (
            Err(store::DeleteError::Io(std::io::Error::other(panicked))),
            Ok(()),
        )
    });
    fill(list, toasts);
    match outcome {
        (Ok(()), Ok(())) if other_home => toast(
            toasts,
            &gettextrs::gettext(
                "Profile deleted. Another copy on this computer uses its session, so the session stays active.",
            ),
        ),
        (Ok(()), Ok(())) => toast(toasts, &gettextrs::gettext("The profile was deleted.")),
        (Err(error), _) => {
            tracing::warn!(%error, "failed to delete profile files");
            toast(toasts, &failure_words("delete", &delete_cause(&error)));
        }
        (Ok(()), Err(error)) => {
            tracing::warn!(%error, "part of profile not deleted");
            toast(
                toasts,
                &gettextrs::gettext(
                    "The profile was deleted, but its keyring items or launcher are still there.",
                ),
            );
        }
    }
}

fn toast(toasts: &adw::ToastOverlay, text: &str) {
    toasts.add_toast(crate::support::widgets::plain_toast(text));
}

fn failure_words(what: &str, cause: &str) -> String {
    let lead = match what {
        "create" => gettextrs::gettext("Couldn't create the profile."),
        "rename" => gettextrs::gettext("Couldn't rename the profile."),
        "default" => gettextrs::gettext("Couldn't make the profile the default."),
        _ => gettextrs::gettext("Couldn't delete the profile."),
    };
    format!("{lead} {cause}")
}

fn io_cause(kind: std::io::ErrorKind) -> String {
    use std::io::ErrorKind;
    match kind {
        ErrorKind::PermissionDenied => {
            gettextrs::gettext("Missing permission to change the profile folders.")
        }
        ErrorKind::StorageFull => gettextrs::gettext("The disk is full."),
        ErrorKind::ReadOnlyFilesystem => gettextrs::gettext("The disk is read-only."),
        ErrorKind::AlreadyExists => {
            gettextrs::gettext("A profile folder with that name exists. Try another name.")
        }
        _ => gettextrs::gettext("The log has the details."),
    }
}

fn create_cause(error: &store::CreateError) -> String {
    match error {
        store::CreateError::NoName => {
            gettextrs::gettext("The name needs at least one letter or digit.")
        }
        store::CreateError::Link => gettextrs::gettext("A profile folder is a link."),
        store::CreateError::Io(error) => io_cause(error.kind()),
    }
}

fn delete_cause(error: &store::DeleteError) -> String {
    match error {
        store::DeleteError::Running => gettextrs::gettext("Close this profile first."),
        store::DeleteError::Link => gettextrs::gettext("A profile folder is a link."),
        store::DeleteError::Io(error) => io_cause(error.kind()),
    }
}

fn rename_cause(error: &store::RenameError) -> String {
    match error {
        store::RenameError::NoName => gettextrs::gettext("The name can't be empty."),
        store::RenameError::Missing => gettextrs::gettext("The profile was deleted."),
        store::RenameError::Link => gettextrs::gettext("A profile folder is a link."),
        store::RenameError::Io(error) => io_cause(error.kind()),
    }
}

#[cfg(test)]
mod cause_tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn chosen_profile_is_marked_default() {
        let main = Profile::default();
        assert!(subtitle(&main, false, true).contains("Default"));
        assert!(!subtitle(&main, true, false).contains("Default"));
        let full = failure_words("default", &io_cause(ErrorKind::ReadOnlyFilesystem));
        assert!(
            full.contains("default") && full.contains("read-only"),
            "{full}"
        );
    }

    #[test]
    fn create_errors_map_to_causes() {
        let none = create_cause(&store::CreateError::NoName);
        assert!(none.contains("name"), "{none}");
        let denied = create_cause(&store::CreateError::Io(Error::from(
            ErrorKind::PermissionDenied,
        )));
        assert!(denied.contains("permission"), "{denied}");
        let full = create_cause(&store::CreateError::Io(Error::from(ErrorKind::StorageFull)));
        assert_eq!(full, "The disk is full.");
    }

    #[test]
    fn delete_errors_state_reason() {
        let open = delete_cause(&store::DeleteError::Running);
        assert_eq!(open, "Close this profile first.");
        let read_only = delete_cause(&store::DeleteError::Io(Error::from(
            ErrorKind::ReadOnlyFilesystem,
        )));
        assert_eq!(read_only, "The disk is read-only.");
    }

    #[test]
    fn toast_joins_failure_and_cause() {
        assert_eq!(
            failure_words("create", "The disk is full."),
            "Couldn't create the profile. The disk is full."
        );
        assert!(failure_words("delete", "x").starts_with("Couldn't delete the profile. "));
        assert!(failure_words("rename", "x").starts_with("Couldn't rename the profile. "));
    }

    #[test]
    fn rename_errors_use_plain_words() {
        let empty = rename_cause(&store::RenameError::NoName);
        assert_eq!(empty, "The name can't be empty.");
        let gone = rename_cause(&store::RenameError::Missing);
        assert!(gone.contains("deleted"), "{gone}");
        let full = rename_cause(&store::RenameError::Io(Error::from(ErrorKind::StorageFull)));
        assert_eq!(full, "The disk is full.");
    }
}
