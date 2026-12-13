//! Note shown once, the first time a room joined through the sheet opens. It lists the risks the
//! sheet named and says where to leave, block a user or report.

use std::collections::HashMap;

use adw::subclass::prelude::*;

use super::ChatView;
use crate::support::session_scope::{LocalScoped, LocalScopedKey};

thread_local! {
    static JUST_JOINED: LocalScoped<HashMap<String, Vec<String>>> =
        const { LocalScoped::new(HashMap::new) };
}

/// `risks` show the next time the room opens.
pub(crate) fn note_join(room_id: &str, risks: Vec<String>) {
    JUST_JOINED.with_borrow_mut(|held| held.insert(room_id.to_owned(), risks));
}

fn take(room_id: &str) -> Option<Vec<String>> {
    JUST_JOINED.with_borrow_mut(|held| held.remove(room_id))
}

pub(crate) fn note_text(risks: &[String]) -> String {
    let help = gettextrs::gettext(
        "To leave, block a person or report a message, use the room menu or the message menu.",
    );
    if risks.is_empty() {
        help
    } else {
        format!("{}. {help}", risks.join(". "))
    }
}

impl ChatView {
    pub(super) fn show_start_note(&self, room_id: &str, name: &str) {
        let note = self.imp().start_note.get();
        let Some(risks) = take(room_id) else {
            note.set_revealed(false);
            return;
        };
        note.set_title(&gettextrs::gettext("You joined {room}").replace("{room}", name));
        note.set_subtitle(Some(&note_text(&risks)));
        note.set_icon_name(Some("dialog-information-symbolic"));
        note.set_button_label(Some(&gettextrs::gettext("Close")));
        note.connect_button_clicked(|note| note.set_revealed(false));
        note.set_revealed(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_shows_once_names_risks() {
        note_join("!r:example.org", vec!["Not encrypted".to_owned()]);
        assert_eq!(
            take("!r:example.org"),
            Some(vec!["Not encrypted".to_owned()])
        );
        assert_eq!(take("!r:example.org"), None, "second open shows none");
        assert!(note_text(&["Not encrypted".to_owned()]).starts_with("Not encrypted. To leave"));
        assert!(note_text(&[]).starts_with("To leave"));
    }
}
