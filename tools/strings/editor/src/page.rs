// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The page of one string: its source text, an edit field per form, the checks and its places.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use adw::prelude::*;

use breve_strings::checks::Level;

use crate::state::State;
use crate::window::Ui;

const PLACES: usize = 12;
const AROUND: usize = 4;

pub struct Page {
    pub widget: gtk::Widget,
    pub title: String,
    index: usize,
    checks: adw::PreferencesGroup,
    check_rows: RefCell<Vec<gtk::Widget>>,
    fields: Vec<gtk::TextView>,
    terms: crate::terms_group::TermsGroup,
    reviewed: gtk::Button,
    pub(crate) apply_button: gtk::Button,
    ui: Weak<Ui>,
}

pub fn build(ui: &Rc<Ui>, index: usize) -> Rc<Page> {
    let draft = ui.state.draft.borrow();
    let entry = draft.entries[index].clone();
    let sources = draft.sources(index);
    let texts = draft.texts(index).to_vec();
    drop(draft);

    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    let buffers: Rc<RefCell<Vec<gtk::TextBuffer>>> = Rc::default();
    let mut fields = Vec::new();
    for (form, (source, text)) in sources.iter().zip(&texts).enumerate() {
        let (group, field) = text_group(ui, index, form, sources.len(), source, text);
        let buffer = field.buffer();
        fields.push(field);
        if form == 0 {
            group.set_header_suffix(Some(&reset_button(ui, index, &buffers)));
        }
        buffers.borrow_mut().push(buffer);
        body.append(&group);
    }
    let checks = adw::PreferencesGroup::builder().title("Checks").build();
    body.append(&checks);
    let terms = crate::terms_group::TermsGroup::new();
    body.append(&terms.group);
    body.append(&crate::similar_group::build(ui, index));
    body.append(&places_group(&ui.state, &entry));

    let clamp = adw::Clamp::builder().maximum_size(820).child(&body).build();
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build();
    let view = adw::ToolbarView::new();
    let bar = header();
    let apply = gtk::Button::builder()
        .label("Apply")
        .tooltip_text("Write the edits to the source and commit them (Ctrl+Enter)")
        .sensitive(false)
        .build();
    apply.connect_clicked(|button| {
        let _ = button.activate_action("win.apply", None);
    });
    ui.show_while_collapsed(&apply);
    bar.pack_end(&apply);
    let reviewed = gtk::Button::builder()
        .action_name("win.review")
        .tooltip_text("Mark the string reviewed and go to the next one (Ctrl+M)")
        .build();
    bar.pack_start(&reviewed);
    view.add_top_bar(&bar);
    view.set_content(Some(&scroller));
    let title: String = entry
        .id
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect();
    let page = Rc::new(Page {
        widget: view.upcast(),
        title,
        index,
        checks,
        check_rows: RefCell::default(),
        fields,
        terms,
        reviewed,
        apply_button: apply,
        ui: Rc::downgrade(ui),
    });
    page.refresh_checks(&ui.state);
    if let Some(first) = buffers.borrow().first() {
        first.place_cursor(&first.end_iter());
    }
    page
}

impl Page {
    pub fn focus(&self) {
        if let Some(field) = self.fields.first() {
            field.grab_focus();
        }
    }

    pub fn refresh_checks(&self, state: &State) {
        for row in self.check_rows.borrow_mut().drain(..) {
            self.checks.remove(&row);
        }
        let problems = state.problems(self.index);
        let mut rows: Vec<gtk::Widget> = problems
            .iter()
            .map(|problem| {
                let (icon, class) = match problem.level {
                    Level::Error => ("process-stop-symbolic", "error"),
                    Level::Warning => ("dialog-warning-symbolic", "warning"),
                };
                let row = plain_row(&problem.what);
                if let Some(rule) = problem.rule {
                    row.set_subtitle(&format!("ASD-STE100 rule {rule}"));
                }
                let image = gtk::Image::from_icon_name(icon);
                image.add_css_class(class);
                row.add_prefix(&image);
                row.upcast()
            })
            .collect();
        if problems.is_empty() {
            let edited = state.draft.borrow().edited(self.index);
            let what = if edited {
                "No problems found"
            } else {
                "No edit"
            };
            let row = plain_row(what);
            row.add_prefix(&gtk::Image::from_icon_name("object-select-symbolic"));
            rows.push(row.upcast());
        }
        for row in &rows {
            self.checks.add(row);
        }
        *self.check_rows.borrow_mut() = rows;
        self.terms.refresh(&self.ui, &self.fields);
        let reviewed = state.is_reviewed(self.index);
        self.reviewed.set_label(crate::review_mark::label(reviewed));
        if reviewed {
            self.reviewed.add_css_class("success");
        } else {
            self.reviewed.remove_css_class("success");
        }
    }
}

fn header() -> adw::HeaderBar {
    let header = adw::HeaderBar::new();
    header.pack_end(&preview_button());
    header
}

pub fn preview_button() -> gtk::Button {
    let content = adw::ButtonContent::builder()
        .icon_name("view-reveal-symbolic")
        .label("Preview")
        .build();
    gtk::Button::builder()
        .child(&content)
        .action_name("win.preview")
        .tooltip_text("Start Breve with the edits, without changing the source (Ctrl+P)")
        .build()
}

