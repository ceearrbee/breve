//! Homeserver row of Diagnostics, from `crate::matrix::homeserver_facts`.
//! It shows the unstable features Breve reads and the endpoints the server didn't serve this run.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::Client;

use super::Preferences;

impl Preferences {
    pub(super) fn add_homeserver_row(&self, client: &Client) {
        let imp = self.imp();
        if imp.homeserver_row.borrow().is_some() {
            return;
        }
        let row = adw::ExpanderRow::builder()
            .title(gettextrs::gettext("Homeserver"))
            .build();
        let group = imp
            .platform_limits_row
            .ancestor(adw::PreferencesGroup::static_type())
            .and_downcast::<adw::PreferencesGroup>();
        let Some(group) = group else {
            return;
        };
        group.add(&row);
        imp.homeserver_row.replace(Some(row.clone()));
        let client = client.clone();
        crate::support::widgets::on_tokio_ok(
            &row,
            async move { crate::matrix::homeserver_facts(&client).await },
            |row, facts| {
                for (title, value) in lines(&facts) {
                    let line = adw::ActionRow::builder()
                        .title(title)
                        .subtitle(glib::markup_escape_text(&value))
                        .subtitle_selectable(true)
                        .build();
                    line.add_css_class("property");
                    row.add_row(&line);
                }
            },
        );
    }
}

fn lines(facts: &crate::matrix::HomeserverFacts) -> Vec<(String, String)> {
    let list = |items: &[String]| {
        if items.is_empty() {
            gettextrs::gettext("None")
        } else {
            items.join(", ")
        }
    };
    let missing: Vec<String> = facts
        .not_served
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    vec![
        (
            gettextrs::gettext("Address"),
            facts.homeserver_base_url.clone(),
        ),
        (gettextrs::gettext("Matrix versions"), list(&facts.versions)),
        (
            gettextrs::gettext("Supported features"),
            list(&facts.features),
        ),
        (gettextrs::gettext("Not supported"), list(&missing)),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_list_reads_as_none() {
        let facts = crate::matrix::HomeserverFacts {
            homeserver_base_url: "https://h/".to_owned(),
            versions: vec!["v1.11".to_owned(), "v1.12".to_owned()],
            features: Vec::new(),
            not_served: vec!["timestamp_to_event"],
        };
        let lines = super::lines(&facts);
        assert_eq!(lines[1].1, "v1.11, v1.12");
        assert_eq!(lines[2].1, "None");
        assert_eq!(lines[3].1, "timestamp_to_event");
    }
}
