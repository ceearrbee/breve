//! Aliases group of the Access page.
//! Local aliases (`GET /rooms/{id}/aliases`) load on first expand.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{RoomObject, RoomSettingsWindow};
use crate::matrix::{Lead, LocalAliasList, NameCheck, RoomAliases};
use crate::support::session_scope::LocalScopedKey;

const CHECK_PAUSE: Duration = Duration::from_millis(400);

impl RoomSettingsWindow {
    pub(crate) fn present_access(&self, parent: &impl IsA<gtk::Widget>, room: &RoomObject) {
        let shown = self.open(parent, room);
        shown.select_page(&shown.imp().access_page.get());
    }

    pub(super) fn aliases_group(&self, addresses: &RoomAliases) -> adw::PreferencesGroup {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Addresses"))
            .description(gettextrs::gettext(
                "People can join with any address the room shows. The main address comes first.",
            ))
            .build();
        let own = self.own_server().unwrap_or_default();
        if let Some(main) = &addresses.main {
            group.add(&self.alias_row(main, true, addresses.can_edit, &own));
        }
        let window = self.downgrade();
        let (can_edit, own_server) = (addresses.can_edit, own.clone());
        crate::support::paged::append_paged(
            &group,
            Rc::new(addresses.others.clone()),
            &gettextrs::gettext("Show More Addresses"),
            Rc::new(move |alias: &String| match window.upgrade() {
                Some(window) => window
                    .alias_row(alias, false, can_edit, &own_server)
                    .upcast(),
                None => adw::ActionRow::new().upcast(),
            }),
        );
        if addresses.main.is_none() && addresses.others.is_empty() && !addresses.can_edit {
            group.add(&crate::support::widgets::note_row(&gettextrs::gettext(
                "No published addresses",
            )));
        }
        if addresses.can_edit {
            let add = self.add_alias_row(&own);
            let has_address = addresses.main.is_some() || !addresses.others.is_empty();
            let name = self
                .imp()
                .room
                .borrow()
                .as_ref()
                .and_then(RoomObject::room)
                .and_then(|room| room.name());
            if let Some(name) = suggestion(has_address, name.as_deref()) {
                add.set_text(&name);
            }
            group.add(&add);
        }
        if !own.is_empty() {
            group.add(&self.local_names_row(addresses, &own));
        }
        group
    }

