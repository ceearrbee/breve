//! The Words step of Welcome Setup: four vocabulary sets with a live term comparison table.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ui::{clamp, column, heading};
use super::OnboardingSetup;
use crate::settings::{StoredChoice as _, Wording};
use crate::support::i18n::N_;

// The Matrix term and its word in each set, in the order of `Wording::ALL`. Literal: a
// translated term would itself change with the set.
const TERMS: [[&str; 4]; 4] = [
    ["room", "channel", "channel", "chat room"],
    ["space", "server", "workspace", "group"],
    ["direct message", "DM", "DM", "private message"],
    ["homeserver", "provider", "provider", "homeserver"],
];

pub(super) fn wording_name(set: Wording) -> String {
    gettextrs::gettext(match set {
        Wording::Matrix => N_("Matrix"),
        Wording::Discord => N_("Discord"),
        Wording::Slack => N_("Slack"),
        Wording::Classic => N_("Classic messenger"),
    })
}

fn wording_preview(set: Wording) -> String {
    let col = usize::try_from(set.index()).unwrap_or(0);
    TERMS
        .iter()
        .map(|row| row[col])
        .collect::<Vec<_>>()
        .join(", ")
}

impl OnboardingSetup {
    pub(super) fn words_page(&self) -> gtk::Widget {
        let page = column(16);
        page.append(&heading(&gettextrs::gettext("Select the words Breve uses")));
        let list = crate::support::widgets::boxed_list();
        let grid = gtk::Grid::builder()
            .column_spacing(24)
            .row_spacing(6)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(18)
            .margin_end(18)
            .halign(gtk::Align::Center)
            .build();
        let preview = gtk::Frame::builder()
            .css_classes(["card"])
            .child(&grid)
            .build();
        let note = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .css_classes(["caption", "dim-label"])
            .build();
        self.populate_word_rows(&list, &grid, &note);
        fill_terms(&grid, self.imp().words.get());
        sync_words_note(&note, self.imp().words.get());
        page.append(&list);
        page.append(&preview);
        page.append(&note);
        if !crate::support::wording::available() {
            list.set_sensitive(false);
            note.set_label(&gettextrs::gettext(
                "Only available when Breve is in English.",
            ));
        }
        clamp(&page, 540)
    }

    fn populate_word_rows(&self, list: &gtk::ListBox, grid: &gtk::Grid, note: &gtk::Label) {
        let mut group: Option<gtk::CheckButton> = None;
        for set in Wording::ALL.iter().copied() {
            let check = gtk::CheckButton::new();
            check.set_group(group.as_ref());
            group.get_or_insert_with(|| check.clone());
            check.set_active(set == self.imp().words.get());
            let row = adw::ActionRow::builder()
                .title(wording_name(set))
                .subtitle(wording_preview(set))
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            check.connect_toggled(glib::clone!(
                #[weak(rename_to = setup)]
                self,
                #[weak]
                grid,
                #[weak]
                note,
                move |check| {
                    if check.is_active() {
                        setup.imp().words.set(set);
                        crate::settings::set_wording(set);
                        fill_terms(&grid, set);
                        sync_words_note(&note, set);
                        setup.refresh_choice_rows();
                        setup.sync_next_button();
                    }
                }
            ));
            list.append(&row);
        }
    }
}

fn sync_words_note(note: &gtk::Label, chosen: Wording) {
    let restarts = super::steps::words_restart(
        crate::support::wording::available(),
        crate::support::wording::active().as_str(),
        chosen.as_str(),
    );
    if restarts {
        note.set_label(&gettextrs::gettext(
            "Breve will restart and continue at Layout.",
        ));
    } else {
        note.set_label(&gettextrs::gettext(
            "You can change this anytime in Settings.",
        ));
    }
}

#[expect(clippy::expect_used, reason = "build invariant")]
fn fill_terms(grid: &gtk::Grid, set: Wording) {
    while let Some(child) = grid.first_child() {
        grid.remove(&child);
    }
    let column = usize::try_from(set.index()).unwrap_or(0);
    for (row, terms) in TERMS.iter().enumerate() {
        let row = i32::try_from(row).expect("four rows");
        let matrix = gtk::Label::builder()
            .label(terms[0])
            .xalign(1.0)
            .css_classes(["dim-label"])
            .build();
        let word = gtk::Label::builder()
            .label(terms[column])
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        grid.attach(&matrix, 0, row, 1, 1);
        grid.attach(&word, 1, row, 1, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_wording_has_all_terms() {
        assert_eq!(TERMS[0].len(), Wording::ALL.len());
        assert!(TERMS.iter().flatten().all(|word| !word.is_empty()));
    }

    #[test]
    fn terms_match_help() {
        let help = include_str!("../../../help/C/appearance.page");
        for terms in TERMS {
            for word in terms {
                assert!(help.contains(word), "{word}");
            }
        }
    }
}
