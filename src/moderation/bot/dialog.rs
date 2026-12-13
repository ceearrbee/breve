//! The form for a bot command and the notice for one that can't be sent.

use std::rc::Rc;

use super::CommandText;

use adw::prelude::*;

use super::BotAction;

pub(crate) struct Confirm {
    pub(crate) form: crate::support::dialog::Form,
    pub(crate) reason: adw::EntryRow,
    pub(crate) preview: gtk::Label,
}

/// The exact text follows the reason as the user types it. `done` gets the text the user saw, and a
/// cancel doesn't call it.
pub(crate) fn confirm(
    parent: &impl IsA<gtk::Widget>,
    action: BotAction,
    destination: &str,
    name: &str,
    reason: &str,
    command: CommandText,
    done: impl Fn(String) + 'static,
) -> Confirm {
    let to_row = adw::ActionRow::builder()
        .title(gettextrs::gettext("Sent to"))
        .subtitle(glib::markup_escape_text(destination))
        .subtitle_selectable(true)
        .build();
    to_row.add_css_class("property");
    let reason_row = adw::EntryRow::builder()
        .title(gettextrs::gettext("Reason (optional)"))
        .text(reason)
        .build();
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    list.append(&to_row);
    list.append(&reason_row);

    let caption = gtk::Label::new(Some(&gettextrs::gettext("Message")));
    caption.set_xalign(0.0);
    caption.add_css_class("caption-heading");
    let preview = gtk::Label::builder()
        .label(shown_text(&command(reason)))
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .selectable(true)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .build();
    preview.add_css_class("monospace");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("card");
    card.append(&preview);

    let body = gtk::Label::builder()
        .label(heading_body(action, name))
        .xalign(0.0)
        .wrap(true)
        .build();
    let extra = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    extra.append(&body);
    extra.append(&list);
    extra.append(&caption);
    extra.append(&card);

    let verb = match action {
        BotAction::Ban => gettextrs::gettext("_Send Ban"),
        BotAction::Unban => gettextrs::gettext("_Send Unban"),
        BotAction::Kick => gettextrs::gettext("_Send Remove"),
    };
    let form =
        crate::support::dialog::Form::new(&gettextrs::gettext("Moderation Bot"), name, &verb);
    form.action.set_sensitive(command(reason).is_ok());
    if action != BotAction::Unban {
        form.set_destructive();
    }
    // Enter in the reason sends only an unban, which loses nothing.
    reason_row.set_activates_default(form.enter_runs());
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .child(&extra)
        .build();
    form.set_body(&scroll);
    let confirm = Confirm {
        form,
        reason: reason_row,
        preview,
    };
    let preview = confirm.preview.downgrade();
    let action_button = confirm.form.action.downgrade();
    let shown = Rc::clone(&command);
    confirm.reason.connect_changed(move |row| {
        let text = shown(row.text().trim());
        if let Some(preview) = preview.upgrade() {
            preview.set_label(&shown_text(&text));
        }
        if let Some(button) = action_button.upgrade() {
            button.set_sensitive(text.is_ok());
        }
    });
    let dialog = confirm.form.dialog.downgrade();
    let entry = confirm.reason.downgrade();
    confirm.form.action.connect_clicked(move |_| {
        let (Some(dialog), Some(entry)) = (dialog.upgrade(), entry.upgrade()) else {
            return;
        };
        let Ok(text) = command(entry.text().trim()) else {
            return;
        };
        dialog.close();
        done(text);
    });

    crate::moderation::dialog::present_over(&confirm.form.dialog, parent);
    confirm
}

fn shown_text(command: &Result<String, String>) -> String {
    match command {
        Ok(text) | Err(text) => text.clone(),
    }
}

fn heading_body(action: BotAction, name: &str) -> String {
    match action {
        BotAction::Ban => gettextrs::gettext("Sends the message below so the bot bans {name}."),
        BotAction::Unban => gettextrs::gettext("Sends the message below so the bot unbans {name}."),
        BotAction::Kick => gettextrs::gettext(
            "Sends the message below so the bot removes {name} from the rooms it protects.",
        ),
    }
    .replace("{name}", name)
}

