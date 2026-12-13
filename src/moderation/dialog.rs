//! Kick, ban and unban form. Collects the reason and whether to redact the user's messages.

use adw::prelude::*;

use super::Action;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Choice {
    /// Empty text means no reason.
    pub reason: Option<String>,
    pub redact: bool,
}

pub(crate) struct Confirm {
    pub(crate) form: crate::support::dialog::Form,
    pub(crate) reason: adw::EntryRow,
    pub(crate) redact: adw::SwitchRow,
}

pub(crate) fn confirm(
    parent: &impl IsA<gtk::Widget>,
    action: Action,
    name: &str,
    rejoin: super::Rejoin,
    reason: &str,
    allow_redact: bool,
    done: impl Fn(Choice) + 'static,
) -> Confirm {
    let form = crate::support::dialog::Form::new(&action.heading(), name, &action.verb());
    form.action.set_sensitive(true);
    if action.appearance() == adw::ResponseAppearance::Destructive {
        form.set_destructive();
    }
    // Enter in the reason field runs only an action that loses nothing.
    let reason = adw::EntryRow::builder()
        .title(gettextrs::gettext("Reason (optional)"))
        .text(reason)
        .input_hints(crate::support::widgets::PROSE)
        .activates_default(form.enter_runs())
        .build();
    let redact = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Also delete this person's messages"))
        .visible(allow_redact && action.can_redact_with())
        .build();
    let group = adw::PreferencesGroup::builder()
        .description(glib::markup_escape_text(&action.body(name, rejoin)))
        .build();
    group.add(&reason);
    group.add(&redact);
    let page = adw::PreferencesPage::new();
    page.add(&group);
    form.set_body(&page);

    let confirm = Confirm {
        form,
        reason,
        redact,
    };
    let dialog = confirm.form.dialog.downgrade();
    let (entry, switch) = (confirm.reason.downgrade(), confirm.redact.downgrade());
    confirm.form.action.connect_clicked(move |_| {
        let (Some(dialog), Some(entry), Some(switch)) =
            (dialog.upgrade(), entry.upgrade(), switch.upgrade())
        else {
            return;
        };
        let text = entry.text().trim().to_owned();
        dialog.close();
        done(Choice {
            reason: (!text.is_empty()).then_some(text),
            redact: switch.is_visible() && switch.is_active(),
        });
    });
    present_over(&confirm.form.dialog, parent);
    confirm
}

