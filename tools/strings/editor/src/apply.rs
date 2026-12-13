// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Apply: `just strings-apply` writes the edits into the source, then the dialog shows the diff
//! of the changed files and commits them.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use sourceview::prelude::*;

use crate::run::run;
use crate::window::Ui;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub from: String,
    pub to: String,
}

pub fn message(edits: &[Edit]) -> (String, String) {
    let subject = match edits {
        [one] => {
            let to: String = one
                .to
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(56)
                .collect();
            format!("fix(strings): \"{to}\"")
        }
        _ => format!("fix(strings): edit {} strings", edits.len()),
    };
    let body = edits
        .iter()
        .map(|edit| format!("- \"{}\" -> \"{}\"", edit.from, edit.to))
        .collect::<Vec<_>>()
        .join("\n");
    (subject, body)
}

pub type Snapshot = BTreeMap<String, String>;

/// Files an apply changed. `added` were clean before and go into the commit. `changed_again` had
/// changes of their own; the commit leaves them out, because it would take those changes too.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Touched {
    pub added: Vec<String>,
    pub changed_again: Vec<String>,
}

pub fn touched(before: &Snapshot, after: &Snapshot) -> Touched {
    let mut out = Touched::default();
    for (name, hash) in after {
        match before.get(name) {
            None => out.added.push(name.clone()),
            Some(held) if held != hash => out.changed_again.push(name.clone()),
            Some(_) => {}
        }
    }
    out
}

