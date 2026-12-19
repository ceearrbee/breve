//! `app.*` `GAction`s. Accelerators are set in `super::MatrixClientApplication::setup_shortcuts`.

use super::*;

type App = MatrixClientApplication;
type Entry = gio::ActionEntry<App>;

// An action that reaches the main window and does nothing once it's gone.
fn window_action(
    name: &str,
    parameter: Option<&glib::VariantTy>,
    window: &MatrixClientWindow,
    run: impl Fn(&App, &MatrixClientWindow, Option<&glib::Variant>) + 'static,
) -> Entry {
    let window = window.downgrade();
    gio::ActionEntry::builder(name)
        .parameter_type(parameter)
        .activate(move |app: &App, _, parameter| {
            if let Some(window) = window.upgrade() {
                run(app, &window, parameter);
            }
        })
        .build()
}

// A window action that needs the signed-in client. The sign-in page has none.
fn client_action(
    name: &str,
    window: &MatrixClientWindow,
    run: impl Fn(&App, &MatrixClientWindow, matrix_sdk::Client) + 'static,
) -> Entry {
    window_action(name, None, window, move |app, window, _| {
        let client = app.imp().session.borrow().clone();
        if let Some(client) = client {
            run(app, window, client);
        }
    })
}

fn app_action(name: &str, run: impl Fn(&App, Option<&glib::Variant>) + 'static) -> Entry {
    gio::ActionEntry::builder(name)
        .activate(move |app: &App, _, parameter| run(app, parameter))
        .build()
}

fn app_action_with(
    name: &str,
    parameter: &glib::VariantTy,
    run: impl Fn(&App, Option<&glib::Variant>) + 'static,
) -> Entry {
    gio::ActionEntry::builder(name)
        .parameter_type(Some(parameter))
        .activate(move |app: &App, _, parameter| run(app, parameter))
        .build()
}

// Closes the requesting window (Settings, for example) and raises the main one.
fn raise_main(app: &App, window: &MatrixClientWindow) {
    if let Some(active) = app.active_window() {
        if active != *window.upcast_ref::<gtk::Window>() {
            active.close();
        }
    }
    window.present();
}

impl MatrixClientApplication {
    /// Registered at startup, which gives detached chat windows and the sign-in page these actions
    /// too. Help pages are compiled into the binary and need no system help viewer.
    pub(super) fn setup_help_actions(&self) {
        self.add_action_entries([
            app_action("shortcuts", |app, _| {
                if let Some(window) = app.active_window() {
                    crate::dialogs::shortcuts::present(&window);
                }
            }),
            app_action("help", |app, _| {
                crate::manual::present(app.active_window().as_ref(), None);
            }),
            // Takes `page` or `page#section`. The tour opens the page for each part it shows.
            app_action_with("help-page", glib::VariantTy::STRING, |app, target| {
                let page = target
                    .and_then(glib::Variant::str)
                    .filter(|page| plain_page(page));
                crate::manual::present(app.active_window().as_ref(), page);
            }),
        ]);
    }

