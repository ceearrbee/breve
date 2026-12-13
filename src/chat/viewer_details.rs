//! The details pane beside the viewer, toggled by a header button or the I key and remembered
//! in the `viewer-details` setting. At a narrow width it overlays the image.

use std::rc::Rc;

use adw::prelude::*;

use crate::dialogs::attachment_details::AttachmentDetails;
use crate::settings::VIEWER_DETAILS;

// Below this width (sp) the pane overlays the image.
const OVERLAY_BELOW: f64 = 640.0;

pub(super) struct ViewerDetails {
    pub(super) pane: Rc<AttachmentDetails>,
    button: gtk::ToggleButton,
}

impl ViewerDetails {
    /// A pane beside `content`, with its button at the end of `header`. Shown if `shown` is
    /// set, otherwise per the setting. Returns the pane and the widget that contains `content`.
    pub(super) fn new(
        header: &gtk::HeaderBar,
        content: &impl IsA<gtk::Widget>,
        shown: bool,
    ) -> (Self, gtk::Widget) {
        let pane = AttachmentDetails::new();
        let split = adw::OverlaySplitView::builder()
            .content(content)
            .sidebar(&pane.scrolled())
            .sidebar_position(gtk::PackType::End)
            // The user decides what shows, so a collapse doesn't change it.
            .pin_sidebar(true)
            .show_sidebar(starts_shown(shown, VIEWER_DETAILS.get()))
            .min_sidebar_width(260.0)
            .max_sidebar_width(340.0)
            .build();
        let button = gtk::ToggleButton::builder()
            .icon_name("dialog-information-symbolic")
            .tooltip_text(gettextrs::gettext("Details"))
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Details",
        ))]);
        split
            .bind_property("show-sidebar", &button, "active")
            .bidirectional()
            .sync_create()
            .build();
        // Only a user change writes the setting. The first state doesn't write it.
        button.connect_toggled(|button| VIEWER_DETAILS.set(button.is_active()));
        header.pack_end(&button);
        let holder = adw::BreakpointBin::builder()
            .child(&split)
            .width_request(300)
            .height_request(240)
            .build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            OVERLAY_BELOW,
            adw::LengthUnit::Sp,
        ));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        holder.add_breakpoint(narrow);
        (Self { pane, button }, holder.upcast())
    }

    pub(super) fn toggle(&self) {
        self.button.set_active(!self.button.is_active());
    }
}

pub(super) fn starts_shown(asked: bool, remembered: bool) -> bool {
    asked || remembered
}

/// The I key, without Ctrl or Alt.
pub(super) fn toggles(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    use gtk::gdk::{Key, ModifierType as M};
    let others = state.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK);
    !others && matches!(key, Key::i | Key::I)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::gdk::{Key, ModifierType as M};

    #[test]
    fn pane_starts_asked_or_last() {
        assert!(!starts_shown(false, false), "off by default");
        assert!(starts_shown(false, true));
        assert!(starts_shown(true, false), "the Details item shows it");
        assert!(starts_shown(true, true));
    }

    #[test]
    fn key_i_toggles_pane() {
        assert!(toggles(Key::i, M::empty()));
        assert!(toggles(Key::I, M::SHIFT_MASK));
        assert!(!toggles(Key::i, M::CONTROL_MASK), "Ctrl+I is not the pane");
        assert!(!toggles(Key::i, M::ALT_MASK));
        assert!(!toggles(Key::o, M::empty()));
    }

    #[test]
    fn button_follows_pane() {
        skip_without_gtk!();
        let header = gtk::HeaderBar::new();
        let (details, holder) = ViewerDetails::new(&header, &gtk::Box::default(), true);
        let split = holder
            .downcast::<adw::BreakpointBin>()
            .ok()
            .and_then(|holder| holder.child())
            .and_downcast::<adw::OverlaySplitView>()
            .expect("the split view");
        assert!(split.shows_sidebar());
        assert!(details.button.is_active());
        split.set_collapsed(true);
        assert!(split.shows_sidebar(), "pin keeps pane open");
        details.toggle();
        assert!(!split.shows_sidebar());
    }
}
