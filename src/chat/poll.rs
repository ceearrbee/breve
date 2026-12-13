//! Create Poll form (2 to 20 answers). The attach menu and `/poll` open it.
//! Valid input sends [`TimelineCommand::SendPoll`].

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::events::poll::start::PollKind;

use super::ChatView;
use crate::matrix::TimelineCommand;
use crate::models::RoomObject;

// MSC3381 caps a poll at 20 answers.
const MAX_ANSWERS: usize = 20;
const MIN_ANSWERS: usize = 2;

impl ChatView {
    pub(super) fn present_poll_dialog(&self) {
        self.present_poll_dialog_prefilled(String::new(), Vec::new());
    }

    /// Prefilled from `/poll`, with blank rows added up to [`MIN_ANSWERS`].
    pub(super) fn present_poll_dialog_prefilled(&self, question: String, answers: Vec<String>) {
        let room = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(RoomObject::display_name)
            .unwrap_or_default();
        let form = crate::support::dialog::Form::new(
            &gettextrs::gettext("Create Poll"),
            &room,
            &gettextrs::gettext("_Create"),
        );
        let (dialog, create) = (form.dialog.clone(), form.action.clone());

        let question_row = adw::EntryRow::builder()
            .title(gettextrs::gettext("Question"))
            .input_hints(crate::support::widgets::PROSE)
            .text(question)
            .activates_default(true)
            .build();
        let question_group = adw::PreferencesGroup::new();
        question_group.add(&question_row);

        let list_ref = glib::WeakRef::<gtk::ListBox>::new();
        // Set once the poll goes out, so an edit during the close animation can't enable Create.
        let sent = Rc::new(std::cell::Cell::new(false));
        let refresh_sent = Rc::clone(&sent);
        let refresh: Rc<dyn Fn()> = Rc::new(glib::clone!(
            #[weak]
            question_row,
            #[weak]
            create,
            #[strong]
            list_ref,
            move || {
                let answers = list_ref
                    .upgrade()
                    .map_or(0, |list| collect_answers(&list).len());
                create.set_sensitive(
                    !refresh_sent.get() && poll_ready(&question_row.text(), answers),
                );
            }
        ));
        question_row.connect_changed(glib::clone!(
            #[strong]
            refresh,
            move |_| refresh()
        ));
        let (answers_group, answers_list, add) = build_answers_section(answers, &refresh);
        list_ref.set(Some(&answers_list));
        refresh();
        let (options_group, kind_row, selections_row) = build_options_section();

        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&question_group);
        content.append(&answers_group);
        content.append(&add);
        content.append(&options_group);

        create.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            dialog,
            #[weak]
            question_row,
            #[weak]
            answers_list,
            #[weak]
            kind_row,
            #[weak]
            selections_row,
            move |create| {
                if sent.get() {
                    return;
                }
                if view.create_poll_from_dialog(
                    &question_row,
                    &answers_list,
                    &kind_row,
                    &selections_row,
                ) {
                    // The dialog animates out, so a second click must not send it again.
                    sent.set(true);
                    create.set_sensitive(false);
                    dialog.close();
                }
            }
        ));

        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&content)
            .build();
        form.set_body(&scroll);
        dialog.present(Some(self));
    }

    // Returns whether the poll was sent, and `false` keeps the dialog open.
    fn create_poll_from_dialog(
        &self,
        question_row: &adw::EntryRow,
        answers_list: &gtk::ListBox,
        kind_row: &adw::ComboRow,
        selections_row: &adw::SpinRow,
    ) -> bool {
        let question = question_row.text().trim().to_owned();
        let answers = collect_answers(answers_list);
        if question.is_empty() {
            self.toast(&gettextrs::gettext("Add a question"));
            return false;
        }
        if answers.len() < MIN_ANSWERS {
            self.toast(&gettextrs::gettext("Add at least two answers"));
            return false;
        }
        let kind = if kind_row.selected() == 0 {
            PollKind::Disclosed
        } else {
            PollKind::Undisclosed
        };
        self.send_command(TimelineCommand::SendPoll {
            question,
            max_selections: selections_capped(selections_row, answers.len()),
            answers,
            kind,
        });
        true
    }
}

// Truncates to [`MAX_ANSWERS`] (more can't be sent), pads with blanks to [`MIN_ANSWERS`].
fn seed_answers(mut seeded: Vec<String>) -> Vec<String> {
    seeded.truncate(MAX_ANSWERS);
    while seeded.len() < MIN_ANSWERS {
        seeded.push(String::new());
    }
    seeded
}

fn can_add_answer(rows: usize) -> bool {
    rows < MAX_ANSWERS
}

fn build_answers_section(
    seeded: Vec<String>,
    refresh: &Rc<dyn Fn()>,
) -> (adw::PreferencesGroup, gtk::ListBox, gtk::Button) {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Answers"))
        .build();
    let list = crate::support::widgets::boxed_list();
    group.add(&list);
    let add = gtk::Button::builder()
        .label(gettextrs::gettext("Add Answer"))
        .halign(gtk::Align::Start)
        .css_classes(["flat"])
        .margin_top(6)
        .build();
    for text in seed_answers(seeded) {
        append_answer_row(&list, &text, &add, refresh);
    }
    add.set_sensitive(can_add_answer(answer_row_count(&list)));
    add.connect_clicked(glib::clone!(
        #[weak]
        list,
        #[strong]
        refresh,
        move |button| {
            append_answer_row(&list, "", button, &refresh);
            button.set_sensitive(can_add_answer(answer_row_count(&list)));
        }
    ));
    (group, list, add)
}