    pub(super) fn setup_window_actions(&self, window: &MatrixClientWindow) {
        use crate::new_conversation as conversation;
        let w = window;
        self.add_action_entries([
            // Closed tabs are remembered for the session only.
            app_action("reopen-closed-tab", |app, _| {
                app.reopen_closed_room();
            }),
            app_action("retry-decryption", |app, _| app.retry_open_decryption()),
            app_action("show-roster", |app, _| app.present_roster()),
            app_action("mark-all-read", |app, _| {
                if let Some(client) = app.imp().session.borrow().clone() {
                    crate::roster::mark_all_read(client);
                }
            }),
            // `open-room` handles a click and starts a new stamp. `open-room-after` runs after a
            // join (room ID, stamp) and opens the room only if that click is still the latest.
            app_action_with("open-room", glib::VariantTy::STRING, |app, param| {
                let room_id = param.and_then(glib::Variant::str);
                if let Some(Ok(id)) = room_id.map(matrix_sdk::ruma::RoomId::parse) {
                    app.open_room_now(&id);
                }
            }),
            app_action_with(
                "open-room-after",
                &<(String, u64) as glib::variant::StaticVariantType>::static_variant_type(),
                |app, param| {
                    let Some((room_id, stamp)) =
                        param.and_then(glib::Variant::get::<(String, u64)>)
                    else {
                        return;
                    };
                    if let Ok(id) = matrix_sdk::ruma::RoomId::parse(&room_id) {
                        app.open_room_after(&id, stamp, None);
                    }
                },
            ),
            app_action_with("open-space", glib::VariantTy::STRING, |app, param| {
                let Some(space_id) = param.and_then(glib::Variant::str) else {
                    return;
                };
                app.present_roster();
                if let Some(window) = app.roster_window() {
                    window.roster_view().open_space_by_id(space_id);
                }
            }),
            client_action("manage-rooms", w, |_, w, client| {
                crate::manage_rooms::present(w, client);
            }),
            client_action("join-room", w, |_, w, client| {
                crate::room_directory::RoomDirectoryDialog::open(w, client);
            }),
            client_action("new-room", w, |_, w, client| {
                conversation::present_new_room(w, client, None);
            }),
            client_action("new-dm", w, |_, w, client| {
                conversation::present_new_dm(w, client, "");
            }),
            client_action("new-space", w, |_, w, client| {
                conversation::present_new_space(w, client);
            }),
            client_action("account", w, |_, w, client| {
                super::present::present_account(w, client, "account");
            }),
            client_action("security", w, |_, w, client| {
                super::present::present_account(w, client, "encryption");
            }),
            client_action("saved", w, |_, w, client| {
                crate::saved::window::present(w, &client);
            }),
            client_action("requests", w, |_, w, client| {
                crate::requests::present(w, &client);
            }),
            client_action("search", w, |app, w, client| {
                conversation::present_search(w, client, app.hit_opener());
            }),
            // The quick switcher's last row searches all rooms for the typed words.
            window_action(
                "search-for",
                Some(glib::VariantTy::STRING),
                w,
                |app, w, query| {
                    let query = query
                        .and_then(glib::Variant::get::<String>)
                        .unwrap_or_default();
                    let client = app.imp().session.borrow().clone();
                    if let Some(client) = client {
                        conversation::present_search_for(w, client, &query, app.hit_opener());
                    }
                },
            ),
            client_action("all-threads", w, |app, w, client| {
                let opener: std::rc::Rc<dyn Fn(String)> =
                    std::rc::Rc::new(weak!(app, move |room_id: String| {
                        if let Ok(id) = matrix_sdk::ruma::RoomId::parse(&room_id) {
                            app.open_room_now(&id);
                        }
                    }));
                conversation::present_all_threads(w, client, &opener);
            }),
        ]);
        self.setup_window_dialog_actions(w);
    }