pub(crate) fn destination_line(name: &str, address: &str) -> String {
    if name == address {
        name.to_owned()
    } else {
        format!("{name} ({address})")
    }
}

/// A toast would disappear too soon, and the user has something to fix.
pub(crate) fn refuse(parent: &impl IsA<gtk::Widget>, words: &str) {
    crate::moderation::report_refusal(
        parent,
        &gettextrs::gettext("Breve can't send the command"),
        words,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::pump;

    #[test]
    fn destination_names_room_and_input() {
        assert_eq!(
            destination_line("Spam Bot", "#spambot:example.org"),
            "Spam Bot (#spambot:example.org)"
        );
        assert_eq!(
            destination_line("!abc:example.org", "!abc:example.org"),
            "!abc:example.org",
            "no name to add"
        );
    }

    #[test]
    fn question_names_person() {
        assert!(heading_body(BotAction::Ban, "Ana").contains("bans Ana"));
        assert!(heading_body(BotAction::Unban, "Ana").contains("unbans Ana"));
        assert!(heading_body(BotAction::Kick, "Ana").contains("removes Ana"));
        assert!(!heading_body(BotAction::Kick, "Ana").contains("{name}"));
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
    fn enter_sends_only_unban() {
        skip_without_gtk!();
        let window = window();
        let command: CommandText = Rc::new(|reason| Ok(reason.to_owned()));
        for (action, enter) in [
            (BotAction::Ban, false),
            (BotAction::Kick, false),
            (BotAction::Unban, true),
        ] {
            let form = confirm(
                &window,
                action,
                "Bots",
                "Ana",
                "",
                Rc::clone(&command),
                |_| {},
            );
            assert_eq!(form.reason.activates_default(), enter, "{action:?}");
            assert_eq!(form.form.enter_runs(), enter, "{action:?}");
            form.form.dialog.close();
        }
    }

    #[test]
    fn preview_follows_reason() {
        skip_without_gtk!();
        let window = window();
        let command: CommandText = Rc::new(|reason| Ok(format!("!ban @a:b {reason}")));
        let sent: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let seen = sent.clone();
        let confirm = confirm(
            &window,
            BotAction::Ban,
            "Bots (#bots:b)",
            "Ana",
            "spam",
            command,
            move |text| seen.borrow_mut().push(text),
        );
        pump();
        let (entry, preview) = (confirm.reason.clone(), confirm.preview.clone());
        assert_eq!(preview.label(), "!ban @a:b spam", "initial reason shown");
        entry.set_text("scams");
        assert_eq!(preview.label(), "!ban @a:b scams");
        confirm.form.action.emit_clicked();
        assert_eq!(
            *sent.borrow(),
            vec!["!ban @a:b scams".to_owned()],
            "the text seen goes"
        );
    }

    #[test]
    fn misread_command_does_not_go() {
        skip_without_gtk!();
        let window = window();
        let command: CommandText = Rc::new(|reason| {
            if reason.is_empty() {
                Ok("!ban @a:b".to_owned())
            } else {
                Err("no list".to_owned())
            }
        });
        let sent: Rc<std::cell::RefCell<Vec<String>>> = Rc::default();
        let seen = sent.clone();
        let confirm = confirm(
            &window,
            BotAction::Ban,
            "Bots",
            "Ana",
            "spam",
            command,
            move |text| {
                seen.borrow_mut().push(text);
            },
        );
        pump();
        assert_eq!(confirm.preview.label(), "no list");
        assert!(!confirm.form.action.is_sensitive());
        confirm.reason.set_text("");
        assert!(confirm.form.action.is_sensitive());
        confirm.form.action.emit_clicked();
        assert_eq!(*sent.borrow(), vec!["!ban @a:b".to_owned()]);
    }

    #[test]
    fn refusal_appears_in_window() {
        skip_without_gtk!();
        let window = window();
        refuse(&window, "You are not in Bots. Join it first.");
        pump();
        assert!(window.visible_dialog().is_some());
    }
}