fn build_options_section() -> (adw::PreferencesGroup, adw::ComboRow, adw::SpinRow) {
    let kind_row = adw::ComboRow::builder()
        .title(gettextrs::gettext("Poll type"))
        .subtitle(gettextrs::gettext(
            "Choose when results are visible. Only you or a moderator can end the poll.",
        ))
        .model(&gtk::StringList::new(&[
            &gettextrs::gettext("Results visible"),
            &gettextrs::gettext("Results hidden until the end"),
        ]))
        .build();
    let max = f64::from(u16::try_from(MAX_ANSWERS).unwrap_or(u16::MAX));
    let selections_row = adw::SpinRow::builder()
        .title(gettextrs::gettext("Selections per voter"))
        .adjustment(&gtk::Adjustment::new(1.0, 1.0, max, 1.0, 1.0, 0.0))
        .build();
    let group = adw::PreferencesGroup::new();
    group.add(&kind_row);
    group.add(&selections_row);
    (group, kind_row, selections_row)
}

fn poll_ready(question: &str, answers: usize) -> bool {
    !question.trim().is_empty() && answers >= MIN_ANSWERS
}

// Clamped to `1..=answer_count`.
fn selections_capped(selections_row: &adw::SpinRow, answer_count: usize) -> u8 {
    // The adjustment bounds the value to a small positive integer range.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let requested = selections_row.value().round() as usize;
    u8::try_from(requested.clamp(1, answer_count)).unwrap_or(1)
}

// A removal makes room and re-enables `add`.
fn append_answer_row(list: &gtk::ListBox, text: &str, add: &gtk::Button, refresh: &Rc<dyn Fn()>) {
    let row = adw::EntryRow::builder()
        .title(gettextrs::gettext("Answer"))
        .input_hints(crate::support::widgets::PROSE)
        .text(text)
        .activates_default(true)
        .build();
    row.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    let remove = gtk::Button::builder()
        .icon_name("edit-delete-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    crate::support::widgets::name_control(&remove, &gettextrs::gettext("Remove answer"));
    remove.connect_clicked(glib::clone!(
        #[weak]
        list,
        #[weak]
        row,
        #[weak]
        add,
        #[strong]
        refresh,
        move |_| {
            if answer_row_count(&list) > MIN_ANSWERS {
                list.remove(&row);
                add.set_sensitive(can_add_answer(answer_row_count(&list)));
                refresh();
            }
        }
    ));
    row.add_suffix(&remove);
    list.append(&row);
}

fn answer_row_count(list: &gtk::ListBox) -> usize {
    let mut count = 0;
    let mut child = list.first_child();
    while let Some(widget) = child {
        if widget.downcast_ref::<adw::EntryRow>().is_some() {
            count += 1;
        }
        child = widget.next_sibling();
    }
    count
}

// Non-empty trimmed texts, in row order.
fn collect_answers(list: &gtk::ListBox) -> Vec<String> {
    let mut answers = Vec::new();
    let mut child = list.first_child();
    while let Some(widget) = child {
        if let Some(row) = widget.downcast_ref::<adw::EntryRow>() {
            let text = row.text().trim().to_owned();
            if !text.is_empty() {
                answers.push(text);
            }
        }
        child = widget.next_sibling();
    }
    answers
}

#[cfg(test)]
mod tests {
    fn noop() -> std::rc::Rc<dyn Fn()> {
        std::rc::Rc::new(|| {})
    }

    use super::*;

    #[test]
    fn poll_needs_question_two_answers() {
        assert!(poll_ready("Lunch?", MIN_ANSWERS));
        assert!(poll_ready("Lunch?", MAX_ANSWERS));
        assert!(!poll_ready("Lunch?", MIN_ANSWERS - 1));
        assert!(!poll_ready("   ", MIN_ANSWERS), "spaces are no question");
        assert!(!poll_ready("", 0));
    }

    fn texts(count: usize) -> Vec<String> {
        (0..count).map(|n| format!("answer {n}")).collect()
    }

    #[test]
    fn dialog_seed_stops_at_cap() {
        assert_eq!(seed_answers(texts(MAX_ANSWERS)).len(), MAX_ANSWERS);
        let seeded = seed_answers(texts(5000));
        assert_eq!(seeded.len(), MAX_ANSWERS);
        assert_eq!(seeded[0], "answer 0");
        assert_eq!(
            seeded[MAX_ANSWERS - 1],
            format!("answer {}", MAX_ANSWERS - 1)
        );
    }

    #[test]
    fn dialog_seed_fills_to_minimum() {
        assert_eq!(seed_answers(Vec::new()), vec![String::new(); MIN_ANSWERS]);
        assert_eq!(
            seed_answers(texts(1)),
            vec!["answer 0".to_owned(), String::new()]
        );
        assert_eq!(seed_answers(texts(3)).len(), 3);
    }

    #[test]
    fn row_fits_only_under_cap() {
        assert!(can_add_answer(MIN_ANSWERS));
        assert!(can_add_answer(MAX_ANSWERS - 1));
        assert!(!can_add_answer(MAX_ANSWERS));
        assert!(!can_add_answer(MAX_ANSWERS + 1));
    }

    #[test]
    fn add_follows_row_count() {
        skip_without_gtk!();
        let (_, list, add) = build_answers_section(texts(MAX_ANSWERS), &noop());
        assert_eq!(answer_row_count(&list), MAX_ANSWERS);
        assert!(!add.is_sensitive(), "full dialog");

        let (_, short, add_short) = build_answers_section(texts(5000), &noop());
        assert_eq!(answer_row_count(&short), MAX_ANSWERS);
        assert!(!add_short.is_sensitive());

        let (_, few, add_few) = build_answers_section(texts(3), &noop());
        assert!(add_few.is_sensitive());
        add_few.emit_clicked();
        assert_eq!(answer_row_count(&few), 4);
    }
}