/// Files named by the apply's edit lines (`path:line: "a" -> "b"`); `cargo fmt` can change others.
pub fn written_files(output: &str) -> std::collections::BTreeSet<String> {
    output
        .lines()
        .filter(|line| line.contains(" -> "))
        .filter_map(|line| {
            let (place, _) = line.split_once(": ")?;
            let (path, number) = place.rsplit_once(':')?;
            (!path.is_empty() && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
                .then(|| path.to_owned())
        })
        .collect()
}

async fn snapshot(root: &Path) -> Snapshot {
    let names = run(root, &["git", "diff", "--name-only", "HEAD"])
        .await
        .output;
    let present: Vec<&str> = names
        .lines()
        .filter(|name| !name.is_empty() && root.join(name).is_file())
        .collect();
    if present.is_empty() {
        return Snapshot::new();
    }
    let mut argv = vec!["git", "hash-object", "--"];
    argv.extend(present.iter().copied());
    let hashes = run(root, &argv).await.output;
    present
        .into_iter()
        .map(str::to_owned)
        .zip(hashes.lines().map(str::to_owned))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Summary,
    Writing,
    Review,
    Committing,
    Done,
    Ended,
}

impl Phase {
    /// A running write or commit must finish first, or the tree holds half of it.
    pub fn can_close(self) -> bool {
        !matches!(self, Self::Writing | Self::Committing)
    }

    /// Whether the dialog offers to keep the edits without committing.
    pub fn keeps(self) -> bool {
        self == Self::Review
    }

    pub fn button(self, edits: usize) -> (String, bool) {
        match self {
            Self::Summary => (format!("Write {edits} Edits"), true),
            Self::Writing | Self::Committing => ("Wait…".to_owned(), false),
            Self::Review => ("Commit".to_owned(), true),
            Self::Done | Self::Ended => ("Close".to_owned(), true),
        }
    }
}

pub fn start(ui: &Rc<Ui>) {
    if !ui.save_quietly() {
        return;
    }
    let blocked = ui.state.blocked();
    if let Some(&first) = blocked.first() {
        ui.fail(&format!(
            "Fix the errors in {} strings first",
            blocked.len()
        ));
        ui.reveal(first);
        return;
    }
    let edits = edits(ui);
    if edits.is_empty() {
        ui.toast("No edits to apply");
        return;
    }
    // Count only edited strings; an unedited string with a warning isn't part of the apply.
    let warnings = {
        let draft = ui.state.draft.borrow();
        (0..draft.entries.len())
            .filter(|&i| draft.edited(i) && ui.state.has_warning(i))
            .count()
    };
    let dialog = Dialog::build(ui, &edits, warnings);
    dialog.dialog.present(Some(&ui.window));
}

fn edits(ui: &Ui) -> Vec<Edit> {
    let draft = ui.state.draft.borrow();
    (0..draft.entries.len())
        .filter(|&i| draft.edited(i))
        .flat_map(|i| {
            draft
                .sources(i)
                .into_iter()
                .zip(draft.texts(i).to_vec())
                .filter(|(from, to)| !to.is_empty() && from != to)
                .map(|(from, to)| Edit { from, to })
                .collect::<Vec<_>>()
        })
        .collect()
}

struct Dialog {
    ui: std::rc::Weak<Ui>,
    root: PathBuf,
    edits: usize,
    body_text: String,
    phase: std::cell::Cell<Phase>,
    task: std::cell::Cell<Option<u64>>,
    files: RefCell<Vec<String>>,
    dialog: adw::Dialog,
    status: gtk::Label,
    summary: gtk::ScrolledWindow,
    expander: gtk::Expander,
    output: gtk::TextBuffer,
    diff: sourceview::Buffer,
    diff_view: gtk::ScrolledWindow,
    rows: gtk::ListBox,
    subject: adw::EntryRow,
    branch: adw::EntryRow,
    button: gtk::Button,
    keep: gtk::Button,
}

fn edit_list(edits: &[Edit]) -> gtk::ScrolledWindow {
    let list = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .build();
    for edit in edits {
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(&edit.to)
            .subtitle(format!("Was: {}", edit.from))
            .build();
        list.append(&row);
    }
    gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build()
}

/// Highlights `language` with the Adwaita scheme for the current style.
pub fn source_buffer(language: &str) -> sourceview::Buffer {
    let buffer = sourceview::Buffer::new(None);
    buffer.set_language(
        sourceview::LanguageManager::default()
            .language(language)
            .as_ref(),
    );
    let scheme = if adw::StyleManager::default().is_dark() {
        "Adwaita-dark"
    } else {
        "Adwaita"
    };
    buffer.set_style_scheme(
        sourceview::StyleSchemeManager::default()
            .scheme(scheme)
            .as_ref(),
    );
    buffer
}

fn output_pane() -> (gtk::Expander, gtk::TextView) {
    let view = gtk::TextView::builder()
        .editable(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .min_content_height(160)
        .child(&view)
        .build();
    let expander = gtk::Expander::builder()
        .label("Output")
        .child(&scroller)
        .visible(false)
        .build();
    (expander, view)
}

fn diff_pane() -> (gtk::ScrolledWindow, sourceview::Buffer) {
    let diff = source_buffer("diff");
    let view = sourceview::View::builder()
        .buffer(&diff)
        .editable(false)
        .monospace(true)
        .top_margin(8)
        .left_margin(8)
        .build();
    let scroller = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&view)
        .css_classes(["card"])
        .visible(false)
        .build();
    (scroller, diff)
}

fn commit_rows(subject: &str) -> (gtk::ListBox, adw::EntryRow, adw::EntryRow) {
    let subject = adw::EntryRow::builder()
        .title("Commit message")
        .text(subject)
        .build();
    let branch = adw::EntryRow::builder()
        .title("New branch (you are on main)")
        .text("strings/review")
        .visible(false)
        .build();
    let rows = gtk::ListBox::builder()
        .css_classes(["boxed-list"])
        .selection_mode(gtk::SelectionMode::None)
        .visible(false)
        .build();
    rows.append(&subject);
    rows.append(&branch);
    (rows, subject, branch)
}

impl Dialog {
    fn build(ui: &Rc<Ui>, edits: &[Edit], warnings: usize) -> Rc<Self> {
        let (subject_text, body_text) = message(edits);
        let warned = if warnings == 0 {
            String::new()
        } else {
            format!(" {warnings} of them have warnings, which don't stop the apply.")
        };
        let status = gtk::Label::builder()
            .label(format!(
                "{} edits are ready. Write Edits changes the source files and shows you the change. Then you can commit it or keep it uncommitted.{warned}",
                edits.len()
            ))
            .xalign(0.0)
            .wrap(true)
            .build();
        let summary = edit_list(edits);
        let (expander, output_view) = output_pane();
        let (diff_view, diff) = diff_pane();
        let (rows, subject, branch) = commit_rows(&subject_text);
        let button = gtk::Button::builder()
            .css_classes(["suggested-action", "pill"])
            .build();
        let keep = gtk::Button::builder()
            .label("Keep Without Committing")
            .tooltip_text("Close and leave the edits in the source files, uncommitted")
            .css_classes(["pill"])
            .visible(false)
            .build();
        let actions = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk::Align::End)
            .build();
        actions.append(&keep);
        actions.append(&button);
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();
        for child in [
            status.upcast_ref::<gtk::Widget>(),
            summary.upcast_ref(),
            expander.upcast_ref(),
            diff_view.upcast_ref(),
            rows.upcast_ref(),
            actions.upcast_ref(),
        ] {
            body.append(child);
        }
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&body));
        let dialog = adw::Dialog::builder()
            .title("Apply the Edits")
            .content_width(920)
            .content_height(720)
            .child(&toolbar)
            .default_widget(&button)
            .build();
        let this = Rc::new(Self {
            ui: Rc::downgrade(ui),
            root: ui.state.root.clone(),
            edits: edits.len(),
            body_text,
            phase: std::cell::Cell::new(Phase::Summary),
            task: std::cell::Cell::new(None),
            files: RefCell::default(),
            dialog,
            status,
            summary,
            expander,
            output: output_view.buffer(),
            diff,
            diff_view,
            rows,
            subject,
            branch,
            button,
            keep,
        });
        this.set_phase(Phase::Summary);
        // Dialog state and the window's review-writing actions live until the dialog closes.
        ui.set_applying(true);
        let keep = RefCell::new(Some(this.clone()));
        this.dialog.connect_closed(move |_| {
            if let Some(this) = keep.take() {
                if let Some(ui) = this.ui.upgrade() {
                    ui.set_applying(false);
                }
            }
        });
        let weak = Rc::downgrade(&this);
        this.button.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.next();
            }
        });
        let weak = Rc::downgrade(&this);
        this.keep.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.keep_without_commit();
            }
        });
        let weak = Rc::downgrade(&this);
        this.dialog.connect_close_attempt(move |_| {
            if let Some(this) = weak.upgrade() {
                if let Some(ui) = this.ui.upgrade() {
                    ui.toast("Wait until this step ends");
                }
            }
        });
        this
    }

    fn set_phase(&self, phase: Phase) {
        self.phase.set(phase);
        self.keep.set_visible(phase.keeps());
        self.dialog.set_can_close(phase.can_close());
        let (label, works) = phase.button(self.edits);
        self.button.set_label(&label);
        self.button.set_sensitive(works);
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        if let Some(task) = self.task.take() {
            ui.status.end_task(task);
        }
        let label = match phase {
            Phase::Writing => Some("Writing the edits to the source"),
            Phase::Committing => Some("Committing"),
            _ => None,
        };
        if let Some(label) = label {
            self.task.set(Some(ui.status.start_task(label)));
        }
    }

    fn next(self: &Rc<Self>) {
        let this = self.clone();
        match self.phase.get() {
            Phase::Summary => {
                glib::spawn_future_local(async move { this.apply().await });
            }
            Phase::Review => {
                glib::spawn_future_local(async move { this.commit().await });
            }
            Phase::Done | Phase::Ended => {
                self.dialog.close();
            }
            Phase::Writing | Phase::Committing => {}
        }
    }

    fn out(&self, line: &str) {
        let mut end = self.output.end_iter();
        self.output.insert(&mut end, line);
        let mut end = self.output.end_iter();
        self.output.insert(&mut end, "\n");
        if let Some(ui) = self.ui.upgrade() {
            ui.status.log(line);
        }
    }

    fn end(&self, text: &str, error: bool) {
        self.status.set_text(text);
        self.set_phase(Phase::Ended);
        if let Some(ui) = self.ui.upgrade() {
            if error {
                ui.fail(text);
            } else {
                ui.status.note(text, false);
            }
        }
    }

    fn keep_without_commit(&self) {
        let count = self.files.borrow().len();
        let text = format!("The edits stay in {count} files, uncommitted.");
        if let Some(ui) = self.ui.upgrade() {
            ui.toast(&text);
            ui.status.note(&text, false);
        }
        self.dialog.close();
    }

    async fn apply(self: &Rc<Self>) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.set_phase(Phase::Writing);
        self.summary.set_visible(false);
        self.expander.set_visible(true);
        self.expander.set_expanded(true);
        self.status
            .set_text(&format!("Writing {} edits to the source…", self.edits));
        let root = self.root.clone();
        // The library's apply adds the new texts to the canonical list.
        let before = snapshot(&root).await;
        let applied =
            crate::run::run_lines(&root, &["just", "strings-apply"], |line| self.out(line)).await;
        let after = snapshot(&root).await;
        let Touched {
            added,
            mut changed_again,
        } = touched(&before, &after);
        let written = written_files(&applied.output);
        let canonical_name = "docs/ste/canonical.txt";
        let (mut files, other): (Vec<String>, Vec<String>) = added
            .into_iter()
            .partition(|name| written.contains(name) || name == canonical_name);
        if let Some(pos) = changed_again.iter().position(|name| name == canonical_name) {
            files.push(changed_again.remove(pos));
        }
        // Files the apply changed but no edit names (reformatted ones) stay out of this commit.
        changed_again.extend(other);
        let canonical_status = run(
            &root,
            &["git", "status", "--porcelain", "--", canonical_name],
        )
        .await
        .output;
        if !canonical_status.trim().is_empty() && !files.iter().any(|f| f == canonical_name) {
            files.push(canonical_name.to_owned());
        }
        if let Err(error) = ui.state.reload() {
            ui.fail(&error);
        }
        ui.reload();
        let again = if changed_again.is_empty() {
            String::new()
        } else {
            format!(
                " The apply also changed {}, which no edit names or which had changes before. The commit leaves them out.",
                changed_again.join(", ")
            )
        };
        if files.is_empty() {
            match (applied.ok, again.is_empty()) {
                (true, true) => self.end("No file changed.", false),
                (true, false) => self.end(again.trim_start(), false),
                (false, _) => self.end(&format!("The apply failed. See the output.{again}"), true),
            }
            return;
        }
        self.diff.set_text(&diff_of(&root, &files).await);
        self.diff_view.set_visible(true);
        self.expander.set_expanded(false);
        let verdict = if applied.ok {
            ""
        } else {
            " The apply reported problems. See the output."
        };
        self.status.set_text(&format!(
            "{} files changed, and the edits are in them now. Read the change, then commit it or keep it uncommitted. A commit runs the repository's hooks, which can take a few minutes.{verdict}{again}",
            files.len()
        ));
        let on_main = run(&root, &["git", "branch", "--show-current"])
            .await
            .output
            .trim()
            == "main";
        self.branch.set_visible(on_main);
        self.rows.set_visible(true);
        *self.files.borrow_mut() = files;
        self.set_phase(Phase::Review);
    }

    async fn commit(self: &Rc<Self>) {
        let files = self.files.borrow().clone();
        self.set_phase(Phase::Committing);
        self.expander.set_visible(true);
        self.expander.set_expanded(true);
        self.status
            .set_text("Committing. The repository's hooks are running and can take a few minutes.");
        let result = commit_files(
            &self.root,
            &files,
            &self.subject.text(),
            &self.body_text,
            self.branch
                .is_visible()
                .then(|| self.branch.text().to_string()),
            &|line| self.out(line),
        )
        .await;
        match result {
            Ok(()) => {
                let hash = run(&self.root, &["git", "rev-parse", "--short", "HEAD"]).await;
                let branch = run(&self.root, &["git", "branch", "--show-current"]).await;
                let text = format!(
                    "Committed {} on {}.",
                    hash.output.trim(),
                    branch.output.trim()
                );
                self.status.set_text(&text);
                self.set_phase(Phase::Done);
                if let Some(ui) = self.ui.upgrade() {
                    ui.toast(&text);
                }
            }
            Err(_) => {
                let text = "The commit failed. Read the output, then try again.";
                self.status.set_text(text);
                self.set_phase(Phase::Review);
                if let Some(ui) = self.ui.upgrade() {
                    ui.fail(text);
                }
            }
        }
    }
}

