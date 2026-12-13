//! The All-tabs button at the end of a tab strip. libadwaita draws the tab count on it.

use adw::prelude::*;

pub(crate) fn all_tabs_button(view: &adw::TabView, overview: &adw::TabOverview) -> adw::TabButton {
    let button = adw::TabButton::builder()
        .view(view)
        .tooltip_text(gettextrs::gettext("All tabs"))
        .build();
    // The accessible name includes the count, in place of the button's label.
    let name = |button: &adw::TabButton, view: &adw::TabView| {
        let count = u32::try_from(view.n_pages()).unwrap_or(u32::MAX);
        button
            .upcast_ref::<gtk::Widget>()
            .update_property(&[gtk::accessible::Property::Label(&all_tabs_name(count))]);
    };
    name(&button, view);
    view.connect_n_pages_notify(weak!(button, move |view| name(&button, view)));
    button.connect_clicked(weak!(overview, move |_| overview.set_open(true)));
    button
}

fn all_tabs_name(count: u32) -> String {
    gettextrs::ngettext("All tabs: {n} tab", "All tabs: {n} tabs", count)
        .replace("{n}", &count.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_says_how_many_tabs() {
        assert_eq!(all_tabs_name(1), "All tabs: 1 tab");
        assert_eq!(all_tabs_name(3), "All tabs: 3 tabs");
    }

    #[test]
    fn all_tabs_button_no_overlay() {
        skip_without_gtk!();
        let view = adw::TabView::new();
        let overview = adw::TabOverview::new();
        let button = all_tabs_button(&view, &overview);
        assert_eq!(button.view().as_ref(), Some(&view));
        assert!(button.parent().is_none());
        assert_eq!(button.tooltip_text().as_deref(), Some("All tabs"));
    }
}
