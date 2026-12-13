//! Account notification defaults on the Notifications page.
//! Each write reloads the rules, which restores the row after a rejection.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::Preferences;

impl Preferences {
    pub(super) fn connect_notify_rules(&self) {
        let imp = self.imp();
        if imp.rules_wired.replace(true) {
            return;
        }
        for (row, direct) in [
            (&imp.direct_default_row, true),
            (&imp.rooms_default_row, false),
        ] {
            row.connect_selected_notify(weak!(self as prefs, move |row| {
                let all = row.selected() == 0;
                prefs.write_rule(move |client| async move {
                    crate::matrix::set_notification_default(&client, direct, all).await
                });
            }));
        }
        self.add_category_rows();
        for (row, room) in [
            (&imp.user_mentions_row, false),
            (&imp.room_mentions_row, true),
        ] {
            row.connect_active_notify(weak!(self as prefs, move |row| {
                let enabled = row.is_active();
                prefs.write_rule(move |client| async move {
                    crate::matrix::set_mention_notifications(&client, room, enabled).await
                });
            }));
        }
    }

    pub(super) fn refresh_notify_rules(&self) {
        let Some(client) = self.client() else {
            return;
        };
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::notification_defaults(&client).await },
            |prefs, defaults| {
                let imp = prefs.imp();
                imp.seeding_rules.set(true);
                imp.direct_default_row
                    .set_selected(u32::from(!defaults.direct_all));
                imp.rooms_default_row
                    .set_selected(u32::from(!defaults.rooms_all));
                imp.user_mentions_row.set_active(defaults.user_mentions);
                imp.room_mentions_row.set_active(defaults.room_mentions);
                imp.seeding_rules.set(false);
                imp.notify_rules_group.set_visible(true);
            },
        );
        self.refresh_category_rows();
    }

    fn add_category_rows(&self) {
        let imp = self.imp();
        let mut rows = Vec::new();
        for category in crate::matrix::NotificationCategory::ALL {
            let (title, subtitle) = category_words(category);
            let row = adw::SwitchRow::builder()
                .title(title)
                .subtitle(subtitle)
                .visible(false)
                .build();
            row.connect_active_notify(weak!(self as prefs, move |row| {
                let notify = row.is_active();
                prefs.write_rule(move |client| async move {
                    crate::matrix::set_notification_category(&client, category, notify).await
                });
            }));
            imp.notify_rules_group.add(&row);
            rows.push((category, row));
        }
        imp.category_rows.replace(rows);
    }

    // A rule the homeserver lacks has its row hidden.
    fn refresh_category_rows(&self) {
        let Some(client) = self.client() else {
            return;
        };
        let rows = self.imp().category_rows.borrow().clone();
        for (category, row) in rows {
            let client = client.clone();
            crate::support::widgets::on_tokio_ok(
                self,
                async move { crate::matrix::notification_category_on(&client, category).await },
                move |prefs, on| {
                    prefs.imp().seeding_rules.set(true);
                    row.set_visible(on.is_some());
                    row.set_active(on.unwrap_or(false));
                    prefs.imp().seeding_rules.set(false);
                },
            );
        }
    }

    fn write_rule<F, Fut>(&self, op: F)
    where
        F: FnOnce(matrix_sdk::Client) -> Fut + 'static,
        Fut: std::future::Future<Output = Result<(), String>> + Send + 'static,
    {
        if self.imp().seeding_rules.get() {
            return;
        }
        let Some(client) = self.client() else {
            return;
        };
        // A stopped write was told already. The refresh resets the switch either way.
        crate::support::widgets::on_tokio(self, op(client), |prefs, result| {
            if let Ok(Err(error)) = result {
                tracing::warn!(%error, "failed to change notification rule");
                crate::support::widgets::toast_near(
                    prefs,
                    &gettextrs::gettext("Couldn't update notification rule"),
                );
            }
            prefs.refresh_notify_rules();
        });
    }
}

fn category_words(category: crate::matrix::NotificationCategory) -> (String, String) {
    use crate::matrix::NotificationCategory as C;
    use gettextrs::gettext;
    match category {
        C::Invites => (
            gettext("Invites"),
            gettext("An invite to a room or conversation"),
        ),
        C::Calls => (gettext("Calls"), gettext("Room calls")),
        C::Edits => (
            gettext("Edits"),
            gettext("An edit to a message that was sent earlier"),
        ),
        C::Notices => (gettext("Bot messages"), gettext("A notice sent by a bot")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn event_kinds_have_unique_text() {
        let titles: std::collections::HashSet<String> = crate::matrix::NotificationCategory::ALL
            .into_iter()
            .map(|category| super::category_words(category).0)
            .collect();
        assert_eq!(titles.len(), crate::matrix::NotificationCategory::ALL.len());
    }
}
