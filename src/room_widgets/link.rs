//! URL a widget opens at, from the placeholders of the state's template. The system browser has
//! no widget channel, so personal placeholders stay empty rather than reveal the user to the host.
use url::Url;

use crate::matrix::{normalize_url, template_url, RoomWidget, TemplateFields, UrlProblem};

pub(crate) fn fields(widget: &RoomWidget, room_id: &str) -> TemplateFields {
    TemplateFields::external(&widget.state_key, room_id, theme_name(), &language_tag())
}

pub(crate) fn resolved_url(
    widget: &RoomWidget,
    fields: &TemplateFields,
) -> Result<Url, UrlProblem> {
    let filled = template_url(&widget.url, fields)?;
    normalize_url(&filled)
}

fn theme_name() -> &'static str {
    if adw::StyleManager::default().is_dark() {
        "dark"
    } else {
        "light"
    }
}

fn language_tag() -> String {
    let names = glib::language_names();
    let Some(name) = names.first() else {
        return "en".to_owned();
    };
    name.replace('_', "-")
        .split('.')
        .next()
        .unwrap_or("en")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room_widgets::test_widget;

    fn fields() -> TemplateFields {
        TemplateFields::external("w1", "!r:example.org", "dark", "en-US")
    }

    #[test]
    fn placeholders_resolve_to_address() {
        let widget = test_widget(
            "https://call.example.org/?room=$matrix_room_id&t=$org.matrix.msc2873.client_theme",
            "Call",
            "jitsi",
        );
        let url = resolved_url(&widget, &fields()).expect("the address resolves");
        assert_eq!(url.host_str(), Some("call.example.org"));
        assert!(url.query().is_some_and(|q| q.contains("t=dark")));
    }

    #[test]
    fn insecure_url_does_not_resolve() {
        let widget = test_widget("http://call.example.org/", "Call", "jitsi");
        assert_eq!(resolved_url(&widget, &fields()), Err(UrlProblem::Insecure));
    }

    #[test]
    fn browser_fills_no_personal_field() {
        // The theme comes from libadwaita, which needs GTK initialized.
        skip_without_gtk!();
        let widget = test_widget("https://w.example.org/", "W", "m.custom");
        let fields = super::fields(&widget, "!r:example.org");
        assert_eq!(fields.widget_id, widget.state_key);
        assert_eq!(fields.room_id, "!r:example.org");
        assert!(fields.user_id.is_empty());
        assert!(fields.display_name.is_empty());
        assert!(fields.device_id.is_empty());
    }

    #[test]
    fn language_tag_omits_underscore_dot() {
        let tag = language_tag();
        assert!(!tag.contains('_'));
        assert!(!tag.contains('.'));
    }
}
