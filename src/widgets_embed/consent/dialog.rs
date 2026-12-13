//! Consent alerts for a widget: a check per capability line, and Allow, Allow Once and Deny.

use adw::prelude::*;

use super::text::Line;
use super::Identity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConsentResponse {
    /// Keep the selected capabilities for the next open.
    Allow(Vec<String>),
    /// The selected capabilities, for this open only.
    Once(Vec<String>),
    Deny,
}

const NAME_CHARS: usize = 80;

fn heading(template: &str, name: &str) -> String {
    template.replace("{}", crate::support::chars::prefix(name, NAME_CHARS))
}

pub(crate) async fn ask(
    parent: &impl IsA<gtk::Widget>,
    name: &str,
    lines: &[Line],
) -> ConsentResponse {
    let dialog = alert(
        &heading(&gettextrs::gettext("Grant Permissions to {}?"), name),
        &gettextrs::gettext("Uncheck items you don't want to allow."),
    );
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("boxed-list");
    let checks: Vec<(gtk::CheckButton, Vec<String>)> = lines
        .iter()
        .map(|line| {
            let check = gtk::CheckButton::new();
            check.set_active(line.checked);
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&line.text).as_str())
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            list.append(&row);
            (check, line.capabilities.clone())
        })
        .collect();
    dialog.set_extra_child(Some(&list));
    let response = run(&dialog, parent).await;
    let selected = || -> Vec<String> {
        checks
            .iter()
            .filter(|(check, _)| check.is_active())
            .flat_map(|(_, caps)| caps.iter().cloned())
            .collect()
    };
    match response.as_str() {
        "allow" => ConsentResponse::Allow(selected()),
        "once" => ConsentResponse::Once(selected()),
        _ => ConsentResponse::Deny,
    }
}

/// Asks whether the widget `name` can know who the user is (`OpenID`). Allow and Deny are kept. A
/// dialog close refuses this request only.
pub(crate) async fn ask_identity(parent: &impl IsA<gtk::Widget>, name: &str) -> Identity {
    let dialog = alert(
        &heading(&gettextrs::gettext("Allow {} to See Your User ID?"), name),
        &gettextrs::gettext(
            "This widget wants to see your Matrix user ID. Your choice is saved on this device.",
        ),
    );
    dialog.set_close_response("dismiss");
    match run(&dialog, parent).await.as_str() {
        "allow" => Identity::Allow,
        "once" => Identity::Once,
        "deny" => Identity::Deny,
        _ => Identity::Dismiss,
    }
}

/// Asks whether the sticker picker `name` can send a sticker to the conversation. Allow and Deny
/// are kept. A dialog close refuses this sticker only.
pub(crate) async fn ask_sticker(parent: &impl IsA<gtk::Widget>, name: &str) -> Identity {
    let dialog = alert(
        &heading(&gettextrs::gettext("Allow {} to Send Stickers?"), name),
        &gettextrs::gettext(
            "Allow this sticker picker to send stickers you select to the conversation? \
             Your choice is saved on this device.",
        ),
    );
    dialog.set_close_response("dismiss");
    match run(&dialog, parent).await.as_str() {
        "allow" => Identity::Allow,
        "once" => Identity::Once,
        "deny" => Identity::Deny,
        _ => Identity::Dismiss,
    }
}

fn alert(heading: &str, body: &str) -> adw::AlertDialog {
    let dialog = crate::support::widgets::alert(
        Some(heading),
        Some(body),
        &[
            ("deny", &gettextrs::gettext("_Deny")),
            ("once", &gettextrs::gettext("Allow _Once")),
            ("allow", &gettextrs::gettext("_Allow")),
        ],
    );
    dialog.set_response_appearance("allow", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("deny"));
    dialog
}

async fn run(dialog: &adw::AlertDialog, parent: &impl IsA<gtk::Widget>) -> String {
    dialog
        .clone()
        .choose_future(Some(parent.as_ref()))
        .await
        .to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_name_cut_in_heading() {
        let name = "x".repeat(10_000);
        let line = super::heading("Allow {} to Do These Things?", &name);
        assert!(line.chars().count() < 120);
        assert!(line.starts_with("Allow xxx"));
    }
}
