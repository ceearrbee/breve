//! User-directory search: start a direct message.

use adw::prelude::*;
use matrix_sdk::Client;

use super::{clear_action_rows, form_window, set_page};

/// Opens the user search with `seed` already typed. Selecting a user opens a direct message.
pub(crate) fn present_new_dm(parent: &impl IsA<gtk::Widget>, client: Client, seed: &str) {
    let window = form_window(&gettextrs::gettext("New Direct Message"));
    let page = adw::PreferencesPage::new();

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search by name or user ID"))
        .input_hints(crate::support::widgets::IDENTIFIER)
        .build();
    search.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Search by name or user ID",
    ))]);
    let search_row = adw::PreferencesGroup::new();
    search_row.add(&search);
    // The title appears with the first result, and an empty group has none.
    let results = adw::PreferencesGroup::new();
    page.add(&search_row);
    page.add(&results);
    set_page(&window, &page);

    // Only the newest search fills the list. A slow reply to an older term is dropped.
    let generation = std::rc::Rc::new(crate::support::generation::Generation::default());
    search.connect_search_changed(glib::clone!(
        #[weak]
        window,
        #[weak]
        results,
        move |entry| {
            let term = entry.text().to_string();
            let current = generation.bump();
            if term.trim().chars().count() < 2 {
                clear_action_rows(&results);
                results.set_title("");
                results.set_description(None);
                return;
            }
            results.set_description(Some(&gettextrs::gettext("Searching…")));
            let client = client.clone();
            let generation = generation.clone();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                window,
                #[weak]
                results,
                async move {
                    let searcher = client.clone();
                    let found = crate::support::runtime::spawn_tokio(async move {
                        crate::matrix::find_users(&searcher, &term).await
                    })
                    .await;
                    if !generation.is_current(current) {
                        return;
                    }
                    let Ok(found) = found else {
                        results.set_description(None);
                        return;
                    };
                    results.set_title(&results_title(&found));
                    results.set_description(empty_note(&found).as_deref());
                    fill_results(&window, &results, &client, found.found_users);
                }
            ));
        }
    ));
    if !seed.is_empty() {
        search.set_text(seed);
    }
    window.present(Some(parent));
    search.grab_focus();
}

fn results_title(found: &crate::matrix::UsersFound) -> String {
    if found.found_users.is_empty() {
        String::new()
    } else {
        gettextrs::gettext("Results")
    }
}

fn empty_note(found: &crate::matrix::UsersFound) -> Option<String> {
    if !found.found_users.is_empty() {
        return None;
    }
    Some(if found.directory_failed {
        gettextrs::gettext(
            "The homeserver didn't answer the search. Enter the full user ID, such as @name:example.org.",
        )
    } else {
        gettextrs::gettext("Nobody found. Enter the full user ID, such as @name:example.org.")
    })
}

fn fill_results(
    window: &adw::Dialog,
    results: &adw::PreferencesGroup,
    client: &Client,
    found: Vec<crate::matrix::UserSearchResult>,
) {
    clear_action_rows(results);
    for user in found {
        let subtitle = user.user_id.clone();
        let title = if user.display_name.is_empty() {
            user.user_id.clone()
        } else {
            user.display_name
        };
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&title))
            .subtitle(glib::markup_escape_text(&subtitle))
            .activatable(true)
            .build();
        row.connect_activated(glib::clone!(
            #[weak]
            window,
            #[strong]
            client,
            #[strong(rename_to = user_id)]
            user.user_id,
            move |row| {
                // One request per row, as a second click would create a second room.
                row.set_sensitive(false);
                // The click starts the open, so bump the stamp here.
                let stamp = crate::support::generation::start_open();
                let row = row.downgrade();
                let client = client.clone();
                let user_id = user_id.clone();
                crate::support::widgets::after_request(
                    &window,
                    crate::support::runtime::spawn_tokio_try(async move {
                        crate::matrix::open_or_create_dm(&client, &user_id)
                            .await
                            .map(|room| room.room_id().to_string())
                    }),
                    move |window, result| {
                        match result {
                            Ok(room_id) => {
                                crate::application::open_room_from(window, &room_id, stamp);
                                window.close();
                            }
                            Err(error) => {
                                // The window stays open. A silent failure would look like a
                                // request still running.
                                tracing::warn!(%error, "couldn't open the direct message");
                                if let Some(row) = row.upgrade() {
                                    row.set_sensitive(true);
                                }
                                crate::support::widgets::toast_near(
                                    window,
                                    &gettextrs::gettext("Couldn't open the direct message"),
                                );
                            }
                        }
                    },
                    // The room exists even if the user closed the search.
                    move |result| {
                        if let Ok(room_id) = result {
                            crate::application::open_room_when_done(&room_id, stamp);
                        }
                    },
                );
            }
        ));
        results.add(&row);
    }
}

#[cfg(test)]
mod tests {
    use super::{empty_note, results_title};
    use crate::matrix::{UserSearchResult, UsersFound};

    #[test]
    fn title_only_when_people_found() {
        assert_eq!(results_title(&UsersFound::default()), "");
        let found = UsersFound {
            found_users: vec![UserSearchResult {
                user_id: "@alice:example.org".to_owned(),
                display_name: String::new(),
            }],
            directory_failed: false,
        };
        assert_eq!(results_title(&found), "Results");
    }

    #[test]
    fn no_note_when_people_found() {
        let found = UsersFound {
            found_users: vec![UserSearchResult {
                user_id: "@alice:example.org".to_owned(),
                display_name: String::new(),
            }],
            directory_failed: true,
        };
        assert_eq!(empty_note(&found), None);
    }

    #[test]
    fn empty_people_note_gives_reason() {
        let nobody = empty_note(&UsersFound::default()).expect("a note");
        let failed = empty_note(&UsersFound {
            found_users: Vec::new(),
            directory_failed: true,
        })
        .expect("a note");
        assert_ne!(nobody, failed);
        assert!(nobody.contains("@name:example.org"));
        assert!(failed.contains("@name:example.org"));
    }
}
