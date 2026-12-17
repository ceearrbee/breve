//! Servers group of the Access page, with the server ACL editable where power levels allow a write.
//! Each write reloads the page.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::acl_edit::{self, AclEdit, AclWriteError, Side};
use super::RoomSettingsWindow;
use crate::matrix::{AclRefusal, ServerAcl};

const SUBTITLE_PATTERNS: usize = 5;

impl RoomSettingsWindow {
    pub(super) fn servers_group(&self, acl: &ServerAcl) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Servers"))
            .description(gettextrs::gettext(
                "Homeservers allowed in this room. Blocked servers can't send messages or join.",
            ))
            .build();
        if !acl.known {
            group.add(
                &adw::ActionRow::builder()
                    .title(gettextrs::gettext(
                        "Breve couldn't get the list of servers, so you can't change it now",
                    ))
                    .build(),
            );
            return group;
        }
        if !acl.present {
            group.add(
                &adw::ActionRow::builder()
                    .title(gettextrs::gettext(
                        "No server restrictions are set, so all homeservers can join",
                    ))
                    .build(),
            );
        }
        let lists = [
            (
                Side::Allow,
                gettextrs::gettext("Allowed"),
                gettextrs::gettext("Allow a server, such as matrix.org or *.example.org"),
            ),
            (
                Side::Deny,
                gettextrs::gettext("Refused"),
                gettextrs::gettext("Block a server, such as example.org or *.example.org"),
            ),
        ];
        for (side, heading, prompt) in lists {
            group.add(&self.server_list(acl, side, &heading, &prompt));
        }
        let title = gettextrs::gettext("Servers using IP addresses");
        if !acl.can_edit {
            let value = if acl.ip_literals {
                gettextrs::gettext("Allowed")
            } else {
                gettextrs::gettext("Not allowed")
            };
            group.add(&super::access::text_row(&title, &value));
            return group;
        }
        let ip = adw::SwitchRow::builder()
            .title(title)
            .subtitle(gettextrs::gettext(
                "Allow servers that have an IP address and no name",
            ))
            .active(acl.ip_literals)
            .build();
        ip.connect_active_notify(weak!(self as window, move |row| window
            .write_acl(AclEdit::IpLiterals(row.is_active()))));
        group.add(&ip);
        group
    }

    fn server_list(
        &self,
        acl: &ServerAcl,
        side: Side,
        heading: &str,
        prompt: &str,
    ) -> adw::ExpanderRow {
        // The patterns come from room state and aren't markup.
        let patterns = side.patterns(acl);
        let expander = adw::ExpanderRow::builder()
            .title(heading)
            .subtitle(subtitle_of(patterns))
            .subtitle_lines(2)
            .use_markup(false)
            .build();
        // The entry comes first, and the rows after it load one page at a time.
        if acl.can_edit {
            let add = adw::EntryRow::builder()
                .title(prompt)
                .show_apply_button(true)
                .build();
            add.connect_apply(weak!(self as window, move |row| {
                let pattern = row.text().trim().to_owned();
                if !pattern.is_empty() {
                    window.write_acl(AclEdit::Add(side, pattern));
                }
            }));
            expander.add_row(&add);
        }
        let (window, can_edit) = (self.downgrade(), acl.can_edit);
        crate::support::paged::append_paged(
            &expander,
            Rc::new(patterns.to_vec()),
            &gettextrs::gettext("Show More Servers"),
            Rc::new(move |pattern: &String| {
                let (row, button) = removable_row(pattern, can_edit);
                if let Some(button) = button {
                    let (window, pattern) = (window.clone(), pattern.clone());
                    button.connect_clicked(move |_| {
                        if let Some(window) = window.upgrade() {
                            window.write_acl(AclEdit::Remove(side, pattern.clone()));
                        }
                    });
                }
                row.upcast()
            }),
        );
        expander
    }

    // Reads the list from the homeserver first, to keep changes newer than the page.
    fn write_acl(&self, edit: AclEdit) {
        let Some(room) = self.imp_room() else { return };
        self.note_access_focus();
        self.set_access_busy(true);
        // The write outlives the window, but a refusal still shows in the focused window.
        crate::support::widgets::after_request(
            self,
            crate::support::runtime::spawn_tokio_try(
                async move { acl_edit::write(&room, &edit).await },
            ),
            |window, result| {
                // Built again after every write, which also clears the entry of a name already there.
                window.imp().access_built.borrow_mut().servers.forget();
                match result {
                    Ok(()) => {}
                    Err(AclWriteError::Refused(refusal)) => crate::moderation::report_refusal(
                        window,
                        &gettextrs::gettext("Breve won't send this change."),
                        &refusal_words(&refusal),
                    ),
                    Err(AclWriteError::Unreadable) => crate::moderation::report_refusal(
                        window,
                        &gettextrs::gettext("Breve won't send this change."),
                        &gettextrs::gettext(
                            "Breve couldn't get the list of servers, so you can't change it now",
                        ),
                    ),
                    Err(AclWriteError::Failed(error)) => crate::moderation::report_failure(
                        window,
                        &gettextrs::gettext("Breve can't change this room setting."),
                        &error.to_string(),
                    ),
                }
                window.load_access();
            },
            |result| {
                if result.is_err() {
                    tracing::warn!("server list change failed after its window closed");
                    crate::support::toast::toast_in_active_window(&gettextrs::gettext(
                        "Breve can't change this room setting.",
                    ));
                }
            },
        );
    }
}

