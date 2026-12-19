//! Previous revisions of an edited message, read from the SDK's local cache without a request.
//! Edits this device never saw aren't shown.

use adw::prelude::*;
use matrix_sdk_ui::timeline::TimelineEventItemId;

use crate::matrix::{CommandSender, EditRevision, TimelineCommand};
use crate::new_conversation::{form_window, set_page};

pub(crate) fn present_edit_history(
    parent: &impl IsA<gtk::Widget>,
    commands: &CommandSender,
    event_id: &str,
) {
    let window = form_window(&gettextrs::gettext("Edit History"));
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    page.add(&group);
    set_page(&window, &page);
    window.present(Some(parent));

    let Ok(id) = matrix_sdk::ruma::EventId::parse(event_id) else {
        not_loaded(&group);
        return;
    };
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
    if commands
        .send(TimelineCommand::EditHistory {
            id: TimelineEventItemId::EventId(id),
            reply: reply_tx,
        })
        .is_err()
    {
        not_loaded(&group);
        return;
    }

    glib::spawn_future_local(glib::clone!(
        #[weak]
        window,
        #[weak]
        group,
        async move {
            // A closed chat drops the sender. No answer doesn't mean there are no edits.
            match reply_rx.await {
                Ok(revisions) => fill(&window, &group, &revisions),
                Err(_) => not_loaded(&group),
            }
        }
    ));
}

fn not_loaded(group: &adw::PreferencesGroup) {
    group.add(
        &adw::ActionRow::builder()
            .title(gettextrs::gettext("Couldn't Load the Edit History"))
            .build(),
    );
}

fn fill(window: &adw::Dialog, group: &adw::PreferencesGroup, revisions: &[EditRevision]) {
    window.set_title(&title_for(revisions.len()));
    if revisions.len() < 2 {
        // One revision is the original message, and none means this device lacks the message.
        group.add(
            &adw::ActionRow::builder()
                .title(gettextrs::gettext("This message hasn't been edited"))
                .build(),
        );
        return;
    }
    for (position, revision) in revisions.iter().enumerate() {
        let before = position
            .checked_sub(1)
            .and_then(|before| revisions.get(before));
        let title = match before {
            Some(before) => diff_markup(&before.body, &revision.body),
            None => glib::markup_escape_text(&revision.body).to_string(),
        };
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(subtitle_for(position, revision))
            .title_lines(0)
            .build();
        // Diff marks are visual, so a screen reader needs the change spoken.
        if let Some(before) = before {
            row.upcast_ref::<gtk::Widget>().update_property(&[
                gtk::accessible::Property::Description(&diff_spoken(&before.body, &revision.body)),
            ]);
        }
        row.add_css_class("property");
        group.add(&row);
    }
}

// A diff of long, unrelated revisions falls back to a coarser one instead of holding the UI.
fn diff_config() -> similar::TextDiffConfig {
    let mut config = similar::TextDiff::configure();
    config.deadline(std::time::Instant::now() + std::time::Duration::from_millis(200));
    config
}

/// What a screen reader says: the added parts, then the removed parts.
pub(super) fn diff_spoken(before: &str, after: &str) -> String {
    use similar::ChangeTag;
    let one_line = !before.contains('\n') && !after.contains('\n');
    let diff = if one_line {
        diff_config().diff_words(before, after)
    } else {
        diff_config().diff_lines(before, after)
    };
    let parts = |tag: ChangeTag| -> Vec<String> {
        diff.iter_all_changes()
            .filter(|change| change.tag() == tag)
            .map(|change| change.value().trim().to_owned())
            .filter(|part| !part.is_empty())
            .collect()
    };
    let (added, removed) = (parts(ChangeTag::Insert), parts(ChangeTag::Delete));
    let mut spoken = Vec::new();
    if !added.is_empty() {
        spoken.push(gettextrs::gettext("Added: {parts}.").replace("{parts}", &added.join(", ")));
    }
    if !removed.is_empty() {
        spoken
            .push(gettextrs::gettext("Removed: {parts}.").replace("{parts}", &removed.join(", ")));
    }
    if spoken.is_empty() {
        return gettextrs::gettext("No change to the text.");
    }
    spoken.join(" ")
}

// Longest unchanged run of lines a diff shows whole.
const UNCHANGED_SHOWN: usize = 3;

/// Added text is bold and underlined, removed text struck through and dim, which keeps marks from
/// relying on color. One line compares words, several compare lines, and a long unchanged run is
/// a count.
pub(super) fn diff_markup(before: &str, after: &str) -> String {
    use similar::ChangeTag;
    let one_line = !before.contains('\n') && !after.contains('\n');
    // Each line ends with a newline. A last line without one would otherwise show as a change.
    let ended = |text: &str| {
        if text.ends_with('\n') {
            text.to_owned()
        } else {
            format!("{text}\n")
        }
    };
    let (before_lines, after_lines) = (ended(before), ended(after));
    let diff = if one_line {
        diff_config().diff_words(before, after)
    } else {
        diff_config().diff_lines(before_lines.as_str(), after_lines.as_str())
    };
    let mut out = String::new();
    let mut same: Vec<String> = Vec::new();
    for change in diff.iter_all_changes() {
        let text = glib::markup_escape_text(change.value()).to_string();
        let open = match change.tag() {
            ChangeTag::Equal => {
                same.push(text);
                continue;
            }
            ChangeTag::Insert => "<span underline=\"single\" weight=\"bold\">",
            ChangeTag::Delete => "<span strikethrough=\"true\" fgalpha=\"55%\">",
        };
        out.push_str(&unchanged_run(&same, one_line));
        same.clear();
        out.push_str(open);
        out.push_str(&text);
        out.push_str("</span>");
    }
    out.push_str(&unchanged_run(&same, one_line));
    // Strip the break the comparison added, even inside the last mark.
    let out = out.trim_end_matches('\n');
    match out.strip_suffix("\n</span>") {
        Some(head) => format!("{head}</span>"),
        None => out.to_owned(),
    }
}

