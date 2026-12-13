//! Text of the export dialog that depends on state: progress, result and failure reason.

use crate::matrix::{
    ExportCap, ExportFailure, ExportPackaging, ExportSnapshot, ExportStage, ExportSummary,
};
use crate::support::i18n::ngettext;

pub(super) fn stage_title(stage: ExportStage) -> String {
    match stage {
        ExportStage::Reading => gettextrs::gettext("Reading the messages"),
        ExportStage::Downloading => gettextrs::gettext("Downloading the files"),
    }
}

pub(super) fn messages_read(count: usize) -> String {
    gettextrs::gettext("{n} read").replace("{n}", &count.to_string())
}

/// For example "34 of 120 · 82.0 MB".
pub(super) fn files_line(snapshot: &ExportSnapshot) -> String {
    gettextrs::gettext("{done} of {total} · {size}")
        .replace("{done}", &snapshot.files_done.to_string())
        .replace("{total}", &snapshot.files_total.to_string())
        .replace("{size}", &glib::format_size(snapshot.bytes_done))
}

pub(super) fn cap_label(cap: ExportCap) -> String {
    match cap {
        ExportCap::Mb25 => gettextrs::gettext("25 MB"),
        ExportCap::Mb100 => gettextrs::gettext("100 MB"),
        ExportCap::None => gettextrs::gettext("No limit"),
    }
}

pub(super) fn packaging_subtitle(packaging: ExportPackaging) -> String {
    match packaging {
        ExportPackaging::PageAndFolder => gettextrs::gettext("A page with a folder beside it"),
        ExportPackaging::OnePage => gettextrs::gettext("Each file is embedded in the page"),
        ExportPackaging::Zip => gettextrs::gettext("The page and its folder in one ZIP file"),
    }
}

/// A notification body is parsed as markup and needs escaping. A room name in the file name stays
/// plain text.
pub(super) fn notice_body(body: &str) -> String {
    glib::markup_escape_text(body).into()
}

/// `page` is the saved file's name and `folder` is the folder's name.
pub(super) fn result_body(
    summary: &ExportSummary,
    page: &str,
    folder: Option<&str>,
    cap: ExportCap,
) -> String {
    let messages = ngettext("{n} message", "{n} messages", summary.messages);
    let files = ngettext("{n} file", "{n} files", summary.files);
    let template = match (summary.files, folder) {
        (0, _) => gettextrs::gettext("{messages} saved in “{page}”."),
        (_, Some(_)) => gettextrs::gettext(
            "{messages} and {files} saved in “{page}” and the folder “{folder}”.",
        ),
        (_, None) => gettextrs::gettext("{messages} and {files} saved in “{page}”."),
    };
    // Fill all keys in one pass, so a page or folder name that contains a key stays as it is.
    let mut body = crate::support::i18n::fill(
        &template,
        &[
            ("{messages}", &messages),
            ("{files}", &files),
            ("{page}", page),
            ("{folder}", folder.unwrap_or_default()),
        ],
    );
    if summary.over_cap > 0 {
        body.push(' ');
        body.push_str(
            &ngettext(
                "{n} file was larger than {cap} and stays a link.",
                "{n} files were larger than {cap} and stay links.",
                summary.over_cap,
            )
            .replace("{cap}", &cap_label(cap)),
        );
    }
    if summary.failed > 0 {
        body.push(' ');
        body.push_str(&ngettext(
            "{n} file didn't download and stays a link.",
            "{n} files didn't download and stay links.",
            summary.failed,
        ));
    }
    if summary.unsaved > 0 {
        body.push(' ');
        body.push_str(&ngettext(
            "{n} file was not saved and stays a link.",
            "{n} files were not saved and stay links.",
            summary.unsaved,
        ));
    }
    if summary.over_budget > 0 {
        body.push(' ');
        body.push_str(&ngettext(
            "{n} file didn't fit in the 100 MB page limit and stays a link.",
            "{n} files didn't fit in the 100 MB page limit and stay links.",
            summary.over_budget,
        ));
    }
    if !summary.complete {
        body.push(' ');
        body.push_str(&gettextrs::gettext(
            "The export stopped before it reached the room's first message.",
        ));
    }
    body
}

