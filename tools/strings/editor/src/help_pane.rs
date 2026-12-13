// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The help window (Ctrl+K): edits `help/edit/` pages as Markdown, and Apply runs `just help-apply`
//! and shows the diff. The first open exports `help/C/` to `help/edit/` if it's missing.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::help_page::{self, HelpPage};
use crate::window::Ui;

thread_local! {
    static OPEN: RefCell<Option<Rc<Help>>> = const { RefCell::new(None) };
    // One `just help-apply` at a time, even if the window is closed and reopened.
    static APPLYING: Cell<bool> = const { Cell::new(false) };
}

const WRITTEN: [&str; 3] = ["help/C", "help/meson.build", "src/manual/pages.rs"];

struct Help {
    root: PathBuf,
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    list: gtk::ListBox,
    content: adw::NavigationPage,
    split: adw::NavigationSplitView,
    apply: gtk::Button,
    page: RefCell<Option<Rc<HelpPage>>>,
}

fn edit_dir(root: &Path) -> PathBuf {
    root.join("help/edit")
}

pub fn present(ui: &Rc<Ui>) {
    if let Some(help) = OPEN.with(|open| open.borrow().clone()) {
        help.window.present();
        return;
    }
    let root = ui.state.root.clone();
    // An error here must not lead to an export, which would overwrite the edits.
    let pending = match breve_strings::help::pending(&edit_dir(&root), &root.join("help/C")) {
        Ok(pending) => pending,
        Err(error) => {
            ui.fail(&format!("Couldn't read the help pages: {error}"));
            return;
        }
    };
    if pending.is_empty() {
        // No pending edits to lose; export again to match `help/C/`.
        export_and_open(ui, root);
        return;
    }
    let dialog = adw::AlertDialog::new(
        Some("The Help Pages Differ"),
        Some(&format!(
            "{} files in help/edit/ differ from help/C/. They can be edits that are not \
             applied yet, or old copies. Apply writes all of them to help/C/.\n\n{}",
            pending.len(),
            pending.join("\n")
        )),
    );
    dialog.add_responses(&[
        ("cancel", "Cancel"),
        ("export", "Export Again"),
        ("keep", "Keep the Files"),
    ]);
    dialog.set_response_appearance("export", adw::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    let weak = Rc::downgrade(ui);
    dialog.connect_response(None, move |_, response| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let root = ui.state.root.clone();
        match response {
            "export" => export_and_open(&ui, root),
            "keep" => open_window(&ui, root),
            _ => {}
        }
    });
    dialog.present(Some(&ui.window));
}

fn export_and_open(ui: &Rc<Ui>, root: PathBuf) {
    if let Err(error) = breve_strings::help::export(&root.join("help/C"), &edit_dir(&root)) {
        ui.fail(&format!("Couldn't export the help pages: {error}"));
        return;
    }
    open_window(ui, root);
}

fn open_window(ui: &Rc<Ui>, root: PathBuf) {
    let help = build(ui, root);
    help.fill(None);
    OPEN.with(|open| open.replace(Some(help.clone())));
    help.window.connect_close_request(|_| {
        let help = OPEN.with(|open| open.borrow().clone());
        if let Some(Err(error)) = help.as_ref().map(|help| help.save_page()) {
            // The window stays; the text is not lost.
            if let Some(help) = help {
                help.toast(&format!("Not saved: {error}"));
            }
            return glib::Propagation::Stop;
        }
        OPEN.with(|open| open.take());
        glib::Propagation::Proceed
    });
    help.window.present();
}

