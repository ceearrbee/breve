//! Toast text for a failed row action, with the reason when the error has a known code.

use crate::matrix::FailedAction;

/// Prefers the typed reason and falls back to the error text.
pub(super) fn words(
    action: FailedAction,
    error: &str,
    reason: Option<crate::domain::error_text::Reason>,
) -> String {
    let head = match action {
        FailedAction::React => gettextrs::gettext("Breve couldn't change the reaction."),
        FailedAction::Edit => gettextrs::gettext("Breve couldn't edit the message."),
        FailedAction::Delete => gettextrs::gettext("Breve couldn't delete the message."),
        FailedAction::Pin => gettextrs::gettext("Breve couldn't pin the message."),
        FailedAction::MarkUnread => {
            gettextrs::gettext("Breve couldn't mark the conversation as unread.")
        }
        FailedAction::Report => gettextrs::gettext("Breve couldn't send the report."),
        FailedAction::Send => gettextrs::gettext("Breve couldn't send the message."),
        FailedAction::Attachment => gettextrs::gettext("Breve couldn't send the file."),
        FailedAction::Voice => gettextrs::gettext("Breve couldn't send the voice message."),
        FailedAction::Sticker => gettextrs::gettext("Breve couldn't send the sticker."),
        FailedAction::Retry => gettextrs::gettext("Breve couldn't send the message again."),
        FailedAction::Discard => gettextrs::gettext("Breve couldn't discard the message."),
    };
    let reason = reason
        .map(crate::domain::error_text::Reason::words)
        .or_else(|| crate::domain::error_text::known_reason(error));
    match reason {
        Some(reason) => format!("{head} {reason}"),
        None => head,
    }
}

#[cfg(test)]
mod tests {
    use super::words;
    use crate::matrix::FailedAction;

    #[test]
    fn failure_names_action_and_reason() {
        let refused = words(FailedAction::Delete, "[403 / M_FORBIDDEN] no", None);
        assert!(refused.starts_with("Breve couldn't delete the message."));
        assert!(refused.contains("permission"), "{refused}");

        let unknown = words(FailedAction::Report, "something odd", None);
        assert_eq!(unknown, "Breve couldn't send the report.");

        let typed = words(
            FailedAction::Send,
            "something odd",
            Some(crate::domain::error_text::Reason::RateLimited),
        );
        assert!(typed.contains("Try again"), "{typed}");

        let all = [
            FailedAction::React,
            FailedAction::Edit,
            FailedAction::Delete,
            FailedAction::Pin,
            FailedAction::Report,
            FailedAction::Send,
            FailedAction::Attachment,
            FailedAction::Voice,
            FailedAction::Sticker,
            FailedAction::Retry,
            FailedAction::Discard,
        ];
        let heads: std::collections::HashSet<_> = all.iter().map(|a| words(*a, "", None)).collect();
        assert_eq!(heads.len(), all.len(), "shared heads");
    }
}