    // All alias writes go through here. The group is built again even where the room's addresses
    // stay the same: the homeserver's own names can change.
    fn write_aliases<F, Fut>(&self, write: F)
    where
        F: FnOnce(matrix_sdk::Room) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), crate::matrix::RoomSettingsError>>
            + Send
            + 'static,
    {
        if let Some(room) = self.imp().room.borrow().as_ref() {
            forget_leads(room.room_id().as_str());
        }
        self.imp().access_built.borrow_mut().addresses.forget();
        self.write_access(write);
    }

    fn own_server(&self) -> Option<String> {
        let room = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .and_then(RoomObject::room)?;
        Some(room.own_user_id().server_name().to_string())
    }

    // Copy and Share show for everyone, while Make Main and Remove need `can_edit`.
    fn alias_row(&self, alias: &str, main: bool, can_edit: bool, own: &str) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(alias)
            .use_markup(false)
            .subtitle(server_line(alias, own, main))
            .css_classes(["property"])
            .build();
        if can_edit && !main {
            let make_main = flat_button(
                "starred-symbolic",
                &gettextrs::gettext("Set as main"),
                alias,
            );
            let alias = alias.to_owned();
            make_main.connect_clicked(weak!(self as window, move |_| {
                let alias = alias.clone();
                window.write_aliases(move |room| async move {
                    crate::matrix::make_main(&room, &alias).await
                });
            }));
            row.add_suffix(&make_main);
        }
        row.add_suffix(&copy_button(alias));
        row.add_suffix(&share_button(alias));
        if can_edit {
            row.add_suffix(&self.remove_button(alias, main, own));
        }
        self.check_lead(&row, alias);
        row
    }

    // Resolves `alias` once and marks the row if it points to no room or to another room.
    fn check_lead(&self, row: &adw::ActionRow, alias: &str) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let Ok(alias) = matrix_sdk::ruma::OwnedRoomAliasId::try_from(alias) else {
            return;
        };
        let key = (room.room_id().to_string(), alias.to_string());
        let weak = row.downgrade();
        glib::spawn_future_local(async move {
            let lead = if let Some(lead) = cached_lead(&key) {
                lead
            } else {
                let asked = std::time::Instant::now();
                let lead = crate::support::runtime::spawn_tokio(async move {
                    crate::matrix::alias_lead(&room, &alias).await
                })
                .await
                .unwrap_or(crate::matrix::Lead::Unknown);
                keep_lead(key, lead, asked);
                lead
            };
            let Some(row) = weak.upgrade() else {
                return;
            };
            if let Some(line) = lead_line(&row.subtitle().unwrap_or_default(), lead) {
                row.set_subtitle(&line);
                let mark = gtk::Image::from_icon_name("dialog-warning-symbolic");
                mark.add_css_class("warning");
                mark.set_tooltip_text(Some(&line));
                row.add_prefix(&mark);
            }
        });
    }

    fn remove_button(&self, alias: &str, main: bool, own: &str) -> gtk::Button {
        let button = flat_button("list-remove-symbolic", &gettextrs::gettext("Remove"), alias);
        let on_own = server_of(alias) == own;
        let (alias, own) = (alias.to_owned(), own.to_owned());
        button.connect_clicked(weak!(self as window, move |button| {
                let body = if on_own {
                    gettextrs::gettext(
                        "The room stops showing this address. The name is free again on {server}, and another room can take it.",
                    )
                    .replace("{server}", &own)
                } else {
                    gettextrs::gettext("The room stops showing this address.")
                };
                let alias = alias.clone();
                crate::support::widgets::confirm(
                    button,
                    &gettextrs::gettext("Remove {address}?").replace("{address}", &alias),
                    &body,
                    &gettextrs::gettext("Remove"),
                    glib::clone!(
                        #[weak]
                        window,
                        move || {
                            let alias = alias.clone();
                            window.write_aliases(move |room| async move {
                                if main {
                                    let alias = matrix_sdk::ruma::RoomAliasId::parse(&alias)
                                        .map_err(|_| crate::matrix::RoomSettingsError::Alias)?;
                                    crate::matrix::clear_room_alias(&room, &alias).await
                                } else {
                                    crate::matrix::remove_alias(&room, &alias).await
                                }
                            });
                        }
                    ),
                );
            }));
        button
    }

    // Checks the alias after a typing pause and shows free, taken or unknown.
    fn add_alias_row(&self, own: &str) -> adw::EntryRow {
        let entry = adw::EntryRow::builder()
            .title(gettextrs::gettext(
                "Add an address (a name or #name:server)",
            ))
            .input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::LOWERCASE)
            .show_apply_button(true)
            .build();
        let state = gtk::Label::builder()
            .valign(gtk::Align::Center)
            .css_classes(["caption"])
            .build();
        entry.add_suffix(&state);
        let generation = Rc::new(Cell::new(0u64));
        let own = own.to_owned();
        entry.connect_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            state,
            move |entry| {
                let turn = generation.get().wrapping_add(1);
                generation.set(turn);
                show_check(entry, &state, None);
                let alias = crate::matrix::parse_alias(&entry.text(), &own);
                if entry.text().trim().is_empty() {
                    return;
                }
                let Some(alias) = alias else {
                    show_check(entry, &state, Some(Check::Invalid));
                    return;
                };
                let generation = generation.clone();
                let (entry, state) = (entry.downgrade(), state.downgrade());
                let client = window
                    .imp()
                    .room
                    .borrow()
                    .as_ref()
                    .and_then(RoomObject::room)
                    .map(|room| room.client());
                glib::timeout_add_local_once(CHECK_PAUSE, move || {
                    let Some(client) = client.filter(|_| generation.get() == turn) else {
                        return;
                    };
                    glib::spawn_future_local(async move {
                        let answer = crate::support::runtime::spawn_tokio(async move {
                            crate::matrix::check_alias(&client, &alias).await
                        })
                        .await
                        .unwrap_or(crate::matrix::NameCheck::Unknown);
                        if generation.get() != turn {
                            return;
                        }
                        if let (Some(entry), Some(state)) = (entry.upgrade(), state.upgrade()) {
                            show_check(&entry, &state, Some(Check::Answer(answer)));
                        }
                    });
                });
            }
        ));
        entry.connect_apply(weak!(self as window, move |row| {
            let input = row.text().trim().to_owned();
            if input.is_empty() {
                return;
            }
            window.write_aliases(move |room| async move {
                crate::matrix::add_alias(&room, &input).await
            });
        }));
        entry
    }

    // Local aliases load on first expand. The request is rate limited and most visits don't need
    // it.
    fn local_names_row(&self, addresses: &RoomAliases, own: &str) -> adw::ExpanderRow {
        let expander = adw::ExpanderRow::builder()
            .title(gettextrs::gettext("Names on {server}").replace("{server}", own))
            .subtitle(gettextrs::gettext(
                "Addresses registered on your homeserver for this room. Unlisted addresses still work.",
            ))
            .subtitle_lines(3)
            .build();
        let shown: Vec<String> = addresses
            .main
            .iter()
            .chain(&addresses.others)
            .cloned()
            .collect();
        let can_edit = addresses.can_edit;
        let loaded = Rc::new(Cell::new(false));
        expander.connect_expanded_notify(weak!(self as window, move |expander| {
            if !expander.is_expanded() || loaded.replace(true) {
                return;
            }
            window.load_local_names(expander, shown.clone(), can_edit);
        }));
        expander
    }

    fn load_local_names(&self, expander: &adw::ExpanderRow, shown: Vec<String>, can_edit: bool) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let loading = crate::support::widgets::loading_row();
        expander.add_row(&loading);
        let expander = expander.downgrade();
        let window = self.downgrade();
        glib::spawn_future_local(async move {
            let names = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::list_local_aliases(&room).await
            })
            .await
            .unwrap_or(crate::matrix::LocalAliasList::Failed);
            let (Some(expander), Some(window)) = (expander.upgrade(), window.upgrade()) else {
                return;
            };
            expander.remove(&loading);
            window.fill_local_names(&expander, names, &shown, can_edit);
        });
    }

    fn fill_local_names(
        &self,
        expander: &adw::ExpanderRow,
        names: LocalAliasList,
        shown: &[String],
        can_edit: bool,
    ) {
        let names = match names {
            LocalAliasList::Listed(names) if names.is_empty() => {
                expander.add_row(&crate::support::widgets::note_row(&gettextrs::gettext(
                    "Your homeserver has no name for this room",
                )));
                return;
            }
            LocalAliasList::Listed(names) => names,
            LocalAliasList::NotReadable => {
                expander.add_row(&crate::support::widgets::note_row(&gettextrs::gettext(
                    "Your homeserver doesn't let you see these names",
                )));
                return;
            }
            LocalAliasList::Failed => {
                let shown = shown.to_vec();
                let weak = expander.downgrade();
                let window = self.downgrade();
                let own_row: Rc<glib::WeakRef<adw::ActionRow>> = Rc::default();
                let row = crate::support::widgets::retry_row(
                    &gettextrs::gettext("Breve couldn't get the names"),
                    glib::clone!(
                        #[strong]
                        own_row,
                        move || {
                            let (Some(expander), Some(window)) = (weak.upgrade(), window.upgrade())
                            else {
                                return;
                            };
                            if let Some(row) = own_row.upgrade() {
                                expander.remove(&row);
                            }
                            window.load_local_names(&expander, shown.clone(), can_edit);
                        }
                    ),
                );
                own_row.set(Some(&row));
                expander.add_row(&row);
                return;
            }
        };
        for name in names {
            expander.add_row(&self.local_name_row(&name, shown.contains(&name), can_edit));
        }
    }

    // Show on Room appears for aliases the room doesn't list. Delete confirms first. The
    // homeserver decides who may delete, and a refusal shows like any other write error.
    fn local_name_row(&self, name: &str, shown: bool, can_edit: bool) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(name)
            .use_markup(false)
            .css_classes(["property"])
            .build();
        if shown {
            row.set_subtitle(&gettextrs::gettext("Published on this room"));
        }
        row.add_suffix(&copy_button(name));
        if !can_edit {
            return row;
        }
        if !shown {
            let show = flat_button("list-add-symbolic", &gettextrs::gettext("Publish"), name);
            let alias = name.to_owned();
            show.connect_clicked(weak!(self as window, move |_| {
                let alias = alias.clone();
                window.write_aliases(move |room| async move {
                    crate::matrix::add_alias(&room, &alias).await
                });
            }));
            row.add_suffix(&show);
        }
        let delete = flat_button("user-trash-symbolic", &gettextrs::gettext("Delete"), name);
        let alias = name.to_owned();
        delete.connect_clicked(weak!(self as window, move |button| {
            let alias = alias.clone();
            let main = window
                .imp()
                .room
                .borrow()
                .as_ref()
                .and_then(RoomObject::room)
                .and_then(|room| room.canonical_alias())
                .is_some_and(|main| main.as_str() == alias);
            crate::support::widgets::confirm(
                button,
                &gettextrs::gettext("Delete {address}?").replace("{address}", &alias),
                &delete_words(main),
                &gettextrs::gettext("Delete"),
                glib::clone!(
                    #[weak]
                    window,
                    move || {
                        let alias = alias.clone();
                        window.write_aliases(move |room| async move {
                            crate::matrix::delete_local_alias(&room, &alias).await
                        });
                    }
                ),
            );
        }));
        row.add_suffix(&delete);
        row
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    Invalid,
    Answer(NameCheck),
}