pub(super) fn failure_reason(failure: ExportFailure) -> String {
    match failure {
        ExportFailure::NoSpace => gettextrs::gettext(
            "There isn't enough space to save the export. Free up some space, or export fewer files.",
        ),
        ExportFailure::NoPermission => gettextrs::gettext(
            "Can't write to that folder. Select another folder.",
        ),
        ExportFailure::Network => gettextrs::gettext(
            "Can't connect to the homeserver. Check your connection and try again.",
        ),
        ExportFailure::Stopped => gettextrs::gettext(
            "Export stopped. Partial files were removed.",
        ),
        ExportFailure::Other => gettextrs::gettext(
            "Couldn't save the conversation. Try again or select another folder.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(messages: usize, files: usize, over_cap: usize, failed: usize) -> ExportSummary {
        ExportSummary {
            messages,
            complete: true,
            files,
            over_cap,
            failed,
            folder: None,
            ..ExportSummary::default()
        }
    }

    #[test]
    fn notice_body_escapes_room_name() {
        let body = result_body(
            &summary(2, 0, 0, 0),
            "A & <b>B</b>.html",
            None,
            ExportCap::None,
        );
        let notice = notice_body(&body);
        assert!(!notice.contains("<b>"), "{notice}");
        assert!(notice.contains("A &amp; &lt;b&gt;B"), "{notice}");
    }

    #[test]
    fn result_names_page_and_folder() {
        let body = result_body(
            &summary(3412, 118, 2, 0),
            "Apple.html",
            Some("Apple files"),
            ExportCap::Mb25,
        );
        assert_eq!(
            body,
            "3412 messages and 118 files saved in “Apple.html” and the folder “Apple files”. \
             2 files were larger than 25 MB and stay links."
        );
    }

    #[test]
    fn name_with_key_left_unchanged() {
        let body = result_body(
            &summary(1, 1, 0, 0),
            "{folder}.html",
            Some("{page} files"),
            ExportCap::None,
        );
        assert_eq!(
            body,
            "1 message and 1 file saved in “{folder}.html” and the folder “{page} files”."
        );
    }

    #[test]
    fn no_file_result_names_messages() {
        let body = result_body(&summary(1, 0, 0, 0), "Apple.md", None, ExportCap::None);
        assert_eq!(body, "1 message saved in “Apple.md”.");
        let one_page = result_body(&summary(2, 1, 0, 0), "Apple.html", None, ExportCap::None);
        assert_eq!(one_page, "2 messages and 1 file saved in “Apple.html”.");
    }

    #[test]
    fn over_cap_or_failed_counted() {
        let body = result_body(&summary(5, 0, 3, 1), "A.html", None, ExportCap::Mb100);
        assert!(body.contains("3 files were larger than 100 MB and stay links."));
        assert!(body.contains("1 file didn't download and stays a link."));
    }

    #[test]
    fn unsaved_and_over_budget_counted() {
        let mut result = summary(5, 1, 0, 0);
        result.unsaved = 2;
        result.over_budget = 1;
        let body = result_body(&result, "A.html", None, ExportCap::None);
        assert!(
            body.contains("2 files were not saved and stay links."),
            "{body}"
        );
        assert!(
            body.contains("1 file didn't fit in the 100 MB page limit and stays a link."),
            "{body}"
        );
    }

    #[test]
    fn partial_history_says_so() {
        let mut partial = summary(5, 0, 0, 0);
        partial.complete = false;
        let body = result_body(&partial, "A.txt", None, ExportCap::None);
        assert!(body.contains("before it reached"), "{body}");
    }

    #[test]
    fn files_line_counts_size() {
        let snapshot = ExportSnapshot {
            stage: ExportStage::Downloading,
            messages: 3412,
            files_total: 120,
            files_done: 34,
            bytes_done: 82_000_000,
        };
        assert_eq!(files_line(&snapshot), "34 of 120 · 82.0\u{a0}MB");
        assert_eq!(messages_read(3412), "3412 read");
    }

    #[test]
    fn each_failure_has_words() {
        let all = [
            ExportFailure::NoSpace,
            ExportFailure::NoPermission,
            ExportFailure::Network,
            ExportFailure::Stopped,
            ExportFailure::Other,
        ];
        let words: std::collections::HashSet<String> =
            all.iter().map(|failure| failure_reason(*failure)).collect();
        assert_eq!(words.len(), all.len());
        assert!(failure_reason(ExportFailure::NoSpace).contains("enough space"));
    }

    #[test]
    fn stage_and_choice_have_words() {
        assert_ne!(
            stage_title(ExportStage::Reading),
            stage_title(ExportStage::Downloading)
        );
        for packaging in [
            ExportPackaging::PageAndFolder,
            ExportPackaging::OnePage,
            ExportPackaging::Zip,
        ] {
            assert!(!packaging_subtitle(packaging).is_empty());
        }
        assert_eq!(cap_label(ExportCap::Mb25), "25 MB");
    }
}