fn build(ui: &Rc<Ui>, root: PathBuf) -> Rc<Help> {
    let list = gtk::ListBox::builder()
        .css_classes(["navigation-sidebar"])
        .build();
    let new_page = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text("New Page")
        .build();
    let apply = gtk::Button::builder()
        .label("Apply")
        .tooltip_text("Write the pages to help/C/ and check them (Ctrl+Enter)")
        .css_classes(["suggested-action"])
        .build();
    let header = adw::HeaderBar::new();
    header.pack_start(&new_page);
    header.pack_end(&apply);
    let side = adw::ToolbarView::new();
    side.add_top_bar(&header);
    side.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .build(),
    ));
    let content = adw::NavigationPage::new(&empty(), "Help Page");
    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&side, "Help Pages"))
        .content(&content)
        .min_sidebar_width(220.0)
        .max_sidebar_width(300.0)
        .build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&split));
    let window = adw::ApplicationWindow::builder()
        .title("Breve Help Pages")
        .default_width(1180)
        .default_height(800)
        .content(&toasts)
        .build();
    if let Some(app) = ui.window.application() {
        window.set_application(Some(&app));
    }
    let help = Rc::new(Help {
        root,
        window,
        toasts,
        list,
        content,
        split,
        apply,
        page: RefCell::default(),
    });
    let weak = Rc::downgrade(&help);
    help.list.connect_row_activated(move |_, row| {
        // The save in `open` can list the pages again; it runs after the click.
        let (weak, id) = (weak.clone(), row.widget_name().to_string());
        glib::idle_add_local_once(move || {
            if let Some(help) = weak.upgrade() {
                help.open(&id);
            }
        });
    });
    let weak = Rc::downgrade(&help);
    help.apply.connect_clicked(move |_| {
        if let Some(help) = weak.upgrade() {
            help.start_apply();
        }
    });
    let weak = Rc::downgrade(&help);
    new_page.connect_clicked(move |_| {
        if let Some(help) = weak.upgrade() {
            help.ask_new_page();
        }
    });
    shortcuts(&help);
    help
}

type Run = fn(&Rc<Help>);

fn shortcuts(help: &Rc<Help>) {
    let controller = gtk::ShortcutController::new();
    controller.set_scope(gtk::ShortcutScope::Managed);
    let keys: [(&str, Run); 5] = [
        ("<Control>s", |help| help.save()),
        ("<Control>e", |help| help.step_problem(1)),
        ("<Shift><Control>e", |help| help.step_problem(-1)),
        ("<Control>Return", |help| help.start_apply()),
        ("<Control>w", |help| help.window.close()),
    ];
    for (accel, run) in keys {
        let weak = Rc::downgrade(help);
        let action = gtk::CallbackAction::new(move |_, _| {
            if let Some(help) = weak.upgrade() {
                run(&help);
            }
            glib::Propagation::Stop
        });
        controller.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(accel),
            Some(action),
        ));
    }
    help.window.add_controller(controller);
}

