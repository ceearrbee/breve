use adw::prelude::*;
use adw::subclass::prelude::*;

use super::Preferences;
use crate::dialogs::sidebar_window::visible_pages;

const ACCOUNT_PAGES: [&str; 3] = ["account", "devices", "encryption"];

fn names(prefs: &Preferences) -> Vec<String> {
    visible_pages(&prefs.imp().stack)
        .iter()
        .map(|page| page.name().map(|name| name.to_string()).unwrap_or_default())
        .collect()
}

#[test]
fn account_pages_hidden_signed_out() {
    skip_without_gtk!();
    let prefs = Preferences::default();
    let names = names(&prefs);
    assert!(ACCOUNT_PAGES
        .iter()
        .all(|page| !names.iter().any(|name| name == page)));
    assert_eq!(names.first().map(String::as_str), Some("general"));
}

#[test]
fn account_pages_first_signed_in() {
    skip_without_gtk!();
    let prefs = Preferences::default();
    prefs.set_client(crate::test_support::offline_client());
    assert_eq!(names(&prefs)[..3], ACCOUNT_PAGES);
    assert!(prefs.imp().sidebar_list.row_at_index(0).is_some());
}

#[test]
fn show_page_opens_account_page() {
    skip_without_gtk!();
    let prefs = Preferences::default();
    prefs.set_client(crate::test_support::offline_client());
    prefs.show_page("encryption");
    let shown = prefs.imp().stack.visible_child_name();
    assert_eq!(shown.as_deref(), Some("encryption"));
}

#[test]
fn sidebar_names_parts_signed_in() {
    skip_without_gtk!();
    let prefs = Preferences::default();
    let list = prefs.imp().sidebar_list.get();
    let header = |index: i32| list.row_at_index(index).and_then(|row| row.header());
    assert!(header(0).is_none(), "no headers before sign-in");
    prefs.set_client(crate::test_support::offline_client());
    assert!(header(0).is_some());
    assert!(header(1).is_none());
    assert!(header(3).is_some(), "app section header");
}

#[test]
fn account_page_loads_when_shown() {
    skip_without_gtk!();
    let prefs = Preferences::default();
    prefs.set_client(crate::test_support::offline_client());
    let page = prefs.imp().account_page.get();
    assert!(!page.loaded(), "Appearance shows first");
    prefs.show_page("devices");
    assert!(page.loaded());
}

#[test]
fn window_focus_ends_browser_wait() {
    skip_without_gtk!();
    let page = crate::account_settings::AccountPages::default();
    page.imp().awaiting_browser.set(true);
    page.window_active(false);
    assert!(page.imp().awaiting_browser.get());
    page.window_active(true);
    assert!(!page.imp().awaiting_browser.get());
}

#[test]
fn sign_out_closes_session_settings() {
    skip_without_gtk!();
    let prefs = Preferences::default();
    prefs.set_client(crate::test_support::offline_client());
    prefs.present();
    crate::support::one_window::remember("settings", &prefs);
    super::close_signed_in();
    assert!(!prefs.is_visible());
    let before = Preferences::default();
    before.present();
    crate::support::one_window::remember("settings", &before);
    super::close_signed_in();
    assert!(before.is_visible(), "window stays before sign-in");
    before.destroy();
}