// A run of lines over `UNCHANGED_SHOWN` becomes a count, unless the text is one line.
fn unchanged_run(same: &[String], one_line: bool) -> String {
    if same.len() <= UNCHANGED_SHOWN || one_line {
        return same.concat();
    }
    let count = same.len();
    let line = gettextrs::ngettext(
        "{count} unchanged line",
        "{count} unchanged lines",
        u32::try_from(count).unwrap_or(u32::MAX),
    )
    .replace("{count}", &count.to_string());
    format!("<i>{}</i>\n", glib::markup_escape_text(&line))
}

fn title_for(revisions: usize) -> String {
    let history = gettextrs::gettext("Edit History");
    if revisions < 2 {
        history
    } else {
        // The first revision is the message as sent.
        format!("{history} ({})", revisions - 1)
    }
}

fn subtitle_for(position: usize, revision: &EditRevision) -> String {
    let when = revision
        .ms
        .map(crate::support::time::format_full)
        .filter(|full| !full.is_empty())
        .unwrap_or_default();
    if position == 0 {
        let sent = gettextrs::gettext("Original message");
        if when.is_empty() {
            sent
        } else {
            format!("{sent} · {when}")
        }
    } else {
        when
    }
}

#[cfg(test)]
mod tests {
    use super::{diff_markup, diff_spoken, subtitle_for, title_for, unchanged_run};

    #[test]
    fn unrelated_long_edit_diffs_quickly() {
        let words = |lead: &str| {
            (0..30_000)
                .map(|i| format!("{lead}{i}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let (before, after) = (words("a"), words("b"));
        let start = std::time::Instant::now();
        diff_markup(&before, &after);
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn diff_speech_names_changes() {
        assert_eq!(
            diff_spoken("see you at noon", "see you at one"),
            "Added: one. Removed: noon."
        );
        assert_eq!(diff_spoken("a", "a b"), "Added: b.");
        assert_eq!(diff_spoken("a\nb\n", "a\n"), "Removed: b.");
        assert_eq!(diff_spoken("same", "same"), "No change to the text.");
    }

    #[test]
    fn changed_word_marked_rest_plain() {
        let markup = diff_markup("see you at noon", "see you at one");
        assert!(markup.starts_with("see you at "), "{markup}");
        assert!(markup.contains("strikethrough=\"true\" fgalpha=\"55%\">noon</span>"));
        assert!(markup.contains("underline=\"single\" weight=\"bold\">one</span>"));
        assert!(
            gtk::pango::parse_markup(&markup, '\0').is_ok(),
            "valid markup"
        );
    }

    #[test]
    fn markup_in_message_is_text() {
        let markup = diff_markup("a <b>", "a <b> & c");
        assert!(markup.contains("&lt;b&gt;") && markup.contains("&amp;"));
        assert!(gtk::pango::parse_markup(&markup, '\0').is_ok());
    }

    #[test]
    fn unchanged_line_run_collapses() {
        let before = "one\ntwo\nthree\nfour\nfive\nsix";
        let after = "one\ntwo\nthree\nfour\nfive\nseven";
        let markup = diff_markup(before, after);
        assert!(markup.contains("5 unchanged lines"), "{markup}");
        assert!(markup.contains("seven") && markup.contains("six"));
        assert!(!markup.contains("three"));
        let short = diff_markup("a\nb", "a\nc");
        assert!(short.starts_with("a\n"), "a short run stays: {short}");
        let added = diff_markup("a\nb", "a\nb\nc");
        assert!(
            !added.contains("strikethrough"),
            "no strikethrough: {added}"
        );
        assert!(added.ends_with(">c</span>"), "no trailing blank: {added}");
    }

    #[test]
    fn long_run_becomes_count() {
        let run: Vec<String> = ["a\n", "b\n", "c\n", "d\n"].map(str::to_owned).to_vec();
        assert_eq!(unchanged_run(&run, false), "<i>4 unchanged lines</i>\n");
        assert_eq!(unchanged_run(&run[..3], false), "a\nb\nc\n");
        assert_eq!(unchanged_run(&run, true), "a\nb\nc\nd\n");
        assert_eq!(unchanged_run(&[], false), "");
    }

    use crate::matrix::EditRevision;

    #[test]
    fn unedited_message_shows_no_count() {
        assert_eq!(title_for(0), "Edit History");
        assert_eq!(title_for(1), "Edit History");
    }

    #[test]
    fn count_is_number_of_edits() {
        assert_eq!(title_for(2), "Edit History (1)");
        assert_eq!(title_for(4), "Edit History (3)");
    }

    #[test]
    fn first_revision_is_original_message() {
        let revision = EditRevision {
            body: "hello".to_owned(),
            ms: None,
        };
        assert_eq!(subtitle_for(0, &revision), "Original message");
        assert_eq!(subtitle_for(1, &revision), "");
    }
}
