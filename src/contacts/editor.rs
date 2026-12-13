//! Editor page for one contact card, in the profile window (`crate::new_conversation::profile`).
//! The nickname saves on apply. [`crate::support::debounce::coalesce`] debounces the note.

use adw::prelude::*;

use crate::dialogs::sidebar_window::SidebarWindow;
use crate::shell::cue_row::cue_at;

const NOTE_SAVE_DELAY_MS: u64 = 700;

pub(crate) fn add_notes_page(shell: &SidebarWindow, user_id: &str) {
    let (page, _, _, _) = build_notes_page(user_id);
    shell.add_page(
        &page,
        &gettextrs::gettext("Notes"),
        "document-edit-symbolic",
    );
}

fn build_notes_page(
    user_id: &str,
) -> (
    adw::PreferencesPage,
    adw::EntryRow,
    gtk::TextView,
    adw::ComboRow,
) {
    let page = adw::PreferencesPage::new();
    let card = super::card(user_id);

    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Your notes"))
        .description(gettextrs::gettext(
            "Other users can't read this, and this person never sees it. It syncs to your devices through your homeserver, which stores it unencrypted.",
        ))
        .build();

    let nickname = adw::EntryRow::builder()
        .title(gettextrs::gettext("Nickname"))
        .input_purpose(gtk::InputPurpose::Name)
        .text(card.nickname.unwrap_or_default())
        .show_apply_button(true)
        .build();
    group.add(&nickname);
    let cue = cue_row(card.sound.as_deref());
    group.add(&cue);
    page.add(&group);

    let note_group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Note"))
        .build();
    let note_view = note_box(&note_group, card.note.as_deref().unwrap_or_default());
    page.add(&note_group);

    connect_save(&nickname, &note_view, &cue, user_id);
    (page, nickname, note_view, cue)
}

fn cue_row(stored: Option<&str>) -> adw::ComboRow {
    crate::shell::cue_row::cue_row(
        &gettextrs::gettext("Sound"),
        &gettextrs::gettext("Sound played for messages from this person"),
        &gettextrs::gettext("Standard theme"),
        stored,
    )
}

fn note_box(group: &adw::PreferencesGroup, text: &str) -> gtk::TextView {
    let view = gtk::TextView::builder()
        .input_hints(crate::support::widgets::PROSE)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .accessible_role(gtk::AccessibleRole::TextBox)
        .build();
    view.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Note about this person",
    ))]);
    view.buffer().set_text(text);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(140)
        .child(&view)
        .build();
    scroller.add_css_class("card");
    group.add(&scroller);
    view
}

// Saves on nickname apply, on cue change and once typing in the note pauses. Each write
// contains the whole card.
fn connect_save(
    nickname: &adw::EntryRow,
    note: &gtk::TextView,
    cue: &adw::ComboRow,
    user_id: &str,
) {
    // Weak. The handlers live on these widgets, and a strong capture would be a cycle that
    // keeps the page alive after its window closes.
    let save = {
        let (nickname, note, cue, user_id) = (
            nickname.downgrade(),
            note.downgrade(),
            cue.downgrade(),
            user_id.to_owned(),
        );
        move || {
            let (Some(nickname), Some(note), Some(cue)) =
                (nickname.upgrade(), note.upgrade(), cue.upgrade())
            else {
                return;
            };
            let buffer = note.buffer();
            let (start, end) = buffer.bounds();
            let text = buffer.text(&start, &end, false);
            if !super::set_card(&user_id, &nickname.text(), &text, cue_at(cue.selected())) {
                crate::support::widgets::toast_near(
                    &nickname,
                    &gettextrs::gettext("The contact cards haven't loaded. Try again."),
                );
            }
        }
    };
    let save = std::rc::Rc::new(save);

    nickname.connect_apply({
        let save = std::rc::Rc::clone(&save);
        move |_| save()
    });
    cue.connect_selected_notify({
        let save = std::rc::Rc::clone(&save);
        move |_| save()
    });

    // Only a note typed since the last save writes the card on unmap.
    let unsaved = std::rc::Rc::new(std::cell::Cell::new(false));
    let deferred = crate::support::debounce::coalesce_kept(NOTE_SAVE_DELAY_MS, {
        let (save, unsaved) = (std::rc::Rc::clone(&save), std::rc::Rc::clone(&unsaved));
        move || {
            unsaved.set(false);
            save();
        }
    });
    note.buffer().connect_changed({
        let unsaved = std::rc::Rc::clone(&unsaved);
        move |_| {
            unsaved.set(true);
            deferred();
        }
    });

    // A window closed before the delay elapses must not lose the note. Unmap fires while
    // the widgets are still alive.
    note.connect_unmap(move |_| {
        if unsaved.replace(false) {
            save();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{build_notes_page, NOTE_SAVE_DELAY_MS};
    use crate::shell::cue_row::selected_cue;
    use adw::prelude::*;

    #[test]
    fn nickname_page_writes_applied_card() {
        skip_without_gtk!();
        assert!(super::super::set_card(
            "@alice:example.org",
            "Ana",
            "Met at work",
            Some("bell")
        ));
        let (_page, nickname, note, cue) = build_notes_page("@alice:example.org");
        assert_eq!(cue.selected(), selected_cue(Some("bell")));
        assert!(cue.selected() > 0);
        assert_eq!(nickname.text(), "Ana");
        let buffer = note.buffer();
        let (start, end) = buffer.bounds();
        assert_eq!(buffer.text(&start, &end, false), "Met at work");

        // An applied nickname writes the whole card and the note survives it.
        nickname.set_text("Anastasia");
        nickname.emit_by_name::<()>("apply", &[]);
        assert_eq!(
            super::super::display_name("@alice:example.org", "Ana"),
            "Anastasia"
        );
        assert_eq!(
            super::super::note("@alice:example.org").as_deref(),
            Some("Met at work")
        );
        assert_eq!(
            super::super::sound("@alice:example.org").as_deref(),
            Some("bell")
        );
    }

    #[test]
    fn typed_note_written_after_delay() {
        skip_without_gtk!();
        let (_page, _nickname, note, _cue) = build_notes_page("@bob:example.org");
        note.buffer().set_text("Met at the conference");
        assert_eq!(super::super::note("@bob:example.org"), None);

        let deadline =
            std::time::Instant::now() + std::time::Duration::from_millis(NOTE_SAVE_DELAY_MS * 10);
        let context = glib::MainContext::default();
        while super::super::note("@bob:example.org").is_none() {
            assert!(std::time::Instant::now() < deadline, "note never written");
            context.iteration(true);
        }
        assert_eq!(
            super::super::note("@bob:example.org").as_deref(),
            Some("Met at the conference")
        );
    }

    #[test]
    fn emptied_card_leaves_no_name() {
        skip_without_gtk!();
        assert!(super::super::set_card(
            "@carol:example.org",
            "Cai",
            "",
            None
        ));
        let (_page, nickname, _note, _cue) = build_notes_page("@carol:example.org");
        nickname.set_text("");
        nickname.emit_by_name::<()>("apply", &[]);
        // The row falls back to the name from the homeserver and never to blank.
        assert_eq!(
            super::super::display_name("@carol:example.org", "Caiden"),
            "Caiden"
        );
    }
}
