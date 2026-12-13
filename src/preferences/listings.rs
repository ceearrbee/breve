//! Room listings group of the Privacy page: one switch per public room listing in Join a Room,
//! plus bridge search. An off listing is removed from that dialog's server menu.

use adw::prelude::*;

pub(super) fn fill(group: &adw::PreferencesGroup) {
    let bridges = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Look for bridges before you join"))
        .subtitle(gettextrs::gettext(
            "Lists public room bridges from your homeserver without member messages",
        ))
        .build();
    crate::support::widgets::connect_key_row(&bridges, crate::settings::DIRECTORY_FIND_BRIDGES);
    group.add(&bridges);
    let off = crate::settings::directory_listings_off();
    for listing in crate::domain::directory_servers::listings() {
        let row = adw::SwitchRow::builder()
            .title(gettextrs::gettext(listing.title))
            .subtitle(format!(
                "{} · {}",
                gettextrs::gettext(listing.about),
                listing.server
            ))
            .active(!off.iter().any(|server| server == listing.server))
            .build();
        let server = listing.server;
        row.connect_active_notify(move |row| {
            crate::settings::set_directory_listing(server, row.is_active());
        });
        group.add(&row);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn group_has_switch_per_listing() {
        skip_without_gtk!();
        let group = adw::PreferencesGroup::new();
        super::fill(&group);
        let mut count = 0;
        let mut child = gtk::prelude::WidgetExt::first_child(&group);
        while let Some(widget) = child {
            count += count_switches(&widget);
            child = gtk::prelude::WidgetExt::next_sibling(&widget);
        }
        assert_eq!(
            count,
            crate::domain::directory_servers::listings().len() + 1
        );
    }

    fn count_switches(widget: &gtk::Widget) -> usize {
        use gtk::prelude::*;
        let own = usize::from(widget.is::<adw::SwitchRow>());
        let mut total = own;
        let mut child = widget.first_child();
        while let Some(current) = child {
            total += count_switches(&current);
            child = current.next_sibling();
        }
        total
    }
}