fn show_check(entry: &adw::EntryRow, state: &gtk::Label, check: Option<Check>) {
    entry.remove_css_class("error");
    entry.remove_css_class("success");
    let (text, class) = match check {
        None | Some(Check::Answer(NameCheck::Unknown)) => (String::new(), None),
        Some(Check::Invalid) => (gettextrs::gettext("Invalid address"), Some("error")),
        Some(Check::Answer(NameCheck::Free)) => (gettextrs::gettext("Free"), Some("success")),
        Some(Check::Answer(NameCheck::Taken)) => (gettextrs::gettext("In use"), Some("error")),
    };
    state.set_text(&text);
    if let Some(class) = class {
        entry.add_css_class(class);
    }
}

fn delete_words(main: bool) -> String {
    let free =
        gettextrs::gettext("The name no longer leads to this room, and another room can take it.");
    if main {
        format!(
            "{} {free}",
            gettextrs::gettext(
                "This is the main address. The room will have no main address after this."
            )
        )
    } else {
        free
    }
}

fn server_of(alias: &str) -> &str {
    alias.split_once(':').map_or("", |(_, server)| server)
}

fn server_line(alias: &str, own: &str, main: bool) -> String {
    let server = server_of(alias);
    let place = if server == own {
        gettextrs::gettext("On your homeserver")
    } else {
        gettextrs::gettext("On {server}").replace("{server}", server)
    };
    if main {
        gettextrs::gettext("Main address · {place}").replace("{place}", &place)
    } else {
        place
    }
}

