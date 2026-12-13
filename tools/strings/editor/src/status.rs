// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The status bar at the foot of the window: whether the editor takes Breve picks, whether a Preview Breve runs,
//! the current task with its elapsed time and the last result. An error stays until closed; command output goes to a log.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picks {
    Waiting,
    Got(String),
    Off(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    None,
    Running,
    Stopped(Option<i32>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    pub error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub picks: Picks,
    pub preview: Preview,
    /// Running tasks as (id, label, start time). The bar shows the last.
    pub tasks: Vec<(u64, String, Instant)>,
    pub note: Option<Note>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            picks: Picks::Waiting,
            preview: Preview::None,
            tasks: Vec::new(),
            note: None,
        }
    }
}

pub fn picks_text(picks: &Picks) -> String {
    match picks {
        Picks::Waiting => "Picks: waiting".to_owned(),
        Picks::Got(text) => format!("Pick: “{}”", short(text, 32)),
        Picks::Off(why) => format!("Picks: off ({why})"),
    }
}

pub fn preview_text(preview: &Preview) -> String {
    match preview {
        Preview::None => "Preview: off".to_owned(),
        Preview::Running => "Preview: Breve is running".to_owned(),
        Preview::Stopped(Some(0)) => "Preview: Breve stopped".to_owned(),
        Preview::Stopped(Some(code)) => format!("Preview: Breve stopped with error {code}"),
        Preview::Stopped(None) => "Preview: Breve stopped by a signal".to_owned(),
    }
}

/// The note after `new`. An error stays until closed; a non-error never replaces one.
pub fn next_note(current: Option<&Note>, new: Note) -> Note {
    match current {
        Some(held) if held.error && !new.error => held.clone(),
        _ => new,
    }
}

pub fn task_text(label: &str, start: Instant, now: Instant) -> String {
    let seconds = now.saturating_duration_since(start).as_secs();
    if seconds < 1 {
        format!("{label}…")
    } else {
        format!("{label}… {seconds} s")
    }
}

fn short(text: &str, chars: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    if line.chars().count() <= chars {
        return line.to_owned();
    }
    let cut: String = line.chars().take(chars).collect();
    format!("{cut}…")
}

const LOG_LINES: usize = 4000;

pub fn push_log(log: &mut Vec<String>, text: &str) {
    log.extend(text.lines().map(str::to_owned));
    let extra = log.len().saturating_sub(LOG_LINES);
    log.drain(..extra);
}

pub struct Bar {
    pub widget: gtk::Box,
    status: RefCell<Status>,
    log: RefCell<Vec<String>>,
    spinner: adw::Spinner,
    task: gtk::Label,
    note: gtk::Label,
    close_note: gtk::Button,
    picks: gtk::Label,
    preview: gtk::Label,
    stop: gtk::Button,
    ticking: Cell<bool>,
    next_task: Cell<u64>,
}

impl Bar {
    pub fn new() -> Rc<Self> {
        let widget = gtk::Box::builder()
            .spacing(12)
            .margin_start(12)
            .margin_end(6)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        let label = |classes: &[&str]| {
            gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(classes.to_vec())
                .build()
        };
        let spinner = adw::Spinner::builder().visible(false).build();
        let task = label(&["caption"]);
        let note = label(&["caption"]);
        note.set_hexpand(true);
        note.set_selectable(true);
        let close_note = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Close the message")
            .css_classes(["flat", "circular"])
            .visible(false)
            .build();
        let picks = label(&["caption", "dim-label"]);
        let preview = label(&["caption", "dim-label"]);
        let stop = gtk::Button::builder()
            .label("Stop")
            .action_name("win.stop-preview")
            .tooltip_text("Stop the Breve that Preview started")
            .css_classes(["flat"])
            .visible(false)
            .build();
        let log = gtk::Button::builder()
            .label("Output")
            .action_name("win.output")
            .tooltip_text("Show the output of each command")
            .css_classes(["flat"])
            .build();
        for child in [
            spinner.upcast_ref::<gtk::Widget>(),
            task.upcast_ref(),
            note.upcast_ref(),
            close_note.upcast_ref(),
            picks.upcast_ref(),
            preview.upcast_ref(),
            stop.upcast_ref(),
            log.upcast_ref(),
        ] {
            widget.append(child);
        }
        let bar = Rc::new(Self {
            widget,
            status: RefCell::default(),
            log: RefCell::default(),
            spinner,
            task,
            note,
            close_note,
            picks,
            preview,
            stop,
            ticking: Cell::new(false),
            next_task: Cell::new(0),
        });
        let weak = Rc::downgrade(&bar);
        bar.close_note.connect_clicked(move |_| {
            if let Some(bar) = weak.upgrade() {
                bar.status.borrow_mut().note = None;
                bar.draw();
            }
        });
        bar.draw();
        bar
    }

    pub fn set_picks(&self, picks: Picks) {
        self.status.borrow_mut().picks = picks;
        self.draw();
    }

    pub fn set_preview(&self, preview: Preview) {
        self.status.borrow_mut().preview = preview;
        self.draw();
    }

