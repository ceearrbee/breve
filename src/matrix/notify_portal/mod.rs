//! Desktop notifications over `org.freedesktop.Notifications`, which needs no `.desktop` file. A
//! listener forwards `ActionInvoked` and `NotificationReplied` as [`NotifEvent`].

mod desktop;

pub(crate) use desktop::{show_update, Portal};

/// Windows toasts show tags as text, and invalid markup passes through unchanged.
pub(crate) fn plain_of_markup(markup: &str) -> String {
    gtk::pango::parse_markup(markup, '\0')
        .map_or_else(|_| markup.to_owned(), |(_, text, _)| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markup_becomes_its_words() {
        assert_eq!(plain_of_markup("<b>Ada</b>: hello"), "Ada: hello");
        assert_eq!(plain_of_markup("a &amp; b &lt;c&gt;"), "a & b <c>");
        assert_eq!(plain_of_markup("plain words"), "plain words");
    }

    #[test]
    fn unparsable_body_kept_as_text() {
        for broken in ["<b>unclosed", "a < b", "&nosuch;", ""] {
            let plain = plain_of_markup(broken);
            assert!(
                !plain.is_empty() || broken.is_empty(),
                "{broken:?} vanished"
            );
        }
    }
}