fn suggestion(has_address: bool, room_name: Option<&str>) -> Option<String> {
    room_name
        .filter(|_| !has_address)
        .map(crate::matrix::suggested_alias)
        .filter(|name| !name.is_empty())
}

// How long a cached lookup lives. A rebuild after each write would otherwise send a request
// per alias.
const LEAD_KEPT: Duration = Duration::from_secs(300);

type LeadKey = (String, String);

type Leads = std::collections::HashMap<LeadKey, (Lead, std::time::Instant)>;

thread_local! {
    // Kept per account, so room IDs from another account never hit this cache.
    static LEADS: crate::support::session_scope::LocalScoped<Leads> =
        const { crate::support::session_scope::LocalScoped::new(std::collections::HashMap::new) };
    // Time of the last write to each room. A lookup that started before it is stale.
    static WRITTEN: crate::support::session_scope::LocalScoped<
        std::collections::HashMap<String, std::time::Instant>,
    > = const { crate::support::session_scope::LocalScoped::new(std::collections::HashMap::new) };
}

// Drops cached lookups, as a write can change where the room's aliases point.
fn forget_leads(room_id: &str) {
    LEADS.with_borrow_mut(|leads| leads.retain(|(room, _), _| room != room_id));
    WRITTEN.with_borrow_mut(|written| {
        written.insert(room_id.to_owned(), std::time::Instant::now());
    });
}

// Caches a lookup that started at `asked`. A failed lookup, or one that a later write made stale,
// isn't cached and the next rebuild asks again.
fn keep_lead(key: LeadKey, lead: Lead, asked: std::time::Instant) {
    let stale = WRITTEN.with_borrow(|written| written.get(&key.0).is_some_and(|at| *at >= asked));
    if lead == Lead::Unknown || stale {
        return;
    }
    LEADS.with_borrow_mut(|leads| {
        leads.retain(|_, (_, at)| at.elapsed() < LEAD_KEPT);
        leads.insert(key, (lead, std::time::Instant::now()));
    });
}

fn cached_lead(key: &LeadKey) -> Option<Lead> {
    LEADS.with_borrow(|leads| {
        leads
            .get(key)
            .filter(|(_, at)| at.elapsed() < LEAD_KEPT)
            .map(|(lead, _)| *lead)
    })
}

