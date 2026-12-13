// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One help page as Markdown in the help window. It saves to `help/edit/<id>.md` shortly after
//! each change and lists problems below as you type; a problem row moves the cursor to its line.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use breve_strings::checks::{Level, Problem};

pub struct HelpPage {
    pub widget: gtk::Widget,
    pub id: String,
    path: PathBuf,
    buffer: sourceview::Buffer,
    view: sourceview::View,
    problems: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::ActionRow>>,
    found: RefCell<Vec<(usize, Problem)>>,
    save_later: RefCell<Option<glib::SourceId>>,
    check_later: RefCell<Option<glib::SourceId>>,
    saved_text: RefCell<String>,
}

pub fn open(path: PathBuf, id: String) -> Result<Rc<HelpPage>, String> {
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let buffer = crate::apply::source_buffer("markdown");
    buffer.set_text(&text);
    buffer.place_cursor(&buffer.start_iter());
    let view = sourceview::View::builder()
        .buffer(&buffer)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .show_line_numbers(true)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .build();
    view.upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(&format!("Help page {id}"))]);
    let text_scroller = gtk::ScrolledWindow::builder()
        .child(&view)
        .vexpand(true)
        .build();
    let problems = adw::PreferencesGroup::builder().title("Checks").build();
    let below = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(140)
        .child(
            &adw::Clamp::builder()
                .maximum_size(900)
                .margin_top(12)
                .margin_bottom(12)
                .margin_start(12)
                .margin_end(12)
                .child(&problems)
                .build(),
        )
        .build();
    let paned = gtk::Paned::builder()
        .orientation(gtk::Orientation::Vertical)
        .start_child(&text_scroller)
        .end_child(&below)
        .resize_end_child(false)
        .shrink_end_child(false)
        .position(520)
        .build();
    let page = Rc::new(HelpPage {
        widget: paned.upcast(),
        id,
        path,
        buffer: buffer.clone(),
        view,
        problems,
        rows: RefCell::default(),
        found: RefCell::default(),
        save_later: RefCell::default(),
        check_later: RefCell::default(),
        saved_text: RefCell::new(text),
    });
    page.check();
    let weak = Rc::downgrade(&page);
    buffer.connect_changed(move |_| {
        if let Some(page) = weak.upgrade() {
            page.changed();
        }
    });
    Ok(page)
}

impl HelpPage {
    pub fn set_editable(&self, on: bool) {
        self.view.set_editable(on);
    }

    pub fn focus(&self) {
        self.view.grab_focus();
    }

    fn text(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), false)
            .to_string()
    }

    fn changed(self: &Rc<Self>) {
        let later = |slot: &RefCell<Option<glib::SourceId>>, wait, run: fn(&HelpPage)| {
            if let Some(source) = slot.take() {
                source.remove();
            }
            let weak = Rc::downgrade(self);
            let id = glib::timeout_add_local_once(Duration::from_millis(wait), move || {
                if let Some(page) = weak.upgrade() {
                    run(&page);
                }
            });
            slot.replace(Some(id));
        };
        later(&self.check_later, 300, |page| {
            page.check_later.take();
            page.check();
        });
        later(&self.save_later, 1000, |page| {
            page.save_later.take();
            let failed = page.save().err().map(|e| format!("Not saved: {e}"));
            page.problems.set_description(failed.as_deref());
        });
    }

    /// Writes the page if it changed; returns whether it wrote. The caller shows a failure.
    pub fn save(&self) -> Result<bool, String> {
        if let Some(source) = self.save_later.take() {
            source.remove();
        }
        let text = self.text();
        if *self.saved_text.borrow() == text {
            return Ok(false);
        }
        breve_strings::write::replace_file(&self.path, &text)
            .map_err(|e| format!("{}: {e}", self.path.display()))?;
        *self.saved_text.borrow_mut() = text;
        self.problems.set_description(None);
        Ok(true)
    }

    fn check(&self) {
        for row in self.rows.borrow_mut().drain(..) {
            self.problems.remove(&row);
        }
        let found = breve_strings::help::check_page(&self.text());
        let mut rows: Vec<adw::ActionRow> = found
            .iter()
            .map(|(line, problem)| self.problem_row(*line, problem))
            .collect();
        if rows.is_empty() {
            let row = adw::ActionRow::builder().title("No problems found").build();
            row.add_prefix(&gtk::Image::from_icon_name("object-select-symbolic"));
            rows.push(row);
        }
        for row in &rows {
            self.problems.add(row);
        }
        *self.rows.borrow_mut() = rows;
        *self.found.borrow_mut() = found;
    }

    fn problem_row(&self, line: usize, problem: &Problem) -> adw::ActionRow {
        let (icon, class) = match problem.level {
            Level::Error => ("process-stop-symbolic", "error"),
            Level::Warning => ("dialog-warning-symbolic", "warning"),
        };
        let subtitle = match problem.rule {
            Some(rule) => format!("Line {line} · ASD-STE100 rule {rule}"),
            None => format!("Line {line}"),
        };
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(&problem.what)
            .subtitle(subtitle)
            .activatable(true)
            .build();
        let image = gtk::Image::from_icon_name(icon);
        image.add_css_class(class);
        row.add_prefix(&image);
        let (buffer, view) = (self.buffer.clone(), self.view.clone());
        row.connect_activated(move |_| go_to_line(&buffer, &view, line));
        row
    }

    /// Moves the cursor to the next problem, or the previous one for a negative `delta`.
    pub fn step_problem(&self, delta: i32) {
        let cursor = self.buffer.iter_at_mark(&self.buffer.get_insert());
        let here = cursor.line() as usize + 1;
        let lines: Vec<usize> = self.found.borrow().iter().map(|(line, _)| *line).collect();
        let target = if delta >= 0 {
            lines.iter().find(|&&l| l > here).or(lines.first())
        } else {
            lines.iter().rev().find(|&&l| l < here).or(lines.last())
        };
        if let Some(&line) = target {
            go_to_line(&self.buffer, &self.view, line);
        }
    }
}

fn go_to_line(buffer: &sourceview::Buffer, view: &sourceview::View, line: usize) {
    let line = i32::try_from(line.saturating_sub(1)).unwrap_or(0);
    if let Some(mut at) = buffer.iter_at_line(line) {
        buffer.place_cursor(&at);
        view.scroll_to_iter(&mut at, 0.1, false, 0.0, 0.0);
    }
    view.grab_focus();
}
