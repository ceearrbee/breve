//! Placeholder control for an image that is hidden, failed or waiting on the homeserver.

use adw::prelude::*;
use adw::subclass::prelude::*;

// Hidden takes priority over failed: clicking a hidden image shows it.
#[test]
fn missing_image_notice_names_cause() {
    use crate::chat::media::missing_notice;

    assert!(missing_notice(false, false, false).is_none(), "it shows");
    let hidden = missing_notice(true, false, false).expect("a hidden image");
    assert_eq!(hidden.label, "Show Image");
    assert_eq!(
        missing_notice(true, true, true)
            .expect("hidden and failed")
            .label,
        hidden.label
    );
    let failed = missing_notice(false, true, false).expect("a failed image");
    let deferred = missing_notice(false, false, true).expect("a deferred image");
    assert_ne!(failed.label, hidden.label);
    assert_ne!(failed.label, deferred.label);
}

#[test]
fn hidden_video_says_show_video() {
    use crate::chat::media::{hidden_video_notice, missing_notice};

    let video = hidden_video_notice();
    assert_eq!(video.label, "Show Video");
    assert_ne!(
        video.label,
        missing_notice(true, false, false)
            .expect("a hidden image")
            .label
    );
    assert!(video.tooltip.contains("Click to show"));
}

#[test]
fn hidden_image_shows_button() {
    skip_without_gtk!();
    let item = super::item_of(crate::models::ItemKind::Message);
    let row = super::row_for(&item);
    let imp = row.imp();

    item.set_media_hidden(true);
    assert!(imp.extras().media_retry.is_visible());
    assert_eq!(imp.extras().media_retry_content.label(), "Show Image");
    assert!(!imp.extras().media_clamp.is_visible());

    item.set_media_hidden(false);
    assert!(!imp.extras().media_retry.is_visible());
}