/// Presents `dialog` over the window of `parent`. A button in a closing popover is a bad
/// anchor. This waits one main-loop turn until the popover releases its input grab.
pub(crate) fn present_over(dialog: &adw::Dialog, parent: &impl IsA<gtk::Widget>) {
    let anchor = parent
        .as_ref()
        .root()
        .and_downcast::<gtk::Window>()
        .map_or_else(|| parent.as_ref().clone(), Cast::upcast);
    let (dialog, anchor) = (dialog.clone(), anchor.downgrade());
    glib::idle_add_local_once(move || {
        // If the window closed during the turn, fall back to the active window.
        let anchor = anchor.upgrade().filter(gtk::Widget::is_mapped).or_else(|| {
            gtk::gio::Application::default()
                .and_downcast::<gtk::Application>()
                .and_then(|app| app.active_window())
                .and_upcast()
        });
        dialog.present(anchor.as_ref());
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::moderation::Rejoin;
    use crate::test_support::pump;

    #[test]
    fn dialog_outlives_window() {
        skip_without_gtk!();
        let window = window();
        let dialog = adw::Dialog::new();
        present_over(&dialog, &window);
        window.destroy();
        assert!(crate::test_support::pump_until(|| dialog.is_mapped()));
        dialog.force_close();
    }

    fn window() -> adw::Window {
        let window = adw::Window::builder()
            .content(&gtk::Box::new(gtk::Orientation::Vertical, 0))
            .build();
        window.present();
        pump();
        window
    }

    #[test]
    fn confirm_dialog_appears_in_window() {
        skip_without_gtk!();
        let window = window();
        confirm(&window, Action::Ban, "Ana", Rejoin::Open, "", true, |_| {});
        pump();
        assert!(window.visible_dialog().is_some(), "dialog shown");
    }

    #[test]
    fn popover_dialog_appears() {
        skip_without_gtk!();
        let window = window();
        let button = gtk::MenuButton::new();
        let content = window.content().and_downcast::<gtk::Box>().unwrap();
        content.append(&button);
        let popover = gtk::Popover::new();
        let item = gtk::Button::with_label("Kick");
        popover.set_child(Some(&item));
        button.set_popover(Some(&popover));
        pump();
        popover.popup();
        pump();
        popover.popdown();

        confirm(&item, Action::Kick, "Ana", Rejoin::Open, "", true, |_| {});
        pump();
        assert!(
            window.visible_dialog().is_some(),
            "dialog survives closing popover"
        );
    }

    #[test]
    fn confirm_gives_reason_and_redaction() {
        skip_without_gtk!();
        let window = window();
        let choice: Rc<RefCell<Option<Choice>>> = Rc::default();
        let seen = choice.clone();
        let confirm = confirm(
            &window,
            Action::Ban,
            "Ana",
            Rejoin::Open,
            "",
            true,
            move |choice| {
                seen.replace(Some(choice));
            },
        );
        pump();
        assert_eq!(confirm.form.title.subtitle(), "Ana", "person under title");
        confirm.reason.set_text("  spam  ");
        confirm.redact.set_active(true);
        confirm.form.action.emit_clicked();
        pump();

        assert_eq!(
            choice.borrow().clone(),
            Some(Choice {
                reason: Some("spam".to_owned()),
                redact: true,
            })
        );
    }

    #[test]
    fn enter_runs_only_safe_action() {
        skip_without_gtk!();
        let window = window();
        for action in [Action::Ban, Action::Kick] {
            let form = confirm(&window, action, "Ana", Rejoin::Open, "", true, |_| {});
            assert!(!form.reason.activates_default(), "{action:?}");
            assert_eq!(form.form.dialog.default_widget(), None, "{action:?}");
            form.form.dialog.close();
        }
        let unban = confirm(
            &window,
            Action::Unban,
            "Ana",
            Rejoin::Open,
            "",
            false,
            |_| {},
        );
        assert!(unban.reason.activates_default());
        assert!(unban.form.enter_runs());
        unban.form.dialog.close();
    }

    #[test]
    fn given_reason_fills_reason_field() {
        skip_without_gtk!();
        let window = window();
        let choice: Rc<RefCell<Option<Choice>>> = Rc::default();
        let seen = choice.clone();
        let confirm = confirm(
            &window,
            Action::Ban,
            "Ana",
            Rejoin::Open,
            "spam",
            false,
            move |choice| {
                seen.replace(Some(choice));
            },
        );
        pump();
        assert_eq!(confirm.reason.text(), "spam");
        confirm.form.action.emit_clicked();
        pump();
        assert_eq!(
            choice.borrow().clone().and_then(|choice| choice.reason),
            Some("spam".to_owned())
        );
    }

    #[test]
    fn cancel_gives_nothing() {
        skip_without_gtk!();
        let window = window();
        let called = Rc::new(RefCell::new(false));
        let seen = called.clone();
        let confirm = confirm(
            &window,
            Action::Kick,
            "Ana",
            Rejoin::Open,
            "",
            true,
            move |_| {
                seen.replace(true);
            },
        );
        pump();
        confirm.form.cancel.emit_clicked();
        pump();
        assert!(!*called.borrow(), "cancel runs nothing");
    }

    #[test]
    fn unban_has_no_destructive_style() {
        skip_without_gtk!();
        let window = window();
        let confirm = confirm(
            &window,
            Action::Unban,
            "Ana",
            Rejoin::Open,
            "",
            true,
            |_| {},
        );
        pump();
        assert!(!confirm.redact.is_visible());
        assert!(!confirm.form.action.has_css_class("destructive-action"));
    }

    #[test]
    fn no_redact_power_hides_control() {
        skip_without_gtk!();
        let window = window();
        let confirm = confirm(&window, Action::Ban, "Ana", Rejoin::Open, "", false, |_| {});
        pump();
        assert!(!confirm.redact.is_visible());
        assert!(confirm.form.action.has_css_class("destructive-action"));
    }
}