fn subtitle_of(patterns: &[String]) -> String {
    let shown = patterns.iter().take(SUBTITLE_PATTERNS);
    let list = shown.map(String::as_str).collect::<Vec<_>>().join(", ");
    match patterns.len().saturating_sub(SUBTITLE_PATTERNS) {
        0 => list,
        more => gettextrs::gettext("{list}, and {count} more")
            .replace("{list}", &list)
            .replace("{count}", &more.to_string()),
    }
}

fn refusal_words(refusal: &AclRefusal) -> String {
    match refusal {
        AclRefusal::BadPattern => gettextrs::gettext(
            "A server name looks like matrix.org. It can use * or ? as wildcards, and it can't contain spaces.",
        ),
        AclRefusal::LocksYouOut => gettextrs::gettext(
            "Blocking your own homeserver would lock you out of the room.",
        ),
    }
}

fn removable_row(text: &str, can_edit: bool) -> (adw::ActionRow, Option<gtk::Button>) {
    let row = adw::ActionRow::builder()
        .title(text)
        .use_markup(false)
        .build();
    row.add_css_class("property");
    if !can_edit {
        return (row, None);
    }
    let button = gtk::Button::builder()
        .icon_name("list-remove-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    button.set_tooltip_text(Some(&gettextrs::gettext("Remove")));
    // Name the item in the label, or every button in the list reads the same to a screen reader.
    button.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("Remove {item}")
            .replace("{item}", crate::support::chars::prefix(text, 80)),
    )]);
    row.add_suffix(&button);
    (row, Some(button))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::RoomAliases;

    #[test]
    fn each_refusal_own_message() {
        assert_ne!(
            refusal_words(&AclRefusal::BadPattern),
            refusal_words(&AclRefusal::LocksYouOut)
        );
    }

    fn named_rows(widget: &gtk::Widget) -> usize {
        let mut count =
            usize::from(widget.has_css_class("property") && widget.is::<adw::ActionRow>());
        let mut child = widget.first_child();
        while let Some(next) = child {
            count += named_rows(&next);
            child = next.next_sibling();
        }
        count
    }

    #[test]
    fn long_lists_show_one_page() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let page = crate::domain::paging::PAGE;
        let many = |count: usize| (0..count).map(|n| format!("h{n}.org")).collect::<Vec<_>>();
        let acl = ServerAcl {
            allow: vec!["*".to_owned()],
            deny: many(250),
            ip_literals: false,
            present: true,
            known: true,
            can_edit: true,
        };
        let servers = window.servers_group(&acl);
        assert_eq!(named_rows(servers.upcast_ref()), 1 + page);
        let addresses = window.aliases_group(&RoomAliases {
            main: None,
            others: many(250),
            can_edit: true,
        });
        assert_eq!(named_rows(addresses.upcast_ref()), page);
    }

    #[test]
    fn long_list_gives_short_subtitle() {
        let patterns = |count: usize| (0..count).map(|n| format!("h{n}.org")).collect::<Vec<_>>();
        assert_eq!(subtitle_of(&[]), "");
        assert_eq!(subtitle_of(&patterns(2)), "h0.org, h1.org");
        assert_eq!(subtitle_of(&patterns(5)).matches(',').count(), 4);
        let long = subtitle_of(&patterns(2_000));
        assert!(long.ends_with("and 1995 more"), "{long}");
        assert!(long.len() < 80, "{long}");
    }
}
