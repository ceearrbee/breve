//! Checks widget URLs and substitutes MSC2764 placeholders. The SDK's version panics on bad
//! member-written room state (`Url::parse(..).unwrap()`), while this one returns an error.

use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UrlProblem {
    Malformed,
    Insecure,
    Dangerous,
}

impl UrlProblem {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::Malformed => crate::support::i18n::N_("This widget's address isn't valid."),
            Self::Insecure => crate::support::i18n::N_(
                "This widget's address isn't secure, so Breve won't open it.",
            ),
            Self::Dangerous => crate::support::i18n::N_(
                "This widget's address isn't safe, so Breve won't open it.",
            ),
        }
    }
}

const DANGEROUS_SCHEMES: [&str; 5] = ["javascript", "data", "file", "blob", "vbscript"];

pub(crate) fn normalize_url(raw: &str) -> Result<Url, UrlProblem> {
    let trimmed = raw.trim();
    let url = Url::parse(trimmed).map_err(|_| UrlProblem::Malformed)?;
    if DANGEROUS_SCHEMES.contains(&url.scheme()) {
        return Err(UrlProblem::Dangerous);
    }
    if crate::support::net::secure(url.as_str()).is_err() {
        return Err(UrlProblem::Insecure);
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(UrlProblem::Malformed);
    }
    Ok(url)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tier {
    Room,
    Personal,
    Fingerprint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placeholder {
    pub token: &'static str,
    pub tier: Tier,
    /// What the host learns, in the consent dialog's words.
    pub label: &'static str,
}

/// Includes MSC2873's placeholders. Longest token first so a prefix never wins.
#[rustfmt::skip]
pub(crate) const PLACEHOLDERS: [Placeholder; 10] = [
    Placeholder { token: "$org.matrix.msc2873.matrix_device_id", tier: Tier::Fingerprint, label: "the name of this device" },
    Placeholder { token: "$org.matrix.msc2873.client_language", tier: Tier::Fingerprint, label: "your language" },
    Placeholder { token: "$org.matrix.msc4039.matrix_base_url", tier: Tier::Fingerprint, label: "the address of your homeserver" },
    Placeholder { token: "$org.matrix.msc2873.client_theme", tier: Tier::Fingerprint, label: "your light or dark setting" },
    Placeholder { token: "$org.matrix.msc2873.client_id", tier: Tier::Fingerprint, label: "the name of this application" },
    Placeholder { token: "$matrix_display_name", tier: Tier::Personal, label: "your display name" },
    Placeholder { token: "$matrix_avatar_url", tier: Tier::Personal, label: "your picture" },
    Placeholder { token: "$matrix_widget_id", tier: Tier::Room, label: "the name of this widget" },
    Placeholder { token: "$matrix_user_id", tier: Tier::Personal, label: "your Matrix user id" },
    Placeholder { token: "$matrix_room_id", tier: Tier::Room, label: "the id of this room" },
];

pub(crate) fn placeholders_in(raw: &str) -> Vec<Placeholder> {
    PLACEHOLDERS
        .into_iter()
        .filter(|p| raw.contains(p.token))
        .collect()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TemplateFields {
    pub widget_id: String,
    pub room_id: String,
    pub user_id: String,
    pub display_name: String,
    pub avatar_url: String,
    pub device_id: String,
    pub homeserver_url: String,
    pub client_id: String,
    pub theme: String,
    pub language: String,
}

impl TemplateFields {
    /// For a widget in the browser. There is no widget channel. Personal fields and the device
    /// stay empty (the SDK does the same for unknown fields).
    pub(crate) fn external(widget_id: &str, room_id: &str, theme: &str, language: &str) -> Self {
        Self {
            widget_id: widget_id.to_owned(),
            room_id: room_id.to_owned(),
            client_id: crate::config::APP_ID.to_owned(),
            theme: theme.to_owned(),
            language: language.to_owned(),
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "web-embed"))]
    pub(crate) fn with_user(
        self,
        user_id: &str,
        display_name: &str,
        avatar_url: &str,
        device_id: &str,
    ) -> Self {
        Self {
            user_id: user_id.to_owned(),
            display_name: display_name.to_owned(),
            avatar_url: avatar_url.to_owned(),
            device_id: device_id.to_owned(),
            ..self
        }
    }

    fn value_for(&self, token: &str) -> String {
        let raw = match token {
            "$matrix_widget_id" => &self.widget_id,
            "$matrix_room_id" => &self.room_id,
            "$matrix_user_id" => &self.user_id,
            "$matrix_display_name" => &self.display_name,
            "$matrix_avatar_url" => &self.avatar_url,
            "$org.matrix.msc2873.matrix_device_id" => &self.device_id,
            "$org.matrix.msc4039.matrix_base_url" => &self.homeserver_url,
            "$org.matrix.msc2873.client_id" => &self.client_id,
            "$org.matrix.msc2873.client_theme" => &self.theme,
            "$org.matrix.msc2873.client_language" => &self.language,
            _ => "",
        };
        percent_encode(raw)
    }
}

/// Percent-encodes everything RFC 3986 doesn't call unreserved, matching the SDK encoder.
fn percent_encode(value: &str) -> String {
    glib::Uri::escape_string(value, None, false).into()
}

/// Runs over the whole URL: placeholders can also appear in the path and fragment.
pub(crate) fn template_url(raw: &str, fields: &TemplateFields) -> Result<String, UrlProblem> {
    let filled = substitute(raw, fields);
    // The result must still parse as a URL. The SDK panics here.
    Url::parse(&filled).map_err(|_| UrlProblem::Malformed)?;
    Ok(filled)
}

fn substitute(raw: &str, fields: &TemplateFields) -> String {
    let Some((head, _)) = raw.split_once('$') else {
        return raw.to_owned();
    };
    let mut out = String::from(head);
    for section in raw.split('$').skip(1) {
        let hit = PLACEHOLDERS
            .iter()
            .find(|p| section.starts_with(&p.token[1..]));
        if let Some(placeholder) = hit {
            out.push_str(&fields.value_for(placeholder.token));
            out.push_str(&section[placeholder.token.len() - 1..]);
        } else {
            out.push('$');
            out.push_str(section);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn value_escapes_all_but_unreserved() {
        assert_eq!(super::percent_encode("aZ09-._~"), "aZ09-._~");
        assert_eq!(
            super::percent_encode("a b/c?d&e=f#g"),
            "a%20b%2Fc%3Fd%26e%3Df%23g"
        );
        assert_eq!(
            super::percent_encode("@alice:example.org"),
            "%40alice%3Aexample.org"
        );
        assert_eq!(super::percent_encode("é"), "%C3%A9");
        assert_eq!(super::percent_encode(""), "");
    }

    use super::*;

    fn fields() -> TemplateFields {
        TemplateFields {
            widget_id: "w1".to_owned(),
            room_id: "!abc:example.org".to_owned(),
            client_id: "io.github.ceearrbee.Breve".to_owned(),
            theme: "dark".to_owned(),
            language: "en-US".to_owned(),
            ..TemplateFields::default()
        }
    }

    #[test]
    fn plain_http_gives_insecure() {
        assert_eq!(
            normalize_url("http://example.org/widget"),
            Err(UrlProblem::Insecure)
        );
    }

    #[test]
    fn script_and_local_schemes_are_dangerous() {
        for raw in [
            "javascript:alert(1)",
            "data:text/html,<b>hi</b>",
            "file:///etc/passwd",
            "blob:https://example.org/1",
        ] {
            assert_eq!(normalize_url(raw), Err(UrlProblem::Dangerous), "{raw}");
        }
    }

    #[test]
    fn broken_urls_give_malformed() {
        assert_eq!(normalize_url("not a url"), Err(UrlProblem::Malformed));
        assert_eq!(normalize_url("https://"), Err(UrlProblem::Malformed));
    }

    #[test]
    fn https_url_with_query_is_allowed() {
        let url = normalize_url(" https://call.example.org/room?x=1 ").expect("https is allowed");
        assert_eq!(url.host_str(), Some("call.example.org"));
    }

    #[test]
    fn display_name_templates_to_empty() {
        let raw = "https://w.example.org/?name=$matrix_display_name&room=$matrix_room_id";
        let filled = template_url(raw, &fields()).expect("the address parses");
        assert_eq!(
            filled,
            "https://w.example.org/?name=&room=%21abc%3Aexample.org"
        );
    }

    #[test]
    fn unparsable_template_returns_error() {
        let raw = "$matrix_display_name://example.org/";
        assert_eq!(template_url(raw, &fields()), Err(UrlProblem::Malformed));
    }

    #[test]
    fn url_without_placeholder_unchanged() {
        let raw = "https://w.example.org/a/b?c=d#e";
        assert_eq!(template_url(raw, &fields()).as_deref(), Ok(raw));
    }

    #[test]
    fn lone_dollar_is_kept() {
        let raw = "https://w.example.org/?cost=$5&id=$matrix_widget_id";
        assert_eq!(
            template_url(raw, &fields()).as_deref(),
            Ok("https://w.example.org/?cost=$5&id=w1")
        );
    }

    #[test]
    fn longer_token_wins_over_prefix() {
        let raw = "https://w.example.org/?a=$org.matrix.msc2873.client_language";
        assert_eq!(
            template_url(raw, &fields()).as_deref(),
            Ok("https://w.example.org/?a=en-US")
        );
    }

    #[test]
    fn with_person_fills_personal_fields() {
        let fields = TemplateFields::external("w1", "!r:example.org", "dark", "en").with_user(
            "@alice:example.org",
            "Alice B",
            "mxc://example.org/x",
            "DEV",
        );
        let raw = "https://w.example.org/?u=$matrix_user_id&n=$matrix_display_name\
                   &p=$matrix_avatar_url&d=$org.matrix.msc2873.matrix_device_id&w=$matrix_widget_id";
        assert_eq!(
            template_url(raw, &fields).as_deref(),
            Ok("https://w.example.org/?u=%40alice%3Aexample.org\
                &n=Alice%20B&p=mxc%3A%2F%2Fexample.org%2Fx&d=DEV&w=w1")
        );
    }

    #[test]
    fn placeholders_report_token_and_tier() {
        let found = placeholders_in("https://w.example.org/?u=$matrix_user_id&r=$matrix_room_id");
        let tiers: Vec<Tier> = found.iter().map(|p| p.tier).collect();
        assert_eq!(found.len(), 2);
        assert!(tiers.contains(&Tier::Personal));
        assert!(tiers.contains(&Tier::Room));
        assert!(placeholders_in("https://w.example.org/").is_empty());
    }

    #[test]
    fn external_fills_no_personal_field() {
        let fields = TemplateFields::external("w1", "!r:example.org", "dark", "en");
        assert!(fields.user_id.is_empty());
        assert!(fields.display_name.is_empty());
        assert!(fields.avatar_url.is_empty());
        assert!(fields.device_id.is_empty());
        assert!(fields.homeserver_url.is_empty());
        assert!(!fields.client_id.is_empty());
    }
}
