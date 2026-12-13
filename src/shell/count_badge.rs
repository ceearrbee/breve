//! Unread count badge beside a bar button's icon, used by the Requests button.

use gtk::prelude::*;

pub(crate) fn counted_icon(icon_name: &str) -> (gtk::Box, gtk::Label) {
    let badge = gtk::Label::builder()
        .valign(gtk::Align::Center)
        .visible(false)
        .css_classes(["numeric", "requests-count"])
        .build();
    let content = gtk::Box::builder().spacing(4).build();
    content.append(&gtk::Image::from_icon_name(icon_name));
    content.append(&badge);
    (content, badge)
}

/// Shows `count` on `badge`, hiding it at 0. `button` announces the count to screen readers.
pub(crate) fn show(badge: &gtk::Label, button: &impl IsA<gtk::Widget>, count: u32) {
    let text = crate::domain::unread::badge(count);
    badge.set_visible(text.is_some());
    badge.set_label(text.as_deref().unwrap_or_default());
    let said = if count == 0 {
        String::new()
    } else {
        crate::support::i18n::ngettext("{n} unread message", "{n} unread messages", count)
    };
    button
        .as_ref()
        .update_property(&[gtk::accessible::Property::Description(&said)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_sits_beside_icon() {
        skip_without_gtk!();
        let (content, badge) = counted_icon("sidebar-show-symbolic");
        assert_eq!(badge.parent().as_ref(), Some(content.upcast_ref()));
        assert!(!badge.is_visible());
    }

    #[test]
    fn badge_counts_hides_at_zero() {
        skip_without_gtk!();
        let (content, badge) = counted_icon("sidebar-show-symbolic");
        let button = gtk::Button::builder().child(&content).build();
        show(&badge, &button, 120);
        assert!(badge.is_visible());
        assert_eq!(badge.label(), "99+");
        show(&badge, &button, 0);
        assert!(!badge.is_visible());
    }
}
