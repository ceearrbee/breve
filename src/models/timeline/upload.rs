//! Upload progress of a media echo, from the send queue (`enable_upload_progress`). The unit is
//! per mille, which keeps floats out of `GObject` properties.

use matrix_sdk::send_queue::AbstractProgress;
use matrix_sdk_ui::timeline::EventSendState;

/// Value for an echo with no upload progress: a text message, or a media echo that is waiting for
/// its first update.
pub(crate) const NO_UPLOAD: i32 = -1;

const FULL: i32 = 1000;
const WIDE_FULL: u128 = 1000;

/// A total of 0 means the size isn't known yet. The bar starts empty. The value
/// rounds down. 100% means done.
pub(crate) fn permille(progress: &AbstractProgress) -> i32 {
    if progress.total == 0 {
        return 0;
    }
    let wide = |count: usize| u128::try_from(count).unwrap_or(u128::MAX);
    let part = wide(progress.current.min(progress.total)) * WIDE_FULL;
    i32::try_from(part / wide(progress.total)).unwrap_or(FULL)
}

pub(crate) fn upload_permille(state: Option<&EventSendState>) -> i32 {
    match state {
        Some(EventSendState::NotSentYet {
            progress: Some(upload),
        }) => permille(&upload.progress),
        _ => NO_UPLOAD,
    }
}

/// A full bar means the upload is done and the row is waiting for the event.
pub(crate) fn is_uploading(permille: i32) -> bool {
    (0..FULL).contains(&permille)
}

pub(crate) fn is_showing_bar(status: super::SendStatus, permille: i32) -> bool {
    status == super::SendStatus::Sending && permille >= 0
}

pub(crate) fn fraction(permille: i32) -> f64 {
    f64::from(permille.clamp(0, FULL)) / f64::from(FULL)
}

pub(crate) fn percent(permille: i32) -> i32 {
    permille.clamp(0, FULL) / 10
}

/// The text beside the bar, such as "Sending 42%".
pub(crate) fn upload_label(permille: i32) -> String {
    // Keep the percent sign out of the string. A lone `%` fails the xgettext format check.
    gettextrs::gettext("Sending {percent}").replace("{percent}", &format!("{}%", percent(permille)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk_ui::timeline::MediaUploadProgress;

    fn progress(current: usize, total: usize) -> AbstractProgress {
        AbstractProgress { current, total }
    }

    fn sending(current: usize, total: usize) -> EventSendState {
        EventSendState::NotSentYet {
            progress: Some(MediaUploadProgress {
                index: 0,
                progress: progress(current, total),
            }),
        }
    }

    #[test]
    fn permille_is_fraction_sent() {
        assert_eq!(permille(&progress(0, 10)), 0);
        assert_eq!(permille(&progress(1, 4)), 250);
        assert_eq!(permille(&progress(10, 10)), 1000);
    }

    #[test]
    fn permille_rounds_down_until_done() {
        assert_eq!(permille(&progress(9999, 10_000)), 999);
        assert_eq!(percent(999), 99);
    }

    #[test]
    fn unknown_size_gives_empty_bar() {
        assert_eq!(permille(&progress(0, 0)), 0);
        assert_eq!(permille(&progress(5, 0)), 0);
    }

    #[test]
    fn count_over_total_caps_bar() {
        assert_eq!(permille(&progress(30, 10)), 1000);
    }

    #[test]
    fn largest_file_does_not_overflow() {
        assert_eq!(permille(&progress(usize::MAX, usize::MAX)), 1000);
        assert_eq!(permille(&progress(usize::MAX / 2, usize::MAX)), 499);
    }

    #[test]
    fn in_flight_echo_has_upload() {
        assert_eq!(upload_permille(Some(&sending(1, 2))), 500);
        assert_eq!(
            upload_permille(Some(&EventSendState::NotSentYet { progress: None })),
            NO_UPLOAD
        );
        assert_eq!(upload_permille(None), NO_UPLOAD);
        let sent = EventSendState::Sent {
            event_id: matrix_sdk::ruma::event_id!("$a:example.org").to_owned(),
        };
        assert_eq!(upload_permille(Some(&sent)), NO_UPLOAD);
    }

    #[test]
    fn upload_idle_full_or_absent() {
        assert!(is_uploading(0));
        assert!(is_uploading(999));
        assert!(!is_uploading(1000));
        assert!(!is_uploading(NO_UPLOAD));
    }

    #[test]
    fn bar_only_for_uploading_send() {
        use super::super::SendStatus;
        assert!(is_showing_bar(SendStatus::Sending, 0));
        assert!(is_showing_bar(SendStatus::Sending, 1000));
        assert!(!is_showing_bar(SendStatus::Sending, NO_UPLOAD));
        assert!(!is_showing_bar(SendStatus::None, 500));
        assert!(!is_showing_bar(SendStatus::FailedRecoverable, 500));
        assert!(!is_showing_bar(SendStatus::FailedPermanent, 500));
    }

    #[test]
    fn fraction_percent_stay_in_range() {
        assert!((fraction(250) - 0.25).abs() < f64::EPSILON);
        assert!(fraction(NO_UPLOAD).abs() < f64::EPSILON);
        assert!((fraction(5000) - 1.0).abs() < f64::EPSILON);
        assert_eq!(percent(NO_UPLOAD), 0);
        assert_eq!(percent(5000), 100);
        assert_eq!(percent(425), 42);
    }

    #[test]
    fn label_names_percent() {
        assert_eq!(upload_label(425), "Sending 42%");
        assert_eq!(upload_label(0), "Sending 0%");
    }
}
