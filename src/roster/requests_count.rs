//! Count on the Requests button and icon strip. It adds invites to you and knocks you can answer.
//! An invite or knock change in the sync recounts from the store.

use super::*;

const RECOUNT_AFTER_MS: u64 = 500;

impl RosterView {
    pub(crate) fn unread_rooms(&self) -> u32 {
        self.imp().counts.unread_rooms.get()
    }

    /// Call once per session. The caller aborts the returned task when the session ends.
    pub(crate) fn watch_requests(&self, client: &Client) -> glib::JoinHandle<()> {
        self.watch_invites();
        let mut knocks = crate::matrix::watch_knocks(client);
        glib::spawn_future_local(weak!(self as view, async move {
            view.imp().counts.knocks_counted.set(None);
            view.recount_requests();
            while knocks.recv().await.is_some() {
                view.imp().counts.knocks_changed.set(true);
                view.recount_requests();
            }
        }))
    }

    fn watch_invites(&self) {
        let Some(roster) = self.imp().roster.get() else {
            return;
        };
        let model = roster.invites.clone();
        let handler = model
            .connect_items_changed(weak!(self as view, move |_, _, _, _| view.recount_requests()));
        self.hold_session_handler(model.upcast(), handler);
    }

    pub(super) fn hold_session_handler(
        &self,
        model: gtk::gio::ListModel,
        handler: glib::SignalHandlerId,
    ) {
        self.imp()
            .session_handlers
            .borrow_mut()
            .push((model, handler));
    }

    pub(crate) fn release_session_handlers(&self) {
        for (model, handler) in self.imp().session_handlers.take() {
            model.disconnect(handler);
        }
    }

    // Debounced by [`RECOUNT_AFTER_MS`], and a pending count covers this change too.
    fn recount_requests(&self) {
        let recount = self.imp().counts.requests_recount.get_or_init(|| {
            let view = self.downgrade();
            Box::new(crate::support::debounce::coalesce(
                RECOUNT_AFTER_MS,
                move || {
                    if let Some(view) = view.upgrade() {
                        view.count_requests();
                    }
                },
            ))
        });
        recount();
    }

    // Counts the requests and tells each Requests window and knock banner to reload. It runs
    // after the debounce. A burst gives one signal.
    fn count_requests(&self) {
        let imp = self.imp();
        let Some(client) = imp.client.borrow().clone() else {
            return;
        };
        crate::application::emit(crate::application::Signal::Knocks);
        let invites = imp.roster.get().map_or(0, |r| r.invites.n_items());
        if let Some(knocks) = imp.counts.knocks_still_counted() {
            self.show_requests_waiting(crate::domain::requests_waiting::waiting(invites, knocks));
            return;
        }
        // Each joined room is read from the store. Only a knock needs this.
        let generation = crate::matrix::current_session_generation();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::answerable_knocks(&client).await.len() },
            move |view, knocks| view.show_knock_count(generation, invites, knocks),
        );
    }

    pub(super) fn show_knock_count(&self, generation: u64, invites: u32, knocks: usize) {
        if !crate::matrix::session_is(generation) {
            return;
        }
        self.imp().counts.knocks_counted.set(Some(knocks));
        self.show_requests_waiting(crate::domain::requests_waiting::waiting(invites, knocks));
        // Home lists the requests to join and reloads the knocks.
        // An invite doesn't change any knock, and Home follows the invites itself.
        if let Some(home) = self.built_home() {
            home.refresh_requests();
        }
    }

    pub(super) fn show_requests_waiting(&self, waiting: u32) {
        let imp = self.imp();
        imp.counts.requests_waiting.set(waiting);
        let name = crate::domain::requests_waiting::label(waiting);
        let badge = crate::models::unread_badge(waiting);
        for (button, count) in [
            (&*imp.requests_button, &*imp.requests_count),
            (
                &*imp.icon_strip_requests_button,
                &*imp.icon_strip_requests_count,
            ),
        ] {
            count.set_label(&badge);
            count.set_visible(waiting > 0);
            button.set_tooltip_text(Some(&name));
            button.update_property(&[gtk::accessible::Property::Label(&name)]);
        }
        if let Some(window) = self.window() {
            window.show_requests_in_menu(waiting);
        }
        self.refresh_header_room();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ended_session_knock_count_ignored() {
        skip_without_gtk!();
        let view = RosterView::default();
        crate::matrix::set_session_active(true);
        let old = crate::matrix::current_session_generation();
        crate::matrix::retire_session_generation();
        view.show_knock_count(old, 0, 3);
        let counted = view.imp().counts.knocks_counted.get();
        let waiting = view.imp().counts.requests_waiting.get();
        crate::matrix::set_session_active(false);
        assert_eq!(counted, None);
        assert_eq!(waiting, 0);
    }

    #[test]
    fn waiting_request_has_count_button() {
        skip_without_gtk!();
        let view = RosterView::default();
        let imp = view.imp();
        assert!(!imp.requests_count.get_visible());

        view.show_requests_waiting(3);
        assert!(imp.requests_button.get_visible());
        for count in [&*imp.requests_count, &*imp.icon_strip_requests_count] {
            assert!(count.get_visible());
            assert_eq!(count.label(), "3");
        }
        assert_eq!(
            imp.requests_button.tooltip_text().as_deref(),
            Some("Requests: 3 requests need an answer")
        );

        view.show_requests_waiting(120);
        assert_eq!(imp.requests_count.label(), "99+");

        view.show_requests_waiting(0);
        assert!(!imp.requests_count.get_visible());
        assert!(!imp.icon_strip_requests_count.get_visible());
        // With nothing waiting the button stays where the header has room for it.
        assert!(imp.requests_button.get_visible());
        assert_eq!(
            imp.icon_strip_requests_button.tooltip_text().as_deref(),
            Some("Requests")
        );
    }

    #[test]
    fn main_menu_states_button_count() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = crate::window::MatrixClientWindow::new(&app);
        let view = window.roster_view();
        view.show_requests_waiting(2);
        assert_eq!(
            window.requests_menu_label().as_deref(),
            Some("_Requests (2)")
        );
        view.show_requests_waiting(0);
        assert_eq!(window.requests_menu_label().as_deref(), Some("_Requests"));
        window.destroy();
    }

    fn watched(model: &gtk::gio::ListModel) -> bool {
        let id =
            glib::subclass::SignalId::lookup("items-changed", gtk::gio::ListModel::static_type())
                .expect("items-changed");
        glib::signal::signal_has_handler_pending(model, id, None, false)
    }

    #[test]
    fn session_handlers_released_at_end() {
        skip_without_gtk!();
        let view = RosterView::default();
        let model: gtk::gio::ListModel = view
            .imp()
            .roster
            .get()
            .expect("roster")
            .invites
            .clone()
            .upcast();
        let before = watched(&model);
        view.watch_invites();
        assert!(watched(&model));
        view.release_session_handlers();
        assert_eq!(watched(&model), before);
        assert!(view.imp().session_handlers.borrow().is_empty());
    }
}
