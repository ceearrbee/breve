//! Server notices: the `m.server_notice` room tag and message type. The homeserver writes
//! there, the user cannot reply, and a usage-limit notice names an administrator contact.

use matrix_sdk::ruma::events::room::message::{ServerNoticeMessageEventContent, ServerNoticeType};
use matrix_sdk::ruma::events::tag::{TagName, Tags};

pub(crate) fn has_notice_tag(tags: &Tags) -> bool {
    tags.contains_key(&TagName::ServerNotice)
}

/// `None` on a store error. The caller keeps the flag it has. No tag event means no tags.
pub(crate) fn notice_flag<E>(read: Result<Option<Tags>, E>) -> Option<bool> {
    read.ok()
        .map(|tags| tags.is_some_and(|tags| has_notice_tag(&tags)))
}

pub(crate) fn no_reply_line() -> String {
    gettextrs::gettext("This room holds notices from your server. You can't reply here.")
}

/// HTML for a usage-limit notice, with the server's text and a line for the admin contact.
/// `None` for any other notice, which shows its plain body.
pub(crate) fn notice_html(content: &ServerNoticeMessageEventContent) -> Option<String> {
    if content.server_notice_type != ServerNoticeType::UsageLimitReached {
        return None;
    }
    let contact = content.admin_contact.as_deref()?.trim();
    if contact.is_empty() {
        return None;
    }
    let lead = gettextrs::gettext("Contact your server administrator:");
    Some(format!(
        "<p>{}</p><p>{} {}</p>",
        escape(&content.body).replace('\n', "<br>"),
        escape(&lead),
        contact_html(contact)
    ))
}

// Links a web or `mailto:` contact URI, else shows plain text.
fn contact_html(contact: &str) -> String {
    let shown = contact.strip_prefix("mailto:").unwrap_or(contact);
    let linkable = url::Url::parse(contact)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "mailto"));
    if linkable {
        format!("<a href=\"{}\">{}</a>", escape(contact), escape(shown))
    } else {
        escape(shown)
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::room::message::LimitType;
    use matrix_sdk::ruma::events::tag::TagInfo;

    fn limit(contact: Option<&str>) -> ServerNoticeMessageEventContent {
        let mut content = ServerNoticeMessageEventContent::new(
            "This server hit its limit.".to_owned(),
            ServerNoticeType::UsageLimitReached,
        );
        content.admin_contact = contact.map(str::to_owned);
        content.limit_type = Some(LimitType::MonthlyActiveUser);
        content
    }

    #[test]
    fn failed_tag_read_gives_no_verdict() {
        let mut tags = Tags::new();
        tags.insert(TagName::ServerNotice, TagInfo::new());
        assert_eq!(notice_flag::<()>(Err(())), None);
        assert_eq!(notice_flag::<()>(Ok(None)), Some(false));
        assert_eq!(notice_flag::<()>(Ok(Some(Tags::new()))), Some(false));
        assert_eq!(notice_flag::<()>(Ok(Some(tags))), Some(true));
    }

    #[test]
    fn notice_tag_marks_room() {
        let mut tags = Tags::new();
        assert!(!has_notice_tag(&tags));
        tags.insert(TagName::Favorite, TagInfo::new());
        assert!(!has_notice_tag(&tags));
        tags.insert(TagName::ServerNotice, TagInfo::new());
        assert!(has_notice_tag(&tags));
    }

    #[test]
    fn usage_limit_links_email_contact() {
        let html = notice_html(&limit(Some("mailto:admin@example.org"))).expect("html");
        assert_eq!(
            html,
            "<p>This server hit its limit.</p><p>Contact your server administrator: \
             <a href=\"mailto:admin@example.org\">admin@example.org</a></p>"
        );
    }

    #[test]
    fn usage_limit_links_web_contact() {
        let html = notice_html(&limit(Some("https://example.org/help?a=1&b=2"))).expect("html");
        assert!(html.contains("<a href=\"https://example.org/help?a=1&amp;b=2\">"));
    }

    #[test]
    fn unusual_contact_scheme_is_text() {
        let html = notice_html(&limit(Some("javascript:alert(1)"))).expect("html");
        assert!(!html.contains("<a "), "{html}");
        assert!(html.contains("javascript:alert(1)"));
        let html = notice_html(&limit(Some("not a uri \"<b>"))).expect("html");
        assert!(!html.contains("<b>") && !html.contains("<a "), "{html}");
    }

    #[test]
    fn server_text_escaped_with_line_breaks() {
        let mut content = limit(Some("mailto:a@b.example"));
        content.body = "Over <limit> & more\nSecond line".to_owned();
        let html = notice_html(&content).expect("html");
        assert!(html.starts_with("<p>Over &lt;limit&gt; &amp; more<br>Second line</p>"));
    }

    #[test]
    fn notice_without_contact_no_html() {
        assert_eq!(notice_html(&limit(None)), None);
        assert_eq!(notice_html(&limit(Some("  "))), None);
        let other = ServerNoticeMessageEventContent::new(
            "Maintenance".to_owned(),
            ServerNoticeType::from("m.server_notice.other"),
        );
        assert_eq!(notice_html(&other), None);
    }
}
