//! Trust mark of an encrypted message: a warning line under the body in every style, or an icon at
//! the end of the last line for a key from the backup. Restored rows keep their height.

use super::*;
use crate::models::Trust;

impl ChatRow {
    /// Rows are recycled, so every branch sets the mark.
    pub(in crate::chat) fn refresh_trust(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let trust = if matches!(item.kind(), ItemKind::Message | ItemKind::Poll) {
            item.trust()
        } else {
            Trust::None
        };
        let words = trust.words();
        let warning = trust.is_warning();
        if warning {
            self.ensure_trust_line();
        }
        if let Some((line, label)) = imp.trust_line.borrow().as_ref() {
            line.set_visible(warning);
            if warning {
                label.set_label(words.as_deref().unwrap_or_default());
            }
        }
        let quiet = trust == Trust::NotGuaranteed;
        if quiet {
            self.ensure_trust_icon();
        }
        if let Some(icon) = imp.trust_icon.borrow().as_ref() {
            icon.set_visible(quiet);
            if quiet {
                icon.set_tooltip_text(words.as_deref());
                icon.update_property(&[gtk::accessible::Property::Label(
                    words.as_deref().unwrap_or_default(),
                )]);
            }
        }
    }

    fn ensure_trust_line(&self) {
        let imp = self.imp();
        if imp.trust_line.borrow().is_some() {
            return;
        }
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        line.add_css_class("trust-warning");
        line.set_halign(imp.edited_label.halign());
        let icon = gtk::Image::from_icon_name("security-low-symbolic");
        icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        let label = gtk::Label::new(None);
        label.set_wrap(true);
        label.set_xalign(0.0);
        label.add_css_class("caption");
        line.append(&icon);
        line.append(&label);
        let edited = imp.edited_label.get();
        if let Some(column) = edited.parent().and_downcast::<gtk::Box>() {
            column.insert_child_after(&line, Some(&edited));
        }
        imp.trust_line.replace(Some((line, label)));
    }

    // Goes at the end of the last line, before the receipts, as the header is hidden on
    // continuations and in IRC style.
    fn ensure_trust_icon(&self) {
        let imp = self.imp();
        if imp.trust_icon.borrow().is_some() {
            return;
        }
        let icon = gtk::Image::from_icon_name("security-medium-symbolic");
        icon.add_css_class("dimmed");
        icon.add_css_class("trust-note");
        icon.set_valign(gtk::Align::End);
        icon.set_margin_bottom(2);
        imp.message_box
            .insert_child_after(&icon, Some(&*imp.content_overlay));
        imp.trust_icon.replace(Some(icon));
    }
}