fn text_group(
    ui: &Rc<Ui>,
    index: usize,
    form: usize,
    forms: usize,
    source: &str,
    text: &str,
) -> (adw::PreferencesGroup, gtk::TextView) {
    let title = match (forms, form) {
        (1, _) => "Text".to_owned(),
        (_, 0) => "One".to_owned(),
        _ => "More than one".to_owned(),
    };
    let group = adw::PreferencesGroup::builder().title(&title).build();
    let original = gtk::Label::builder()
        .label(source)
        .xalign(0.0)
        .wrap(true)
        .selectable(true)
        .css_classes(["dim-label"])
        .margin_bottom(8)
        .build();
    original.set_tooltip_text(Some("The text currently in the source"));
    group.add(&original);
    let buffer = gtk::TextBuffer::new(None);
    buffer.set_text(text);
    let field = gtk::TextView::builder()
        .buffer(&buffer)
        .editable(!ui.refreshing())
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(10)
        .bottom_margin(10)
        .left_margin(12)
        .right_margin(12)
        .build();
    field.update_property(&[gtk::accessible::Property::Label(&format!("Edit: {title}"))]);
    // A text view reports a stale size on its first frame; the scroller keeps a fixed height.
    let scroller = gtk::ScrolledWindow::builder()
        .child(&field)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(72)
        .max_content_height(320)
        .propagate_natural_height(true)
        .build();
    let frame = gtk::Frame::builder()
        .child(&scroller)
        .css_classes(["view"])
        .build();
    group.add(&frame);
    let weak = Rc::downgrade(ui);
    buffer.connect_changed(move |buffer| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        ui.state.draft.borrow_mut().set(index, form, &text);
        ui.changed(index);
        ui.save_soon();
    });
    (group, field)
}

fn reset_button(
    ui: &Rc<Ui>,
    index: usize,
    buffers: &Rc<RefCell<Vec<gtk::TextBuffer>>>,
) -> gtk::Button {
    let button = gtk::Button::builder()
        .label("Reset")
        .sensitive(!ui.refreshing())
        .tooltip_text("Go back to the text in the source")
        .css_classes(["flat"])
        .build();
    let weak = Rc::downgrade(ui);
    let buffers = buffers.clone();
    button.connect_clicked(move |_| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let sources = ui.state.draft.borrow().sources(index);
        for (buffer, source) in buffers.borrow().iter().zip(&sources) {
            buffer.set_text(source);
        }
        ui.state.draft.borrow_mut().reset(index);
        ui.changed(index);
        ui.save_soon();
    });
    button
}

fn places_group(state: &State, entry: &breve_strings::po::Entry) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Where It Shows")
        .description(
            "Ctrl+Shift+click a text in the Breve that Preview started to find its string here",
        )
        .build();
    for note in notes(&entry.notes) {
        let row = plain_row(&note);
        row.add_prefix(&gtk::Image::from_icon_name("view-pin-symbolic"));
        group.add(&row);
    }
    for reference in entry.references.iter().take(PLACES) {
        let source = state.source(&reference.file);
        let line = source
            .as_deref()
            .and_then(|text| text.lines().nth(reference.line.saturating_sub(1)))
            .unwrap_or_default()
            .trim()
            .to_owned();
        let row = adw::ExpanderRow::builder()
            .use_markup(false)
            .title(format!("{}:{}", reference.file, reference.line))
            .build();
        // Set after use-markup, which stops a line of code from being read as markup.
        row.set_subtitle(&line);
        let open = gtk::Button::builder()
            .icon_name("document-open-symbolic")
            .tooltip_text("Open the file at this line")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let (root, file, at) = (state.root.clone(), reference.file.clone(), reference.line);
        open.connect_clicked(move |_| crate::run::open_at(&root, &file, at));
        row.add_suffix(&open);
        if let Some(text) = source {
            row.add_row(&excerpt(&text, reference.line));
        }
        group.add(&row);
    }
    if entry.references.len() > PLACES {
        group.add(&plain_row(&format!(
            "{} more places",
            entry.references.len() - PLACES
        )));
    }
    group
}

// Notes of an entry; the lines of one source comment (starting with `/`) join into one note.
fn notes(lines: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut comment = false;
    for line in lines {
        match line.strip_prefix('/') {
            Some(rest) if comment => {
                let last = out.last_mut().expect("a comment note");
                last.push(' ');
                last.push_str(rest.trim());
            }
            Some(rest) => {
                out.push(rest.trim().to_owned());
                comment = true;
            }
            None => {
                out.push(line.clone());
                comment = false;
            }
        }
    }
    out
}

fn excerpt(text: &str, line: usize) -> gtk::Widget {
    let first = line.saturating_sub(AROUND + 1);
    let body: Vec<String> = text
        .lines()
        .enumerate()
        .skip(first)
        .take(AROUND * 2 + 1)
        .map(|(at, content)| {
            let mark = if at + 1 == line { "▶" } else { " " };
            format!("{mark}{:>5}  {content}", at + 1)
        })
        .collect();
    let label = gtk::Label::builder()
        .label(body.join("\n"))
        .xalign(0.0)
        .selectable(true)
        .css_classes(["monospace", "caption"])
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .build();
    gtk::ScrolledWindow::builder()
        .vscrollbar_policy(gtk::PolicyType::Never)
        .child(&label)
        .build()
        .upcast()
}

fn plain_row(title: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(title)
        .use_markup(false)
        .title_lines(0)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_lines_join() {
        let lines: Vec<String> = [
            "/ What the count",
            "/ means.",
            "Blueprint: a label.",
            "/ Another.",
        ]
        .map(str::to_owned)
        .to_vec();
        assert_eq!(
            notes(&lines),
            vec!["What the count means.", "Blueprint: a label.", "Another."]
        );
    }
}
