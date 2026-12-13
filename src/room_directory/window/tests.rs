use super::*;

#[test]
fn kept_size_never_below_minimum() {
    assert_eq!(kept_size(1200, 800), (1200, 800));
    assert_eq!(kept_size(100, 100), MIN_SIZE);
    assert_eq!(kept_size(200, 900), (MIN_SIZE.0, 900));
    assert_eq!(
        kept_size(900, 0),
        (900, DEFAULT_SIZE.1),
        "an axis never kept"
    );
}

#[test]
fn no_kept_size_is_default() {
    assert_eq!(kept_size(-1, -1), DEFAULT_SIZE);
    assert_eq!(kept_size(0, 0), DEFAULT_SIZE);
}

#[test]
fn wide_pane_reveals_narrow_collapses() {
    assert!(is_showing_all(true, false));
    assert!(is_showing_all(false, true));
    assert!(!is_showing_all(false, false));
}

#[test]
fn sign_out_closes_open_window() {
    skip_without_gtk!();
    let window = RoomDirectoryDialog::default();
    window.present();
    crate::support::one_window::remember(super::super::KEY, &window);
    close_open();
    assert!(!window.is_visible());
    assert!(crate::support::one_window::find::<RoomDirectoryDialog>(super::super::KEY).is_none());
}
