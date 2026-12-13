//! Startup dialog after a run that ended in a panic. It shows the log path and offers to copy
//! the diagnostics for a problem report.

use super::*;

pub(super) fn crash_copy(log: Option<&std::path::Path>) -> (String, String) {
    let heading = gettextrs::gettext("Breve stopped because of an error");
    let mut body = gettextrs::gettext(
        "To report the problem, copy the diagnostics and send them with a description of what you did. They contain no message content.",
    );
    if let Some(log) = log {
        body.push_str("\n\n");
        body.push_str(&log.display().to_string());
    }
    (heading, body)
}

/// Returns true if it showed the dialog.
pub(super) fn notice_crash(window: &MatrixClientWindow) -> bool {
    if !crate::logging::crash::take() {
        return false;
    }
    let log = crate::logging::previous_log_file_path();
    let (heading, body) = crash_copy(log.as_deref());
    let dialog = crate::support::widgets::alert(
        Some(&heading),
        Some(&body),
        &[
            ("close", &gettextrs::gettext("Close")),
            ("copy", &gettextrs::gettext("Copy Diagnostics")),
        ],
    );
    dialog.set_response_appearance("copy", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("copy"));
    dialog.connect_response(
        Some("copy"),
        weak!(window, move |_, _| copy_diagnostics(&window, log.clone())),
    );
    dialog.present(Some(window));
    true
}

fn copy_diagnostics(window: &MatrixClientWindow, log: Option<std::path::PathBuf>) {
    let memory = crate::support::metrics::diagnostics_line();
    let text = crate::support::runtime::spawn_blocking_tokio(move || {
        crate::logging::diagnostics::report(&memory, log.as_deref())
    });
    crate::support::widgets::when_ready(window, text, |window, text| {
        let Ok(text) = text else {
            return;
        };
        window.clipboard().set_text(&text);
        window.toast(&gettextrs::gettext("Diagnostics copied to clipboard"));
    });
}

#[cfg(test)]
mod tests {
    use super::crash_copy;

    #[test]
    fn dialog_shows_log_path() {
        let path = std::path::Path::new("/home/u/.cache/breve/logs/breve.1.log");
        let (heading, body) = crash_copy(Some(path));
        assert!(heading.contains("error"));
        assert!(body.contains("breve.1.log"));
        assert!(body.contains("no message content"));
        let (_, alone) = crash_copy(None);
        assert!(!alone.contains('/'));
    }
}
