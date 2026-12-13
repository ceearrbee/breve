//! Widgets of Forward Message: a check-box row and a selection chip.

use adw::prelude::*;

use super::choice::Target;

/// A click on the row toggles its check box.
pub(super) fn target_row(target: &Target, selected: bool) -> (adw::ActionRow, gtk::CheckButton) {
    let check = gtk::CheckButton::builder()
        .valign(gtk::Align::Center)
        .active(selected)
        .build();
    check.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("Select {name}").replace("{name}", target.label()),
    )]);
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(target.label()))
        .build();
    if let Some(detail) = target.detail() {
        row.set_subtitle(&glib::markup_escape_text(detail));
    }
    row.add_prefix(&check);
    row.set_activatable_widget(Some(&check));
    (row, check)
}

/// The tooltip shows the handle, which tells apart two conversations that share a name.
pub(super) fn chip(target: &Target) -> (gtk::Box, gtk::Button) {
    crate::dialogs::chip::chip(target.label(), &target.main_handle)
}

/// Replaces the label with a spinner. A later `set_label` restores the label. [`end_progress`]
/// resets the rest.
pub(super) fn show_progress(button: &gtk::Button) {
    button.set_child(Some(&adw::Spinner::new()));
    let words = gettextrs::gettext("Forwarding the message");
    button.set_tooltip_text(Some(&words));
    button.update_property(&[gtk::accessible::Property::Label(&words)]);
    button.update_state(&[gtk::accessible::State::Busy(true)]);
}

/// Ends the state [`show_progress`] set, except the label.
pub(super) fn end_progress(button: &gtk::Button) {
    button.set_tooltip_text(None);
    button.update_state(&[gtk::accessible::State::Busy(false)]);
}

/// Checks the widget. A window hidden by Run in Background keeps its root, and a view in an
/// unselected tab is in a visible window.
pub(super) fn on_screen(widget: &gtk::Widget) -> bool {
    widget.is_mapped()
}

pub(super) fn clear(list: &gtk::ListBox) {
    list.remove_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_check_box_reflects_selection() {
        skip_without_gtk!();
        let target = Target::new("!a:example.org", "Room A");
        let (row, check) = target_row(&target, true);
        assert!(check.is_active());
        assert_eq!(row.title(), "Room A");
        assert_eq!(
            row.activatable_widget().as_ref(),
            Some(check.upcast_ref::<gtk::Widget>()),
            "row toggles check"
        );
        let (_, off) = target_row(&target, false);
        assert!(!off.is_active());
    }

    #[test]
    fn row_title_has_no_markup() {
        skip_without_gtk!();
        let (row, _) = target_row(&Target::new("!a:example.org", "A & <b>B</b>"), false);
        assert_eq!(row.title(), "A &amp; &lt;b&gt;B&lt;/b&gt;");
    }

    #[test]
    fn running_send_spins_then_restores() {
        skip_without_gtk!();
        let button = gtk::Button::with_label("Forward to 2");
        show_progress(&button);
        assert!(button.child().and_downcast::<adw::Spinner>().is_some());
        assert_eq!(
            button.tooltip_text().as_deref(),
            Some("Forwarding the message")
        );
        button.set_label("Forward to 1");
        end_progress(&button);
        assert!(button.child().and_downcast::<gtk::Label>().is_some());
        assert_eq!(button.tooltip_text(), None);
    }

    #[test]
    fn shared_name_shows_address() {
        skip_without_gtk!();
        let mut target = Target::with_main_handle("!a:example.org", "Team", "#t&x:hs.org");
        let (row, _) = target_row(&target, false);
        assert!(row.subtitle().unwrap_or_default().is_empty(), "own name");
        target.shared_name = true;
        let (row, _) = target_row(&target, false);
        assert_eq!(row.subtitle().as_deref(), Some("#t&amp;x:hs.org"));
    }

    #[test]
    fn chip_tooltip_shows_address() {
        skip_without_gtk!();
        let target = Target::with_main_handle("!a:example.org", "Team", "#team:example.org");
        let (chip, _) = chip(&target);
        let label = chip.first_child().expect("a label");
        assert_eq!(label.tooltip_text().as_deref(), Some("#team:example.org"));
    }

    #[test]
    fn widget_visible_only_when_mapped() {
        skip_without_gtk!();
        let (shown, covered) = (gtk::Label::new(Some("x")), gtk::Label::new(Some("y")));
        let stack = gtk::Stack::new();
        stack.add_named(&shown, Some("shown"));
        stack.add_named(&covered, Some("covered"));
        stack.set_visible_child(&shown);
        assert!(!on_screen(shown.upcast_ref()), "no root");
        let window = gtk::Window::new();
        window.set_child(Some(&stack));
        assert!(!on_screen(shown.upcast_ref()), "not shown yet");
        window.present();
        assert!(crate::test_support::pump_until(|| window.is_mapped()));
        assert!(on_screen(shown.upcast_ref()));
        assert!(covered.root().is_some(), "root in shown window");
        assert!(!on_screen(covered.upcast_ref()), "unselected page");
        stack.set_visible_child(&covered);
        assert!(crate::test_support::pump_until(|| covered.is_mapped()));
        assert!(on_screen(covered.upcast_ref()));
        assert!(crate::test_support::pump_until(|| !shown.is_mapped()));
        assert!(!on_screen(shown.upcast_ref()), "covered page");
        stack.set_visible_child(&shown);
        assert!(crate::test_support::pump_until(|| shown.is_mapped()));
        window.set_visible(false);
        assert!(crate::test_support::pump_until(|| !window.is_mapped()));
        assert!(shown.root().is_some(), "still a root");
        assert!(!on_screen(shown.upcast_ref()), "a hidden window");
    }

    #[test]
    fn unnamed_room_displays_room_id() {
        skip_without_gtk!();
        let (row, _) = target_row(&Target::new("!a:example.org", ""), false);
        assert_eq!(row.title(), "!a:example.org");
    }
}
