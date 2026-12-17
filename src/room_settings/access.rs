//! Access page of Room Settings. Without power to write, rows show as text. Every write reloads
//! the page.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::api::client::room::Visibility;

use super::head::Load;
use super::{RoomObject, RoomSettingsWindow};
use crate::domain::join_rule::JoinKind;
use crate::domain::widen::Widening;
use crate::matrix::{Access, HISTORY_OFFERED};

pub(super) fn can_change_any(
    access: &Access,
    addresses: &crate::matrix::RoomAliases,
    acl: &crate::matrix::ServerAcl,
) -> bool {
    access.can_join_rule
        || access.can_history
        || access.can_guests
        || (access.can_encrypt && access.encrypted == Some(false))
        || access.can_publish
        || access.can_upgrade
        || addresses.can_edit
        || acl.can_edit
}

impl RoomSettingsWindow {
    pub(super) fn load_access(&self) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        // The spinner shows on the first load only, as a reload after a write keeps the rows.
        if self.imp().access_built.borrow().is_empty() {
            self.set_access_load(&Load::Pending, false);
        }
        let stamp = self.imp().access_load.bump();
        crate::support::widgets::on_tokio(
            self,
            async move {
                (
                    crate::matrix::room_access(&room).await,
                    crate::matrix::room_aliases(&room).await,
                    crate::matrix::server_acl(&room).await,
                )
            },
            move |window, loaded| {
                if !window.imp().access_load.is_current(stamp) {
                    return;
                }
                let (access, addresses, acl) = match loaded {
                    Ok(loaded) => loaded,
                    Err(panicked) => {
                        window.set_access_load(&Load::Failed(panicked.to_string()), false);
                        return;
                    }
                };
                if let Some(room) = window.imp_room() {
                    let types = super::head::access_types(access.encrypted);
                    window.load_required(&room, types, |imp| imp.access_head.get());
                }
                window.build_access_page(&access, &addresses, &acl);
            },
        );
    }

    pub(super) fn imp_room(&self) -> Option<matrix_sdk::Room> {
        self.imp().room.borrow().as_ref().and_then(RoomObject::room)
    }

    fn build_access_page(
        &self,
        access: &Access,
        addresses: &crate::matrix::RoomAliases,
        acl: &crate::matrix::ServerAcl,
    ) {
        self.set_access_busy(self.imp().access_writes.get() > 0);
        let page = self.imp().access_page.get();
        // Taken out of the cell: a removed row moves the focus, which can start another load.
        let mut built = self.imp().access_built.take();
        // Last section first, as each goes before the next. The moderation groups share the page.
        let moderation = || self.imp().moderation_groups.borrow().first().cloned();
        let servers = built
            .servers
            .show(&page, acl, moderation, || vec![self.servers_group(acl)]);
        let names = built.addresses.show(
            &page,
            addresses,
            || servers,
            || vec![self.aliases_group(addresses)],
        );
        built.access.show(
            &page,
            access,
            || names,
            || {
                let mut groups = vec![self.join_group(access)];
                groups.extend(self.join_spaces_group(access));
                groups.extend([self.history_group(access), self.encryption_group(access)]);
                groups
            },
        );
        self.imp().access_built.replace(built);
        self.restore_access_focus();
        self.set_access_load(&Load::Done, can_change_any(access, addresses, acl));
    }

    // The store always answers, so Access has no Try Again button.
    fn set_access_load(&self, load: &Load, can_change: bool) {
        if let Some(head) = self.imp().access_head.get() {
            head.set(load, can_change, || {});
        }
    }

    fn join_group(&self, access: &Access) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Who can join"))
            .build();
        let labels: Vec<String> = access.offered.iter().map(|c| join_label(*c)).collect();
        let current = access
            .offered
            .iter()
            .position(|choice| *choice == access.join)
            .unwrap_or(0);
        let join = add_choice(
            &group,
            &gettextrs::gettext("Join"),
            &labels,
            current,
            access.can_join_rule,
        );
        if let Some(join) = join {
            let (offered, spaces, now) =
                (access.offered.clone(), access.spaces.clone(), access.join);
            join.connect_selected_notify(weak!(self as window, move |row| {
                let Some(choice) = offered.get(row.selected() as usize).copied() else {
                    return;
                };
                window.choose_join(now, choice, &spaces);
            }));
        }

        let guests = add_switch(
            &group,
            &gettextrs::gettext("Allow guests"),
            &gettextrs::gettext("Guest accounts on the homeserver can read and join"),
            access.guests,
            access.can_guests,
        );
        if let Some(guests) = guests {
            guests.connect_active_notify(weak!(self as window, move |row| {
                let allowed = row.is_active();
                window.write_widening(Widening::of_guests(allowed), move |room| async move {
                    crate::matrix::set_guest_access(&room, allowed).await
                });
            }));
        }

        if let Some(published) = access.published {
            let listed = add_switch(
                &group,
                &gettextrs::gettext("List in the room directory"),
                &gettextrs::gettext("People can find this room in your homeserver's directory"),
                published,
                access.can_publish,
            );
            let Some(listed) = listed else {
                return group;
            };
            listed.connect_active_notify(weak!(self as window, move |row| {
                let visibility = if row.is_active() {
                    Visibility::Public
                } else {
                    Visibility::Private
                };
                let widening = Widening::of_directory(&visibility);
                window.write_widening(widening, move |room| async move {
                    crate::matrix::set_directory_visibility(&room, visibility).await
                });
            }));
        }
        group
    }

    fn history_group(&self, access: &Access) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Who can read history"))
            .description(gettextrs::gettext(
                "A change affects only messages sent after it",
            ))
            .build();
        let labels = [
            gettextrs::gettext("Members, since they joined"),
            gettextrs::gettext("Members, since they were invited"),
            gettextrs::gettext("Members, the whole history"),
            gettextrs::gettext("Anyone"),
        ];
        let selected = usize::try_from(crate::matrix::history_index(&access.history)).unwrap_or(0);
        // Warn that the SDK shares keys for earlier messages with an invited user.
        let note = crate::domain::history_share::invite_note(&access.history, access.encrypted);
        let Some(history) = add_choice(
            &group,
            &gettextrs::gettext("Readers"),
            &labels,
            selected,
            access.can_history,
        ) else {
            return group;
        };
        if let Some(note) = note {
            history.set_subtitle(&glib::markup_escape_text(&note));
        }
        history.connect_selected_notify(weak!(self as window, move |row| {
            let Some(visibility) = HISTORY_OFFERED.get(row.selected() as usize).cloned() else {
                return;
            };
            let widening = Widening::of_history(&visibility);
            window.write_widening(widening, move |room| async move {
                crate::matrix::set_history_visibility(&room, visibility).await
            });
        }));
        group
    }

    fn encryption_group(&self, access: &Access) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Security"))
            .build();
        // Hidden when the encryption state is unknown. Always shown for an encrypted room, as
        // encryption can't be turned off.
        if access.encrypted.is_some() {
            let encrypt = add_switch(
                &group,
                &gettextrs::gettext("Encrypt messages"),
                &gettextrs::gettext("Encryption can't be turned off once it's on"),
                access.encrypted == Some(true),
                access.can_encrypt && access.encrypted == Some(false),
            );
            if let Some(encrypt) = encrypt {
                encrypt.connect_active_notify(weak!(self as window, move |row| {
                    if row.is_active() {
                        window.confirm_encryption(row);
                    }
                }));
            }
        }

        let version = adw::ActionRow::builder()
            .title(gettextrs::gettext("Room version"))
            .subtitle(glib::markup_escape_text(
                access.version.as_deref().unwrap_or_default(),
            ))
            .build();
        version.add_css_class("property");
        // Hidden when the create event didn't load.
        version.set_visible(access.version.is_some());
        let recommended = access.recommended.as_deref();
        if access.can_upgrade
            && crate::matrix::upgrade_offered(access.version.as_deref(), recommended)
        {
            let target = recommended.unwrap_or_default().to_owned();
            let button = gtk::Button::builder()
                .label(gettextrs::gettext("Upgrade to {version}…").replace("{version}", &target))
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            button.connect_clicked(weak!(self as window, move |_| window
                .confirm_upgrade(target.clone())));
            version.add_suffix(&button);
        }
        group.add(&version);
        group
    }

    fn confirm_encryption(&self, row: &adw::SwitchRow) {
        let dialog = crate::support::widgets::alert(
            Some(&gettextrs::gettext("Encrypt This Room?")),
            Some(&gettextrs::gettext(
                "Encryption can't be turned off once it's on.",
            )),
            &[
                ("cancel", &gettextrs::gettext("Cancel")),
                ("encrypt", &gettextrs::gettext("Encrypt")),
            ],
        );
        dialog.set_response_appearance("encrypt", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("cancel"));
        dialog.connect_response(
            None,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[weak]
                row,
                move |_, response| {
                    if response == "encrypt" {
                        window.write_access(|room| async move {
                            crate::matrix::enable_room_encryption(&room).await
                        });
                    } else {
                        row.set_active(false);
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    fn confirm_upgrade(&self, version: String) {
        crate::support::widgets::confirm(self, &gettextrs::gettext("Upgrade This Room?"), &gettextrs::gettext(
                "The homeserver creates a new room and closes this one. Members see a link to the new room and must join it themselves. You can't undo an upgrade.",
            ), &gettextrs::gettext("Upgrade"), weak!(self as window, move || {
                        let version = version.clone();
                        window.write_access(move |room| async move {
                            crate::matrix::upgrade_room_version(&room, &version).await
                        });
                    }));
    }

    /// The page is disabled until the answer arrives, which keeps a second edit from starting on a
    /// page that the first edit is changing.
    pub(super) fn write_access<F, Fut>(&self, op: F)
    where
        F: FnOnce(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), crate::matrix::RoomSettingsError>>
            + Send
            + 'static,
    {
        self.note_access_focus();
        let ended = |window: &Self, _: &matrix_sdk::Room, worked: bool| {
            if !worked {
                window.imp().access_built.borrow_mut().access.forget();
            }
            let writes = &window.imp().access_writes;
            writes.set(writes.get().saturating_sub(1));
            window.load_access();
        };
        if self.write_room(op, ended) {
            let writes = &self.imp().access_writes;
            writes.set(writes.get() + 1);
            self.set_access_busy(true);
        }
    }

    /// Asks first when `widening` lets more users in, like the slash commands. Cancelling reloads
    /// the page, which restores the row.
    pub(super) fn write_widening<F, Fut>(&self, widening: Option<Widening>, op: F)
    where
        F: FnOnce(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), crate::matrix::RoomSettingsError>>
            + Send
            + 'static,
    {
        let Some(widening) = widening else {
            self.write_access(op);
            return;
        };
        self.note_access_focus();
        let words = crate::domain::widen::words(widening);
        let op = std::cell::Cell::new(Some(op));
        let dialog = crate::support::widgets::confirm_dialog(
            &words.heading,
            &words.body,
            &words.verb,
            adw::ResponseAppearance::Destructive,
            weak!(self as window, move || {
                if let Some(op) = op.take() {
                    window.write_access(op);
                }
            }),
        );
        dialog.connect_response(
            Some("cancel"),
            weak!(self as window, move |_, _| {
                // The page stays disabled until the reload restores the row.
                window.restore_access_rows();
            }),
        );
        dialog.present(Some(self));
    }

    pub(super) fn set_access_busy(&self, busy: bool) {
        self.imp().access_page.set_sensitive(!busy);
    }

    /// Runs `op` on the room, then `after` with whether `op` worked, if the window is still open.
    /// Returns `false` when there is no room to write to.
    pub(super) fn write_room<F, Fut>(
        &self,
        op: F,
        after: impl FnOnce(&Self, &matrix_sdk::Room, bool) + 'static,
    ) -> bool
    where
        F: FnOnce(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), crate::matrix::RoomSettingsError>>
            + Send
            + 'static,
    {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return false;
        };
        // The write outlives the window, but a refusal still shows in the focused window.
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(op(room.clone())),
            move |window, result| {
                let worked = result.is_ok();
                if let Err(error) = result {
                    crate::moderation::report_failure(
                        window,
                        &gettextrs::gettext("Breve can't change this room setting."),
                        &error.to_string(),
                    );
                }
                after(window, &room, worked);
            },
            |result| {
                if let Some(notice) = gone_notice(&result) {
                    crate::support::toast::toast_in_active_window(&notice);
                }
            },
        );
        true
    }
}

fn gone_notice(result: &Result<(), crate::matrix::RoomSettingsError>) -> Option<String> {
    let error = result.as_ref().err()?;
    tracing::warn!(%error, "room setting refused after its window closed");
    Some(format!(
        "{} {}",
        gettextrs::gettext("Breve can't change this room setting."),
        crate::domain::error_text::reason(&error.to_string())
    ))
}

fn join_label(choice: JoinKind) -> String {
    match choice {
        JoinKind::Invite => gettextrs::gettext("Only invited people"),
        JoinKind::Knock => gettextrs::gettext("People who ask, once a member approves"),
        JoinKind::Public => gettextrs::gettext("Anyone"),
        JoinKind::Space => gettextrs::gettext("Members of a space"),
        JoinKind::KnockOrSpace => gettextrs::gettext("Space members, or ask to join"),
    }
}

// Returns `None` when `can` is false and the value shows as text instead.
fn add_switch(
    group: &adw::PreferencesGroup,
    title: &str,
    subtitle: &str,
    active: bool,
    can: bool,
) -> Option<adw::SwitchRow> {
    if !can {
        let value = if active {
            gettextrs::gettext("On")
        } else {
            gettextrs::gettext("Off")
        };
        group.add(&text_row(title, &value));
        return None;
    }
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .active(active)
        .build();
    group.add(&row);
    Some(row)
}

fn add_choice(
    group: &adw::PreferencesGroup,
    title: &str,
    labels: &[String],
    selected: usize,
    can: bool,
) -> Option<adw::ComboRow> {
    if !can {
        let value = labels.get(selected).cloned().unwrap_or_default();
        group.add(&text_row(title, &value));
        return None;
    }
    let words: Vec<&str> = labels.iter().map(String::as_str).collect();
    let row = adw::ComboRow::builder()
        .title(title)
        .model(&gtk::StringList::new(&words))
        .selected(u32::try_from(selected).unwrap_or(0))
        .build();
    group.add(&row);
    Some(row)
}

pub(super) fn text_row(title: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(value)
        .use_markup(false)
        .build();
    row.add_css_class("property");
    row
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;

    use super::*;
    use crate::matrix::{RoomAliases, ServerAcl};

    #[test]
    fn unchanged_groups_survive_reload() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let groups = |window: &RoomSettingsWindow| {
            let page = window.imp().access_page.get();
            (0..).map_while(|at| page.group(at)).collect::<Vec<_>>()
        };
        window.build_access_page(&open_access(), &addresses(true), &acl(true));
        let before = groups(&window);
        window.build_access_page(&open_access(), &addresses(true), &acl(true));
        assert_eq!(groups(&window), before, "nothing changed");

        let guests = Access {
            guests: true,
            ..open_access()
        };
        window.build_access_page(&guests, &addresses(true), &acl(true));
        let after = groups(&window);
        assert_eq!(after.len(), before.len());
        // The page's head is first, then join, history and encryption.
        assert_eq!(after[0], before[0]);
        assert_eq!(after[4..], before[4..], "addresses and servers stay");
        assert!(after[1..4].iter().all(|group| !before.contains(group)));

        window.restore_access_rows();
        window.build_access_page(&guests, &addresses(true), &acl(true));
        let restored = groups(&window);
        assert_eq!(restored.len(), before.len());
        assert!(restored[1..4].iter().all(|group| !after.contains(group)));
        assert_eq!(restored[4..], after[4..], "cancel keeps other rows");
    }

    #[test]
    fn refusal_after_close_has_message() {
        let refused = gone_notice(&Err(crate::matrix::RoomSettingsError::Mime));
        assert!(refused
            .expect("words")
            .starts_with("Breve can't change this room setting."));
        assert!(gone_notice(&Ok(())).is_none());
    }

    fn open_access() -> Access {
        Access {
            join: JoinKind::Invite,
            offered: vec![JoinKind::Invite, JoinKind::Knock, JoinKind::Public],
            spaces: Vec::new(),
            history: HistoryVisibility::Shared,
            published: None,
            guests: false,
            encrypted: None,
            version: None,
            recommended: None,
            can_join_rule: true,
            can_history: true,
            can_guests: true,
            can_encrypt: true,
            can_publish: true,
            can_upgrade: true,
        }
    }

    fn closed_access() -> Access {
        Access {
            encrypted: Some(true),
            can_join_rule: false,
            can_history: false,
            can_guests: false,
            can_publish: false,
            can_upgrade: false,
            ..open_access()
        }
    }

    fn addresses(can_edit: bool) -> RoomAliases {
        RoomAliases {
            main: None,
            others: Vec::new(),
            can_edit,
        }
    }

    fn acl(can_edit: bool) -> ServerAcl {
        ServerAcl {
            allow: vec!["*".to_owned()],
            deny: Vec::new(),
            ip_literals: true,
            present: false,
            known: true,
            can_edit,
        }
    }

    #[test]
    fn no_power_page_read_only() {
        assert!(!can_change_any(
            &closed_access(),
            &addresses(false),
            &acl(false)
        ));
        assert!(can_change_any(
            &closed_access(),
            &addresses(true),
            &acl(false)
        ));
        assert!(can_change_any(
            &closed_access(),
            &addresses(false),
            &acl(true)
        ));
        let unencrypted = Access {
            encrypted: Some(false),
            ..closed_access()
        };
        assert!(can_change_any(&unencrypted, &addresses(false), &acl(false)));
        assert!(can_change_any(
            &open_access(),
            &addresses(false),
            &acl(false)
        ));
    }

    #[test]
    fn closed_choice_is_text() {
        skip_without_gtk!();
        let group = adw::PreferencesGroup::new();
        let labels = ["One".to_owned(), "Two".to_owned()];
        assert!(add_choice(&group, "Join", &labels, 1, false).is_none());
        assert!(add_switch(&group, "Guests", "", true, false).is_none());
        assert!(add_choice(&group, "Join", &labels, 1, true).is_some());
        assert!(
            add_choice(&group, "Join", &labels, 9, false).is_none(),
            "missing label gives None"
        );
    }

    #[test]
    fn access_page_starts_with_spinner() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let head = window.imp().access_head.get().expect("a head");
        assert!(head.is_shown());
        window.build_access_page(&open_access(), &addresses(true), &acl(true));
        assert!(!head.is_shown(), "editable page: no line");
        window.build_access_page(&closed_access(), &addresses(false), &acl(false));
        assert!(head.is_shown(), "read-only page: line");
    }

    fn shows_row(group: &adw::PreferencesGroup, title: &str) -> bool {
        fn walk(widget: &gtk::Widget, title: &str) -> bool {
            if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>() {
                if row.title() == title {
                    return row.is_visible();
                }
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                if walk(&next, title) {
                    return true;
                }
                child = next.next_sibling();
            }
            false
        }
        walk(group.upcast_ref(), title)
    }

    #[test]
    fn unknown_version_hides_row() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let unknown = window.encryption_group(&open_access());
        assert!(!shows_row(&unknown, "Room version"));
        let known = Access {
            version: Some("10".to_owned()),
            ..open_access()
        };
        assert!(shows_row(&window.encryption_group(&known), "Room version"));
    }

    #[test]
    fn page_disabled_during_write() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.set_access_busy(true);
        assert!(!window.imp().access_page.is_sensitive());
        let access = Access {
            join: JoinKind::Invite,
            offered: vec![JoinKind::Invite, JoinKind::Knock, JoinKind::Public],
            spaces: Vec::new(),
            history: HistoryVisibility::Shared,
            published: None,
            guests: false,
            encrypted: None,
            version: None,
            recommended: None,
            can_join_rule: true,
            can_history: true,
            can_guests: true,
            can_encrypt: true,
            can_publish: true,
            can_upgrade: true,
        };
        let addresses = RoomAliases {
            main: None,
            others: Vec::new(),
            can_edit: true,
        };
        let acl = ServerAcl {
            allow: vec!["*".to_owned()],
            deny: Vec::new(),
            ip_literals: true,
            present: false,
            known: true,
            can_edit: true,
        };
        window.build_access_page(&access, &addresses, &acl);
        assert!(window.imp().access_page.is_sensitive());

        // A reload that lands while a write runs keeps the page disabled.
        window.imp().access_writes.set(1);
        window.build_access_page(&access, &addresses, &acl);
        assert!(!window.imp().access_page.is_sensitive());
    }
}