// Files git doesn't track yet show whole.
async fn diff_of(root: &Path, files: &[String]) -> String {
    let mut argv = vec!["git", "diff", "--"];
    argv.extend(files.iter().map(String::as_str));
    let mut text = run(root, &argv).await.output;
    for file in files {
        let followed = run(root, &["git", "ls-files", "--error-unmatch", "--", file]).await;
        if !followed.ok {
            let new = run(
                root,
                &["git", "diff", "--no-index", "--", "/dev/null", file],
            )
            .await;
            text.push_str(&new.output);
        }
    }
    text
}

thread_local! {
    // Branch this editor made, kept for retrying a failed commit.
    static MADE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

async fn commit_files(
    root: &Path,
    files: &[String],
    subject: &str,
    body: &str,
    branch: Option<String>,
    log: &dyn Fn(&str),
) -> Result<(), String> {
    if let Some(branch) = branch.filter(|b| !b.trim().is_empty()) {
        // A retry after a failed commit reuses the branch this editor made.
        // A same-named branch from elsewhere is still refused.
        let ours = MADE.with(|made| made.borrow().as_deref() == Some(branch.trim()));
        let current = run(root, &["git", "branch", "--show-current"]).await;
        if !(ours && current.ok && current.output.trim() == branch.trim()) {
            let switched = run(root, &["git", "switch", "-c", branch.trim()]).await;
            log(&switched.output);
            if !switched.ok {
                return Err(switched.output);
            }
            MADE.with(|made| made.replace(Some(branch.trim().to_owned())));
        }
    }
    let mut add = vec!["git", "add", "--"];
    add.extend(files.iter().map(String::as_str));
    let added = run(root, &add).await;
    log(&added.output);
    if !added.ok {
        return Err(added.output);
    }
    let mut commit = vec!["git", "commit", "-m", subject, "-m", body, "--"];
    commit.extend(files.iter().map(String::as_str));
    let done = crate::run::run_lines(root, &commit, log).await;
    if done.ok {
        Ok(())
    } else {
        Err(done.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(from: &str, to: &str) -> Edit {
        Edit {
            from: from.to_owned(),
            to: to.to_owned(),
        }
    }

    #[test]
    fn writing_step_holds_dialog() {
        for phase in [Phase::Writing, Phase::Committing] {
            assert!(!phase.can_close(), "{phase:?}");
            assert!(!phase.button(3).1, "{phase:?} takes no click");
        }
        for phase in [Phase::Summary, Phase::Review, Phase::Done, Phase::Ended] {
            assert!(phase.can_close(), "{phase:?}");
            assert!(phase.button(3).1);
        }
        assert_eq!(Phase::Summary.button(3).0, "Write 3 Edits");
        assert_eq!(Phase::Review.button(3).0, "Commit");
        assert_eq!(Phase::Done.button(3).0, "Close");
    }

    #[test]
    fn only_review_offers_keep_uncommitted() {
        assert!(Phase::Review.keeps());
        for phase in [
            Phase::Summary,
            Phase::Writing,
            Phase::Committing,
            Phase::Done,
            Phase::Ended,
        ] {
            assert!(!phase.keeps(), "{phase:?}");
        }
    }

    #[test]
    fn single_edit_names_text() {
        let (subject, body) = message(&[edit("Open", "Show")]);
        assert_eq!(subject, "fix(strings): \"Show\"");
        assert_eq!(body, "- \"Open\" -> \"Show\"");
    }

    #[test]
    fn long_text_cut_in_subject() {
        let (subject, _) = message(&[edit("a", &"word ".repeat(30))]);
        assert!(subject.chars().count() <= 72, "{subject}");
    }

    #[test]
    fn more_edits_give_count() {
        let (subject, body) = message(&[edit("a", "b"), edit("c", "d")]);
        assert_eq!(subject, "fix(strings): edit 2 strings");
        assert_eq!(body.lines().count(), 2);
    }

    #[test]
    fn written_files_match_edit_lines() {
        let output = "src/a.rs:12: \"Open\" -> \"Show\"\n\
                      src/b.blp:3: \"x\" -> \"y\"\n\
                      src/a.rs:40: \"Open\" -> \"Show\"\n\
                      2 edits written, 0 already in place, 0 problems\n\
                      po/review.po: 300 strings. Edit them -> then apply\n\
                      Diff in src/c.rs:5:\n";
        let files: Vec<String> = written_files(output).into_iter().collect();
        assert_eq!(files, ["src/a.rs", "src/b.blp"]);
    }

    #[test]
    fn touched_lists_apply_additions() {
        let snap = |pairs: &[(&str, &str)]| -> Snapshot {
            pairs
                .iter()
                .map(|(name, hash)| ((*name).to_owned(), (*hash).to_owned()))
                .collect()
        };
        let before = snap(&[("src/a.rs", "h1")]);
        assert_eq!(
            touched(&before, &snap(&[("src/a.rs", "h1"), ("src/b.blp", "h3")])),
            Touched {
                added: vec!["src/b.blp".to_owned()],
                changed_again: Vec::new(),
            }
        );
        assert_eq!(touched(&before, &before), Touched::default());
    }

    #[test]
    fn touched_names_redirtied_file() {
        let before: Snapshot = [("src/a.rs".to_owned(), "h1".to_owned())].into();
        let after: Snapshot = [
            ("src/a.rs".to_owned(), "h2".to_owned()),
            ("src/b.blp".to_owned(), "h3".to_owned()),
        ]
        .into();
        assert_eq!(
            touched(&before, &after),
            Touched {
                added: vec!["src/b.blp".to_owned()],
                changed_again: vec!["src/a.rs".to_owned()],
            }
        );
    }
}