    /// Shows the result of an action. An error stays until closed and also goes to the log.
    pub fn note(&self, text: &str, error: bool) {
        if error {
            self.log(&format!("Error: {text}"));
        }
        let new = Note {
            text: text.to_owned(),
            error,
        };
        let mut status = self.status.borrow_mut();
        status.note = Some(next_note(status.note.as_ref(), new));
        drop(status);
        self.draw();
    }

    /// Starts a task, shown with a spinner and elapsed time until [`Self::end_task`] gets its id.
    pub fn start_task(self: &Rc<Self>, label: &str) -> u64 {
        let id = self.next_task.get();
        self.next_task.set(id + 1);
        self.status
            .borrow_mut()
            .tasks
            .push((id, label.to_owned(), Instant::now()));
        self.draw();
        if self.ticking.replace(true) {
            return id;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_secs(1), move || {
            let Some(bar) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if bar.status.borrow().tasks.is_empty() {
                bar.ticking.set(false);
                return glib::ControlFlow::Break;
            }
            bar.draw();
            glib::ControlFlow::Continue
        });
        id
    }

    pub fn end_task(&self, id: u64) {
        self.status
            .borrow_mut()
            .tasks
            .retain(|(held, _, _)| *held != id);
        self.draw();
    }

    pub fn log(&self, text: &str) {
        push_log(&mut self.log.borrow_mut(), text);
    }

    pub fn log_text(&self) -> String {
        self.log.borrow().join("\n")
    }

    fn draw(&self) {
        let status = self.status.borrow();
        match status.tasks.last() {
            Some((_, label, start)) => {
                self.task
                    .set_text(&task_text(label, *start, Instant::now()));
                self.task.set_visible(true);
                self.spinner.set_visible(true);
            }
            None => {
                self.task.set_visible(false);
                self.spinner.set_visible(false);
            }
        }
        let note = status.note.clone();
        self.note
            .set_text(note.as_ref().map_or("", |note| note.text.as_str()));
        self.note
            .set_tooltip_text(note.as_ref().map(|n| n.text.as_str()));
        let error = note.as_ref().is_some_and(|note| note.error);
        if error {
            self.note.add_css_class("error");
        } else {
            self.note.remove_css_class("error");
        }
        self.close_note.set_visible(error);
        self.picks.set_text(&picks_text(&status.picks));
        self.preview.set_text(&preview_text(&status.preview));
        self.stop.set_visible(status.preview == Preview::Running);
    }
}

pub fn show_log(parent: &impl IsA<gtk::Widget>, text: &str) {
    let view = gtk::TextView::builder()
        .editable(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    let shown = if text.is_empty() {
        "No command ran yet."
    } else {
        text
    };
    view.buffer().set_text(shown);
    let scroller = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&view)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&scroller));
    let dialog = adw::Dialog::builder()
        .title("Output")
        .content_width(820)
        .content_height(560)
        .child(&toolbar)
        .build();
    dialog.present(Some(parent));
    let end = view.buffer().end_iter();
    view.buffer().place_cursor(&end);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_show_state() {
        assert_eq!(picks_text(&Picks::Waiting), "Picks: waiting");
        assert_eq!(picks_text(&Picks::Got("Open\nmore".into())), "Pick: “Open”");
        assert!(picks_text(&Picks::Off("busy".into())).contains("busy"));
        let long = "x".repeat(50);
        assert!(picks_text(&Picks::Got(long)).ends_with("…”"));
    }

    #[test]
    fn preview_shows_stop_reason() {
        assert_eq!(preview_text(&Preview::None), "Preview: off");
        assert_eq!(preview_text(&Preview::Running), "Preview: Breve is running");
        assert_eq!(
            preview_text(&Preview::Stopped(Some(0))),
            "Preview: Breve stopped"
        );
        assert!(preview_text(&Preview::Stopped(Some(101))).contains("101"));
        assert!(preview_text(&Preview::Stopped(None)).contains("signal"));
    }

    #[test]
    fn error_stays_until_closed() {
        let error = Note {
            text: "failed".into(),
            error: true,
        };
        let info = Note {
            text: "saved".into(),
            error: false,
        };
        assert_eq!(next_note(Some(&error), info.clone()), error);
        assert_eq!(next_note(Some(&info), error.clone()), error);
        let later = Note {
            text: "failed again".into(),
            error: true,
        };
        assert_eq!(next_note(Some(&error), later.clone()), later);
        assert_eq!(next_note(None, info.clone()), info);
    }

    #[test]
    fn task_shows_time() {
        let start = Instant::now();
        assert_eq!(task_text("Writing", start, start), "Writing…");
        assert_eq!(
            task_text("Writing", start, start + Duration::from_secs(12)),
            "Writing… 12 s"
        );
    }

    #[test]
    fn log_keeps_last_lines() {
        let mut log = Vec::new();
        push_log(&mut log, "a\nb");
        assert_eq!(log, ["a", "b"]);
        push_log(&mut log, &"x\n".repeat(LOG_LINES));
        assert_eq!(log.len(), LOG_LINES);
        assert!(log.iter().all(|line| line == "x"));
    }
}
