use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomSettingsWindow;

fn titles(window: &RoomSettingsWindow) -> Vec<String> {
    let pages = window.imp().stack.pages();
    crate::support::list_model::items::<adw::ViewStackPage>(&pages)
        .filter_map(|page| page.title().map(|title| title.to_string()))
        .collect()
}

#[test]
fn room_settings_has_five_pages() {
    skip_without_gtk!();
    let window = RoomSettingsWindow::default();
    assert_eq!(
        titles(&window),
        [
            "General",
            "Access and Moderation",
            "Notifications",
            "Look and Reading",
            "People and Permissions",
        ]
    );
}

#[test]
fn settings_search_lists_matching_row() {
    skip_without_gtk!();
    let window = RoomSettingsWindow::default();
    let imp = window.imp();
    imp.settings_search.set_text("text size");
    imp.settings_search
        .emit_by_name::<()>("search-changed", &[]);
    assert!(imp.search_results.property::<bool>("visible"));
    assert!(!imp.sidebar_list.property::<bool>("visible"));
    let first = imp
        .search_results
        .row_at_index(0)
        .and_downcast::<adw::ActionRow>()
        .expect("a result");
    assert_eq!(first.title(), "Text size in this room");
    assert_eq!(first.subtitle().as_deref(), Some("Look and Reading"));
}

#[test]
fn moderation_groups_stay_last() {
    skip_without_gtk!();
    let window = RoomSettingsWindow::default();
    let imp = window.imp();
    imp.moderation_shown.set(false);
    let group = adw::PreferencesGroup::new();
    imp.access_page.add(&group);
    imp.moderation_groups.replace(vec![group.clone()]);
    let access = adw::PreferencesGroup::new();
    let at = super::group_index(&imp.access_page, &group).expect("on the page");
    imp.access_page.insert(&access, at);
    assert_eq!(super::group_index(&imp.access_page, &access), Some(at));
    assert_eq!(
        super::group_index(&imp.access_page, &group),
        Some(at + 1),
        "moderation groups stay last"
    );
}
