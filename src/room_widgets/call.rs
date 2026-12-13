//! The call widget that the room's call mark opens in the browser; Breve places no calls.

use adw::prelude::*;
use url::Url;

use super::{link, open};
use crate::matrix::{RoomWidget, TemplateFields};

/// `widgets` is in widget-list order: pinned first, then by name.
pub(crate) fn call_to_open(
    widgets: &[RoomWidget],
    fields: impl Fn(&RoomWidget) -> TemplateFields,
) -> Option<(&RoomWidget, Url)> {
    widgets
        .iter()
        .filter(|widget| widget.is_call())
        .find_map(|widget| {
            link::resolved_url(widget, &fields(widget))
                .ok()
                .map(|url| (widget, url))
        })
}

/// `None` for a room with no call widget that can open.
pub(crate) fn open_call_button(
    widgets: &[RoomWidget],
    room_id: &str,
    encrypted: bool,
) -> Option<gtk::Button> {
    let (widget, url) = call_to_open(widgets, |widget| link::fields(widget, room_id))?;
    let words = gettextrs::gettext("Open Call");
    let button = gtk::Button::with_label(&words);
    button.add_css_class("pill");
    button.set_halign(gtk::Align::Center);
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "{words} {}",
        crate::support::chars::prefix(&widget.name, super::NAME_IN_LABEL)
    ))]);
    if !crate::settings::WIDGET_OPEN_EXTERNAL.get() {
        button.set_sensitive(false);
        button.set_tooltip_text(Some(&gettextrs::gettext(
            "Widgets are turned off in settings.",
        )));
        return Some(button);
    }
    button.set_tooltip_text(Some(&gettextrs::gettext("Open the call in your browser")));
    let widget = widget.clone();
    button.connect_clicked(move |button| {
        tracing::debug!("call widget open requested");
        // The consent shows over the window, not under the popover.
        if let Some(popover) = button
            .ancestor(gtk::Popover::static_type())
            .and_downcast::<gtk::Popover>()
        {
            popover.popdown();
        }
        open::open_widget(button, &widget.name, (&widget.url, &url), encrypted);
    });
    Some(button)
}

#[cfg(test)]
mod tests {
    use super::call_to_open;
    use crate::matrix::TemplateFields;
    use crate::room_widgets::test_widget;

    fn fields() -> TemplateFields {
        TemplateFields::external("w1", "!r:example.org", "dark", "en-US")
    }

    #[test]
    fn room_without_call_offers_none() {
        let widgets = [test_widget(
            "https://pad.example.org/",
            "Notes",
            "m.etherpad",
        )];
        assert!(call_to_open(&widgets, |_| fields()).is_none());
        assert!(call_to_open(&[], |_| fields()).is_none());
    }

    #[test]
    fn first_call_widget_opens() {
        let widgets = [
            test_widget("https://pad.example.org/", "Notes", "m.etherpad"),
            test_widget("https://meet.example.org/a", "Daily", "jitsi"),
            test_widget("https://call.example.org/b", "Team", "io.element.call"),
        ];
        let (widget, url) = call_to_open(&widgets, |_| fields()).expect("a call");
        assert_eq!(widget.name, "Daily");
        assert_eq!(url.as_str(), "https://meet.example.org/a");
    }

    #[test]
    fn unresolved_call_url_skipped() {
        let widgets = [
            test_widget("javascript:alert(1)", "Bad", "jitsi"),
            test_widget("not an address", "Broken", "m.jitsi"),
            test_widget("https://call.example.org/b", "Team", "io.element.call"),
        ];
        let (widget, _) = call_to_open(&widgets, |_| fields()).expect("a call");
        assert_eq!(widget.name, "Team");
    }

    #[test]
    fn other_types_offer_no_call() {
        let widgets = [
            test_widget("https://a.example.org/", "A", "com.example.recall"),
            test_widget("https://b.example.org/", "B", "meetup"),
            test_widget("https://c.example.org/", "C", "callback"),
        ];
        assert!(call_to_open(&widgets, |_| fields()).is_none());
    }

    #[test]
    fn exact_call_types_offer_call() {
        for ty in ["jitsi", "m.jitsi", "io.element.call", "m.call"] {
            let widgets = [test_widget("https://call.example.org/", "Team", ty)];
            assert!(call_to_open(&widgets, |_| fields()).is_some(), "{ty}");
        }
    }

    #[test]
    fn call_address_placeholders_filled() {
        let widgets = [test_widget(
            "https://call.example.org/?room=$matrix_room_id&theme=$org.matrix.msc2873.client_theme",
            "Team",
            "io.element.call",
        )];
        let (_, url) = call_to_open(&widgets, |_| fields()).expect("a call");
        assert!(url.as_str().contains("theme=dark"), "{url}");
        assert!(!url.as_str().contains("$matrix_room_id"), "{url}");
    }
}
