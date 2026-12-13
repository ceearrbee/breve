//! Dialog that asks for the account password before an action the homeserver guards, plus the
//! fields shared by dialogs that ask for a secret.

use adw::prelude::*;

use super::widgets::confirm_dialog;

/// A password dialog over [`confirm_dialog`]. Enter confirms, and the verb stays off while the
/// field is empty. `on_password` gets the text only on consent. The caller presents the dialog
/// and can connect to its response to learn about a cancel.
pub(crate) fn password_dialog(
    heading: &str,
    body: &str,
    verb: &str,
    appearance: adw::ResponseAppearance,
    on_password: impl Fn(String) + 'static,
) -> adw::AlertDialog {
    let row = password_row(&gettextrs::gettext("Password"));
    let field = row.clone();
    let dialog = confirm_dialog(heading, body, verb, appearance, move || {
        on_password(field.text().to_string());
    });
    dialog.set_extra_child(Some(&field_list(&[row.upcast_ref()])));
    dialog.set_default_response(Some("confirm"));
    dialog.set_response_enabled("confirm", false);
    row.connect_changed(weak!(dialog, move |row| dialog
        .set_response_enabled("confirm", !row.text().is_empty())));
    dialog
}

/// A titled password field for a list in a dialog; Enter confirms.
pub(crate) fn password_row(title: &str) -> adw::PasswordEntryRow {
    let row = adw::PasswordEntryRow::new();
    row.set_title(title);
    row.set_activates_default(true);
    row
}

/// A boxed list of `rows` for the extra child of a dialog. Each row's title names it, and no
/// field relies on a placeholder as its only label.
pub(crate) fn field_list(rows: &[&gtk::Widget]) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    for row in rows {
        list.append(*row);
    }
    list
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PairProblem {
    /// The first field has fewer than this many characters.
    TooShort(usize),
    NotSame,
}

impl PairProblem {
    /// The problem with `first` and `again`, or `None`. An empty repeat field isn't an error yet.
    /// `min` counts characters.
    pub(crate) fn of(first: &str, again: &str, min: usize) -> Option<Self> {
        let count = first.chars().count();
        if count > 0 && count < min {
            return Some(Self::TooShort(min));
        }
        (!again.is_empty() && first != again).then_some(Self::NotSame)
    }

    pub(crate) fn on_first(self) -> bool {
        matches!(self, Self::TooShort(_))
    }

    pub(crate) fn words(self) -> String {
        match self {
            Self::TooShort(min) => gettextrs::ngettext(
                "Enter at least {count} character.",
                "Enter at least {count} characters.",
                u32::try_from(min).unwrap_or(u32::MAX),
            )
            .replace("{count}", &min.to_string()),
            Self::NotSame => gettextrs::gettext("The two fields don't match."),
        }
    }
}

/// Shows the problem of a pair under it and on the field at fault, or clears it.
pub(crate) fn show_pair_problem(
    label: &gtk::Label,
    first: &impl IsA<gtk::Widget>,
    again: &impl IsA<gtk::Widget>,
    problem: Option<PairProblem>,
) {
    let words = problem.map(PairProblem::words);
    let on_first = problem.is_some_and(PairProblem::on_first);
    set_label(label, words.as_deref());
    mark(first, words.as_deref().filter(|_| on_first));
    mark(again, words.as_deref().filter(|_| !on_first));
}

pub(crate) fn problem_label() -> gtk::Label {
    let label = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .margin_top(6)
        .visible(false)
        .build();
    label.add_css_class("error");
    label.add_css_class("caption");
    label
}

fn set_label(label: &gtk::Label, problem: Option<&str>) {
    label.set_label(problem.unwrap_or_default());
    label.set_visible(problem.is_some());
}

fn mark(row: &impl IsA<gtk::Widget>, problem: Option<&str>) {
    let row: &gtk::Widget = row.as_ref();
    if let Some(text) = problem {
        row.add_css_class("error");
        row.update_property(&[gtk::accessible::Property::Description(text)]);
    } else {
        row.remove_css_class("error");
        row.reset_property(gtk::AccessibleProperty::Description);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    fn dialog_with(
        submitted: &Rc<RefCell<Vec<String>>>,
    ) -> (adw::AlertDialog, adw::PasswordEntryRow) {
        let seen = submitted.clone();
        let dialog = password_dialog(
            "Sign out this device?",
            "Enter your account password to confirm.",
            "Sign Out",
            adw::ResponseAppearance::Destructive,
            move |password| seen.borrow_mut().push(password),
        );
        let entry = dialog
            .extra_child()
            .and_then(|child| crate::support::widgets::descendant::<adw::PasswordEntryRow>(&child))
            .expect("a password field");
        (dialog, entry)
    }

    #[test]
    fn field_confirms_on_enter() {
        skip_without_gtk!();
        let submitted = Rc::default();
        let (dialog, entry) = dialog_with(&submitted);
        assert_eq!(entry.title(), "Password");
        assert!(entry.activates_default());
        assert_eq!(dialog.default_response().as_deref(), Some("confirm"));
        assert_eq!(dialog.close_response(), "cancel");
    }

    #[test]
    fn verb_waits_for_password() {
        skip_without_gtk!();
        let submitted = Rc::default();
        let (dialog, entry) = dialog_with(&submitted);
        assert!(!dialog.is_response_enabled("confirm"));
        entry.set_text("x");
        assert!(dialog.is_response_enabled("confirm"));
        entry.set_text("");
        assert!(!dialog.is_response_enabled("confirm"));
    }

    #[test]
    fn only_consent_gives_password() {
        skip_without_gtk!();
        let submitted = Rc::default();
        let (dialog, entry) = dialog_with(&submitted);
        entry.set_text("hunter2");
        dialog.emit_by_name::<()>("response", &[&"cancel"]);
        assert!(submitted.borrow().is_empty(), "cancel gives no password");
        dialog.emit_by_name::<()>("response", &[&"confirm"]);
        assert_eq!(*submitted.borrow(), ["hunter2"]);
    }

    #[test]
    fn pair_says_why_blocked() {
        assert_eq!(PairProblem::of("", "", 8), None, "empty form: no fault");
        assert_eq!(PairProblem::of("long enough", "", 8), None, "no repeat yet");
        assert_eq!(PairProblem::of("same", "same", 1), None);
        assert_eq!(PairProblem::of("one", "two", 1), Some(PairProblem::NotSame));
        assert_eq!(
            PairProblem::of("short", "other", 8),
            Some(PairProblem::TooShort(8)),
            "the length comes first"
        );
        assert!(PairProblem::TooShort(8).on_first());
        assert!(!PairProblem::NotSame.on_first());
        assert!(PairProblem::TooShort(8).words().contains('8'));
        assert!(PairProblem::NotSame.words().contains("don't match"));
    }

    #[test]
    fn pair_marks_field_at_fault() {
        skip_without_gtk!();
        let label = problem_label();
        let (first, again) = (password_row("One"), password_row("Two"));
        show_pair_problem(&label, &first, &again, Some(PairProblem::TooShort(8)));
        assert!(label.is_visible());
        assert!(first.has_css_class("error"));
        assert!(!again.has_css_class("error"));
        show_pair_problem(&label, &first, &again, Some(PairProblem::NotSame));
        assert!(!first.has_css_class("error"));
        assert!(again.has_css_class("error"));
        show_pair_problem(&label, &first, &again, None);
        assert!(!label.is_visible());
        assert!(!again.has_css_class("error"));
    }
}
