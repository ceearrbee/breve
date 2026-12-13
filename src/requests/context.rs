//! Context text for a request and the rows that show it.
//! The wording is pure, so each surface words a fact the same way.

use adw::prelude::*;

use crate::matrix::RoomSummary;

/// `None` if no joined space holds the room.
pub(crate) fn spaces_label(names: &[String]) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    Some(
        gettextrs::ngettext("In this space: {names}", "In these spaces: {names}", {
            u32::try_from(names.len()).unwrap_or(u32::MAX)
        })
        .replace("{names}", &names.join(", ")),
    )
}

/// In display order. Empty facts are left out, so a room with no topic shows no empty row.
pub(crate) fn summary_lines(summary: &RoomSummary) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let topic = summary.topic.trim();
    if !topic.is_empty() {
        lines.push((gettextrs::gettext("Topic"), topic.to_owned()));
    }
    lines.push((
        gettextrs::gettext("People"),
        crate::domain::counts::members(summary.members),
    ));
    lines.push((
        gettextrs::gettext("Who can join"),
        summary.join_rule.label(),
    ));
    lines.push((
        gettextrs::gettext("Kind"),
        if summary.is_space {
            gettextrs::gettext("Space")
        } else if summary.encrypted {
            gettextrs::gettext("An encrypted room")
        } else {
            gettextrs::gettext("Room")
        },
    ));
    lines
}

pub(crate) fn fact_row(title: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(title))
        .subtitle(glib::markup_escape_text(value))
        .subtitle_lines(4)
        .css_classes(["property"])
        .build();
    row.set_activatable(false);
    row
}

/// For a homeserver without the endpoint. A plain notice, not an error.
pub(crate) fn unsupported_label() -> String {
    gettextrs::gettext("Room details aren't available from your homeserver")
}

/// For a summary request that failed just now, for example on a rate limit.
pub(crate) fn unavailable_label() -> String {
    gettextrs::gettext("Couldn't load room details right now")
}

#[cfg(test)]
mod tests {
    use super::{spaces_label, summary_lines, unavailable_label, unsupported_label};
    use crate::matrix::RoomSummary;

    fn summary() -> RoomSummary {
        RoomSummary {
            room_id: "!a:example.org".to_owned(),
            name: "Book club".to_owned(),
            topic: String::new(),
            avatar_url: None,
            members: 12,
            join_rule: crate::matrix::RoomSummary::default().join_rule,
            is_space: false,
            encrypted: false,
            ..RoomSummary::default()
        }
    }

    #[test]
    fn spaces_line_absent_without_spaces() {
        assert_eq!(spaces_label(&[]), None);
        assert_eq!(
            spaces_label(&["Work".to_owned()]).as_deref(),
            Some("In this space: Work")
        );
        assert_eq!(
            spaces_label(&["Work".to_owned(), "Books".to_owned()]).as_deref(),
            Some("In these spaces: Work, Books")
        );
    }

    #[test]
    fn summary_without_topic_omits_row() {
        let lines = summary_lines(&summary());
        let titles: Vec<&str> = lines.iter().map(|(title, _)| title.as_str()).collect();
        assert_eq!(titles, ["People", "Who can join", "Kind"]);
        assert_eq!(lines[0].1, "12 members");
        // The text for each rule is tested where the mapping lives.
        assert!(!lines[1].1.is_empty());
        assert_eq!(lines[2].1, "Room");
    }

    #[test]
    fn blank_topic_is_no_topic() {
        let mut sdk = summary();
        sdk.topic = "   ".to_owned();
        assert!(!summary_lines(&sdk)
            .iter()
            .any(|(title, _)| title == "Topic"));

        sdk.topic = "  What we read  ".to_owned();
        let lines = summary_lines(&sdk);
        assert_eq!(lines[0], ("Topic".to_owned(), "What we read".to_owned()));
    }

    #[test]
    fn space_and_encrypted_labels_differ() {
        let mut sdk = summary();
        sdk.is_space = true;
        assert_eq!(summary_lines(&sdk)[2].1, "Space");

        let mut sdk = summary();
        sdk.encrypted = true;
        assert_eq!(summary_lines(&sdk)[2].1, "An encrypted room");

        // A space that is also encrypted still reads as a space.
        sdk.is_space = true;
        assert_eq!(summary_lines(&sdk)[2].1, "Space");
    }

    #[test]
    fn unsupported_line_is_notice() {
        let line = unsupported_label();
        assert!(!line.is_empty());
        assert!(!line.to_lowercase().contains("error"));
        assert_ne!(unavailable_label(), line);
    }
}