impl Help {
    // Rebuilds the list, marking pages `help-apply` hasn't written, and selects `select` if given.
    fn fill(&self, select: Option<&str>) {
        self.list.remove_all();
        let edit = edit_dir(&self.root);
        let pending =
            breve_strings::help::pending(&edit, &self.root.join("help/C")).unwrap_or_default();
        let ids = match breve_strings::help::ids(&edit) {
            Ok(ids) => ids,
            Err(error) => {
                self.toast(&error);
                return;
            }
        };
        for id in ids {
            let mark = pending
                .iter()
                .find(|line| line.starts_with(&format!("{id}.md:")))
                .map(|line| {
                    if line.ends_with("a new page") {
                        "New"
                    } else {
                        "Edited"
                    }
                });
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&id)
                .activatable(true)
                .build();
            if let Some(mark) = mark {
                row.add_suffix(
                    &gtk::Label::builder()
                        .label(mark)
                        .css_classes(["caption", "accent"])
                        .build(),
                );
            }
            row.set_widget_name(&id);
            self.list.append(&row);
            if select == Some(id.as_str()) {
                self.list.select_row(Some(&row));
            }
        }
    }

    fn open(&self, id: &str) {
        if let Err(error) = self.save_page() {
            self.toast(&format!("Not saved: {error}"));
            return;
        }
        let path = edit_dir(&self.root).join(format!("{id}.md"));
        match help_page::open(path, id.to_owned()) {
            Ok(page) => {
                let view = adw::ToolbarView::new();
                view.add_top_bar(&adw::HeaderBar::new());
                view.set_content(Some(&page.widget));
                page.set_editable(!APPLYING.get());
                self.content.set_child(Some(&view));
                self.content.set_title(id);
                self.split.set_show_content(true);
                page.focus();
                self.page.replace(Some(page));
                self.fill(Some(id));
            }
            Err(error) => self.toast(&error),
        }
    }

    fn save_page(&self) -> Result<bool, String> {
        let page = self.page.borrow().clone();
        page.map_or(Ok(false), |page| page.save())
    }

    fn save(&self) {
        match self.save_page() {
            Ok(true) => {
                let id = self.page.borrow().as_ref().map(|p| p.id.clone());
                self.fill(id.as_deref());
            }
            Ok(false) => {}
            Err(error) => self.toast(&format!("Not saved: {error}")),
        }
    }

    fn step_problem(&self, delta: i32) {
        if let Some(page) = self.page.borrow().as_ref() {
            page.step_problem(delta);
        }
    }

    fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    fn start_apply(self: &Rc<Self>) {
        if APPLYING.get() {
            self.toast("An apply is already running");
            return;
        }
        if let Err(error) = self.save_page() {
            self.toast(&format!("Not saved, so not applied: {error}"));
            return;
        }
        APPLYING.set(true);
        // `help-apply` exports the pages again at its end, which would overwrite a later edit.
        if let Some(page) = self.page.borrow().as_ref() {
            page.set_editable(false);
        }
        self.apply.set_sensitive(false);
        self.apply.set_label("Applying…");
        let help = self.clone();
        glib::spawn_future_local(async move {
            let done = crate::run::run(&help.root, &["just", "help-apply"]).await;
            let diff = crate::run::run(
                &help.root,
                &[&["git", "diff", "--"][..], &WRITTEN[..]].concat(),
            )
            .await;
            APPLYING.set(false);
            help.apply.set_sensitive(true);
            help.apply.set_label("Apply");
            let current = help.page.borrow().as_ref().map(|p| p.id.clone());
            help.page.borrow_mut().take();
            help.fill(current.as_deref());
            if let Some(id) = current {
                help.open(&id);
            }
            show_result(&help.window, done.ok, &done.output, &diff.output);
        });
    }

    fn ask_new_page(self: &Rc<Self>) {
        let entry = gtk::Entry::builder()
            .placeholder_text("page-id")
            .activates_default(true)
            .build();
        let dialog = adw::AlertDialog::new(
            Some("New Help Page"),
            Some("Type the id of the page: lowercase letters, digits and hyphens."),
        );
        dialog.set_extra_child(Some(&entry));
        dialog.add_responses(&[("cancel", "Cancel"), ("make", "Make")]);
        dialog.set_response_appearance("make", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("make"));
        let weak = Rc::downgrade(self);
        dialog.connect_response(Some("make"), move |_, _| {
            if let Some(help) = weak.upgrade() {
                help.make_page(entry.text().trim());
            }
        });
        dialog.present(Some(&self.window));
    }

    fn make_page(&self, id: &str) {
        let valid = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid {
            self.toast("The id can contain only lowercase letters, digits and hyphens");
            return;
        }
        let path = edit_dir(&self.root).join(format!("{id}.md"));
        if path.exists() {
            self.toast("A page with this id already exists");
            return;
        }
        if let Err(error) = std::fs::write(&path, new_page_text(id)) {
            self.toast(&error.to_string());
            return;
        }
        self.fill(Some(id));
        self.open(id);
    }
}

fn new_page_text(id: &str) -> String {
    format!("---\nid: {id}\ntype: topic\nguide: index\ndesc: One line under the title.\n---\n\n# Title\n\nA paragraph.\n")
}

fn show_result(parent: &adw::ApplicationWindow, ok: bool, output: &str, diff: &str) {
    let text = if diff.trim().is_empty() {
        format!("{output}\n\nNo help file changed.")
    } else {
        format!("{output}\n\n{diff}")
    };
    if !ok {
        crate::status::show_log(parent, &format!("The apply failed.\n\n{text}"));
        return;
    }
    crate::status::show_log(parent, &text);
}

fn empty() -> gtk::Widget {
    let status = adw::StatusPage::builder()
        .icon_name("help-browser-symbolic")
        .title("Select a Help Page")
        .description("The page is saved to help/edit/ as you type. Apply writes it to help/C/.")
        .build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&status));
    view.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_page_reads_with_id() {
        let found = breve_strings::help::check_page(&new_page_text("my-page"));
        assert!(
            found
                .iter()
                .all(|(_, p)| p.level != breve_strings::checks::Level::Error),
            "{found:?}"
        );
    }
}
