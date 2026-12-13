pub(crate) fn action_lead(sender: &str) -> String {
    format!("* {sender} ")
}

/// An action as plain text: "* name action".
pub(crate) fn action_text(sender: &str, body: &str) -> String {
    format!("* {sender} {body}")
}

#[cfg(test)]
mod tests {
    use super::{action_lead, action_text};

    #[test]
    fn action_formats_with_star_prefix() {
        assert_eq!(action_text("Ed", "is going"), "* Ed is going");
        assert_eq!(action_lead("Ed"), "* Ed ");
        assert_eq!(
            action_text("Ed", "waves"),
            format!("{}waves", action_lead("Ed"))
        );
    }

    #[test]
    fn text_is_not_escaped() {
        assert_eq!(action_text("A&B", "<b>runs</b>"), "* A&B <b>runs</b>");
    }

    #[test]
    fn newlines_in_body_survive() {
        assert_eq!(action_text("Ed", "a\nb"), "* Ed a\nb");
    }
}