    fn setup_window_dialog_actions(&self, w: &MatrixClientWindow) {
        self.add_action_entries([
            // Opening the mentions list clears the bell.
            window_action("mentions", None, w, |app, w, _| app.show_mentions(w)),
            window_action("quick-switch", None, w, |app, w, _| {
                app.show_quick_switch(w);
            }),
            window_action("about", None, w, |_, w, _| present_about(w)),
            window_action("report-problem", None, w, |_, w, _| {
                crate::dialogs::report_problem::present(w);
            }),
            window_action("release-notes", None, w, |_, w, _| {
                crate::dialogs::about::present_release_notes(w);
            }),
            // Also opened by `/help` and by the composer.
            window_action("command-reference", None, w, |_, w, _| {
                crate::chat::present_command_reference(w);
            }),
            // Opens the tour even if the user has already seen it.
            window_action("onboarding-tour", None, w, |_, w, _| {
                crate::onboarding::present_tour(w);
            }),
            window_action(
                "guided-tour",
                Some(glib::VariantTy::STRING),
                w,
                |app, w, target| {
                    let depth = match target.and_then(glib::Variant::str) {
                        Some("full") => crate::onboarding::eligibility::Depth::Full,
                        _ => crate::onboarding::eligibility::Depth::Quick,
                    };
                    raise_main(app, w);
                    crate::onboarding::start_walk(w, depth);
                },
            ),
            // Backs Run Setup Again in Learn Breve.
            client_action("welcome-setup", w, |app, w, client| {
                raise_main(app, w);
                let welcome = crate::onboarding::setup::steps::Step::Welcome;
                crate::onboarding::present_setup(w, Some(client), welcome);
            }),
            window_action("preferences", None, w, |app, w, _| {
                let client = app.imp().session.borrow().clone();
                present_preferences(w, client, None);
            }),
            // Opens Settings at the named page.
            window_action(
                "preferences-page",
                Some(glib::VariantTy::STRING),
                w,
                |app, w, page| {
                    let client = app.imp().session.borrow().clone();
                    present_preferences(w, client, page.and_then(glib::Variant::str));
                },
            ),
            window_action("choose-layout", None, w, |app, w, _| {
                let client = app.imp().session.borrow().clone();
                present_preferences(w, client, Some("layout"));
            }),
            // Focuses the buddy-list search field. `app.search` searches message content. From a
            // chat window it shows the buddy list first, to keep focus off a hidden field.
            window_action("room-search", None, w, |_, w, _| {
                w.set_visible(true);
                w.present();
                w.roster_view().focus_search();
            }),
            window_action("catch-up", None, w, |_, w, _| w.roster_view().catch_up()),
            window_action("logout", None, w, |app, w, _| app.sign_out(w)),
        ]);
        // Alt+Up/Down open the conversation above or below in the buddy list, or the unread one
        // with Shift. On a focused space tile they move the tile.
        self.add_action_entries(
            [
                ("next-conversation", true, false),
                ("previous-conversation", false, false),
                ("next-unread", true, true),
                ("previous-unread", false, true),
            ]
            .map(|(name, forward, unread_only)| {
                window_action(name, None, w, move |_, w, _| {
                    let roster = w.roster_view();
                    if unread_only || !roster.nudge_focused_space(forward) {
                        roster.step_conversation(forward, unread_only);
                    }
                })
            }),
        );
        self.add_action_entries([("next-space", true), ("previous-space", false)].map(
            |(name, forward)| {
                window_action(name, None, w, move |_, w, _| {
                    w.roster_view().step_space(forward);
                })
            },
        ));
    }

    fn show_quick_switch(&self, window: &MatrixClientWindow) {
        let entries = self.quick_switch_entries(window);
        let on_open: std::rc::Rc<dyn Fn(String)> =
            std::rc::Rc::new(weak!(window, move |room_id: String| {
                crate::application::open_room_now_from(&window, &room_id);
            }));
        let target = self
            .active_window()
            .map_or_else(|| window.clone().upcast::<gtk::Widget>(), Cast::upcast);
        let _ = crate::dialogs::quick_switcher::present(&target, entries, on_open);
    }

    fn show_mentions(&self, window: &MatrixClientWindow) {
        let app = self;
        let mentions = app.imp().mentions.snapshot();
        let opener: std::rc::Rc<dyn Fn(String, String)> =
            std::rc::Rc::new(weak!(app, move |room_id: String, event_id: String| {
                crate::support::generation::start_open();
                app.open_room_and_jump(&room_id, &event_id);
            }));
        let room_of: crate::roster::RoomOf = std::rc::Rc::new(glib::clone!(
            #[weak]
            app,
            #[upgrade_or]
            None,
            move |room_id: &str| app.sdk_room(room_id)
        ));
        let seen_until = app.imp().mentions.seen_until();
        // A hidden bell: show the window and its list, then try again once the bell maps.
        if !window.roster_view().mentions_button_shown() {
            app.present_roster();
            window.roster_view().reveal_mentions_button();
            if !window.roster_view().mentions_button_shown() {
                window.roster_view().when_mentions_button_maps(
                    glib::clone!(
                        #[weak]
                        app,
                        #[weak]
                        window,
                        move || app.show_mentions(&window)
                    ),
                    weak!(window, move || crate::support::widgets::toast_near(
                        &window,
                        &gettextrs::gettext("Open the buddy list to see recent mentions")
                    )),
                );
                return;
            }
        }
        window
            .roster_view()
            .show_mentions_popover(&mentions, seen_until, &room_of, &opener);
        window.roster_view().mark_mentions(false);
        app.imp().mentions.mark_seen();
    }