fn lead_line(base: &str, lead: Lead) -> Option<String> {
    let mark = match lead {
        Lead::Here | Lead::Unknown => return None,
        Lead::Elsewhere => gettextrs::gettext("Points to a different room"),
        Lead::Nowhere => gettextrs::gettext("Doesn't point to any room"),
    };
    Some(format!("{base}. {mark}"))
}

fn flat_button(icon: &str, label: &str, item: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .tooltip_text(label)
        .build();
    // Name the item in the label, or every button in the list reads the same to a screen reader.
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "{label}: {}",
        crate::support::chars::prefix(item, 80)
    ))]);
    button
}

fn copy_button(alias: &str) -> gtk::Button {
    let button = flat_button("edit-copy-symbolic", &gettextrs::gettext("Copy"), alias);
    let alias = alias.to_owned();
    button.connect_clicked(move |button| {
        button.clipboard().set_text(&alias);
        crate::support::widgets::toast_near(button, &gettextrs::gettext("Address copied"));
    });
    button
}

fn share_button(alias: &str) -> gtk::Button {
    let button = flat_button(
        "insert-link-symbolic",
        &gettextrs::gettext("Share Link"),
        alias,
    );
    let link = matrix_sdk::ruma::RoomAliasId::parse(alias)
        .map(|alias| alias.matrix_to_uri().to_string())
        .ok();
    button.set_sensitive(link.is_some());
    button.connect_clicked(move |button| {
        if let Some(link) = &link {
            crate::dialogs::share_link::present(
                button,
                &gettextrs::gettext("Link to This Room"),
                link,
            );
        }
    });
    button
}

#[cfg(test)]
mod tests {
    use super::{delete_words, lead_line, server_line, server_of, suggestion};
    use crate::matrix::Lead;

    #[test]
    fn deleting_main_alias_warns_loss() {
        assert!(delete_words(true).contains("main address"));
        assert!(!delete_words(false).contains("main address"));
    }

    #[test]
    fn write_clears_own_room_leads() {
        use crate::support::session_scope::LocalScopedKey;
        let now = std::time::Instant::now();
        let key = |room: &str| (room.to_owned(), "#a:example.org".to_owned());
        super::LEADS.with_borrow_mut(|leads| {
            leads.insert(key("!r:example.org"), (Lead::Nowhere, now));
            leads.insert(key("!other:example.org"), (Lead::Here, now));
        });
        super::forget_leads("!r:example.org");
        assert_eq!(super::cached_lead(&key("!r:example.org")), None);
        assert_eq!(
            super::cached_lead(&key("!other:example.org")),
            Some(Lead::Here)
        );
    }

    #[test]
    fn stale_lookup_not_cached() {
        let key = || ("!stale:example.org".to_owned(), "#a:example.org".to_owned());
        let second = std::time::Duration::from_secs(1);
        let now = std::time::Instant::now();
        super::forget_leads("!stale:example.org");
        super::keep_lead(
            key(),
            Lead::Nowhere,
            now.checked_sub(second).expect("a past time"),
        );
        assert_eq!(super::cached_lead(&key()), None);
        super::keep_lead(key(), Lead::Here, now + second);
        assert_eq!(super::cached_lead(&key()), Some(Lead::Here));
    }

    #[test]
    fn only_wrong_lead_marks_row() {
        assert_eq!(lead_line("On matrix.org", Lead::Here), None);
        assert_eq!(lead_line("On matrix.org", Lead::Unknown), None);
        assert_eq!(
            lead_line("On matrix.org", Lead::Nowhere).as_deref(),
            Some("On matrix.org. Doesn't point to any room")
        );
        assert!(lead_line("On matrix.org", Lead::Elsewhere).is_some());
    }

    #[test]
    fn alias_suggested_from_room_name() {
        assert_eq!(
            suggestion(false, Some("Book Club")).as_deref(),
            Some("book-club")
        );
        assert_eq!(
            suggestion(true, Some("Book Club")),
            None,
            "it has an address"
        );
        assert_eq!(suggestion(false, Some("!!!")), None);
        assert_eq!(suggestion(false, None), None);
    }

    #[test]
    fn each_address_names_its_server() {
        assert_eq!(server_of("#a:example.org"), "example.org");
        assert_eq!(
            server_line("#a:example.org", "example.org", false),
            "On your homeserver"
        );
        assert_eq!(
            server_line("#a:matrix.org", "example.org", false),
            "On matrix.org"
        );
        assert_eq!(
            server_line("#a:example.org", "example.org", true),
            "Main address · On your homeserver"
        );
    }
}