    fn hit_opener(&self) -> crate::new_conversation::OnHit {
        let app = self;
        std::rc::Rc::new(weak!(
            app,
            move |action, hit: &crate::matrix::SearchHit, sender: &str| match action {
                crate::new_conversation::HitAction::Open if hit.event_id.is_empty() => {
                    if let Ok(id) = matrix_sdk::ruma::RoomId::parse(&hit.room_id) {
                        app.open_room_now(&id);
                    }
                }
                // A reply in a thread isn't in the room's timeline.
                crate::new_conversation::HitAction::Open => app.open_hit(hit),
                crate::new_conversation::HitAction::Quote => {
                    let (sender, body) = crate::chat::quote_source(sender, &hit.body, hit.action);
                    crate::support::generation::start_open();
                    app.open_room_and_quote(&hit.room_id, &sender, &body);
                }
            }
        ))
    }

    fn sign_out(&self, window: &MatrixClientWindow) {
        let app = self;
        let Some(client) = app.imp().session.take() else {
            return;
        };
        // A quit during sign-out waits briefly for it to finish.
        let hold = crate::support::quit::hold();
        let sync_service = app.end_session(Some(window), super::teardown::Ending::SignOut);
        super::link_profile::forget_account();
        #[cfg(feature = "web-embed")]
        crate::widgets_embed::forget_account(
            &client
                .user_id()
                .map(ToString::to_string)
                .unwrap_or_default(),
        );
        glib::spawn_future_local(glib::clone!(
            #[weak]
            app,
            #[weak]
            window,
            async move {
                crate::support::runtime::spawn_tokio(crate::matrix::forget_saved_session())
                    .await
                    .unwrap_or_default();
                if let Some(service) = sync_service {
                    crate::support::runtime::spawn_tokio(async move {
                        crate::matrix::stop(&service).await;
                    })
                    .await
                    .unwrap_or_default();
                }
                let future = async move { crate::matrix::logout(&client).await };
                let done = crate::support::runtime::spawn_tokio(future)
                    .await
                    .unwrap_or_else(crate::matrix::LoggedOut::stopped);
                drop(hold);
                if let Err(error) = &done.server {
                    tracing::warn!(%error, "homeserver did not revoke session");
                }
                // A quit ran the sign-out to the end, so there is no window to update.
                if app.imp().quitting.get() {
                    return;
                }
                window.roster_view().clear();
                window.show_login();
                if let Err(error) = &done.local {
                    tracing::warn!(%error, "sign-out left data on device");
                }
                if let Some(words) =
                    super::logout::leftover_copy(done.server.is_err(), done.local.is_err())
                {
                    crate::moderation::report_refusal(
                        &window,
                        &gettextrs::gettext("Sign-Out Is Not Complete"),
                        &words,
                    );
                }
            }
        ));
    }
}

// True for `page` or `page#section`. Anything else opens the first page, which keeps text
// from a caller from picking an arbitrary page.
fn plain_page(page: &str) -> bool {
    !page.is_empty()
        && page
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '#'))
}

#[cfg(test)]
mod help_tests {
    use super::plain_page;

    #[test]
    fn page_section_names_plain() {
        assert!(plain_page("buddy-list#rail"));
        assert!(plain_page("home"));
    }

    #[test]
    fn other_names_are_not_plain() {
        assert!(!plain_page(""));
        assert!(!plain_page("../etc"));
        assert!(!plain_page("a b"));
    }
}
