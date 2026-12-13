//! Export dialog, a form that also shows progress and the result. Closing it doesn't stop the
//! export, and a notification reports when it ends. Open it with [`present`].

mod form;
pub(crate) mod live;
mod pages;
mod text;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use adw::prelude::*;
use gtk::gdk;

use crate::matrix::{
    ExportFailure, ExportFormat, ExportOptions, ExportPackaging, ExportPlan, ExportProgress,
    ExportSummary,
};
use crate::support::files::{Chosen, Kinds};
use form::Form;
use pages::{ProgressPage, ResultPage};

const FORM: &str = "form";
const PROGRESS: &str = "progress";
const RESULT: &str = "result";

pub(crate) fn present(parent: &impl IsA<gtk::Widget>, room: &matrix_sdk::Room, room_name: &str) {
    let ui = Ui::new(parent.as_ref(), room.clone(), room_name);
    ui.present();
}

// Handlers hold it weakly, the dialog holds it while shown, and a running export holds it until
// it ends.
#[derive(Debug)]
struct Ui {
    dialog: adw::Dialog,
    header: adw::HeaderBar,
    cancel: gtk::Button,
    export: gtk::Button,
    stack: gtk::Stack,
    form: Form,
    progress: ProgressPage,
    result: ResultPage,
    parent: glib::WeakRef<gtk::Widget>,
    room: matrix_sdk::Room,
    room_name: String,
    closed: Cell<bool>,
    stop: RefCell<Option<Arc<AtomicBool>>>,
}

impl Ui {
    fn new(parent: &gtk::Widget, room: matrix_sdk::Room, room_name: &str) -> Rc<Self> {
        let title = adw::WindowTitle::new(&gettextrs::gettext("Export Conversation"), room_name);
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        let cancel = gtk::Button::with_label(&gettextrs::gettext("Cancel"));
        let export = gtk::Button::builder()
            .label(gettextrs::gettext("Export…"))
            .css_classes(["suggested-action"])
            .build();
        header.pack_start(&cancel);
        header.pack_end(&export);
        let form = Form::new(ExportOptions::default());
        let progress = ProgressPage::new();
        let result = ResultPage::new();
        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .vhomogeneous(false)
            .build();
        stack.add_named(&form.page, Some(FORM));
        stack.add_named(&progress.root, Some(PROGRESS));
        stack.add_named(&result.root, Some(RESULT));
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&stack));
        let dialog = adw::Dialog::builder()
            .title(gettextrs::gettext("Export Conversation"))
            .content_width(crate::support::dialog::FORM_WIDTH)
            .child(&toolbar)
            .build();
        let ui = Rc::new(Self {
            dialog,
            header,
            cancel,
            export,
            stack,
            form,
            progress,
            result,
            parent: parent.downgrade(),
            room,
            room_name: room_name.to_owned(),
            closed: Cell::new(true),
            stop: RefCell::new(None),
        });
        ui.connect_signals();
        ui.show_page(FORM);
        ui
    }

    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.cancel.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, |ui| {
                ui.dialog.close();
            })
        ));
        self.export.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |_| with(&weak, Ui::ask_where)
        ));
        self.progress.stop.connect_clicked(glib::clone!(
            #[strong]
            weak,
            move |button| with(&weak, |ui| {
                button.set_sensitive(false);
                if let Some(stop) = ui.stop.borrow().as_ref() {
                    stop.store(true, Ordering::Relaxed);
                }
            })
        ));
        // Enter activates Export through the default widget, unless the focused widget handles the
        // key itself (a button or a choice).
        self.dialog.set_default_widget(Some(&self.export));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, state| {
            let control = state.contains(gdk::ModifierType::CONTROL_MASK)
                && !state.contains(gdk::ModifierType::ALT_MASK);
            let Some(ui) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if control && key.to_lower() == gdk::Key::w {
                ui.dialog.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.dialog.add_controller(keys);
    }

    fn present(self: &Rc<Self>) {
        // If the parent is gone or hidden, use a visible window, or activate the app to show one.
        let parent = crate::support::toast::toast_target(self.parent.upgrade())
            .or_else(|| crate::support::toast::shown_window().map(Cast::upcast));
        let Some(parent) = parent else {
            if let Some(app) = gtk::gio::Application::default() {
                app.activate();
                self.present_on_map(&app);
            }
            return;
        };
        self.present_over(&parent);
    }

    fn present_on_map(self: &Rc<Self>, app: &gtk::gio::Application) {
        let window = crate::support::toast::shown_window().or_else(|| {
            app.downcast_ref::<gtk::Application>().and_then(|app| {
                app.active_window()
                    .or_else(|| app.windows().into_iter().next())
            })
        });
        let Some(window) = window else {
            tracing::debug!("no window to show export dialog over");
            return;
        };
        if window.is_mapped() {
            self.present_over(window.upcast_ref());
            return;
        }
        let ui = Rc::clone(self);
        let handler = Rc::new(Cell::new(None));
        let held = Rc::clone(&handler);
        handler.set(Some(window.connect_map(move |window| {
            if let Some(id) = held.take() {
                window.disconnect(id);
            }
            ui.present_over(window.upcast_ref());
        })));
    }

    fn present_over(self: &Rc<Self>, parent: &gtk::Widget) {
        if !self.closed.replace(false) {
            return;
        }
        let held = RefCell::new(Some(Rc::clone(self)));
        self.dialog.connect_closed(move |_| {
            if let Some(ui) = held.take() {
                ui.closed.set(true);
            }
        });
        self.dialog.present(Some(parent));
        // Focus Export first. Enter then starts the export instead of pressing Cancel.
        self.dialog.set_focus(Some(&self.export));
    }

    // Only the form page shows Cancel and Export.
    fn show_page(&self, name: &str) {
        let on_form = name == FORM;
        self.cancel.set_visible(on_form);
        self.export.set_visible(on_form);
        self.export.set_sensitive(on_form);
        self.header.set_show_end_title_buttons(!on_form);
        self.header.set_show_start_title_buttons(!on_form);
        self.stack.set_visible_child_name(name);
    }

    // Allows one file chooser at a time. Export stays disabled until the user cancels it or the
    // form shows again. A second press does nothing.
    fn begin_ask(&self) -> bool {
        let on_form = self
            .stack
            .visible_child_name()
            .is_some_and(|name| name.as_str() == FORM);
        if !on_form || !self.export.is_sensitive() {
            return false;
        }
        self.export.set_sensitive(false);
        true
    }

    // Suggested name and file filter match the options. An export with a media folder asks for a
    // folder: a sandbox grants access only to what the user picks. The folder beside a chosen
    // file isn't writable.
    fn ask_where(self: &Rc<Self>) {
        if !self.begin_ask() {
            return;
        }
        let options = self.form.options().for_target(true);
        let window = self.dialog.root().and_downcast::<gtk::Window>();
        let weak = Rc::downgrade(self);
        let title = gettextrs::gettext("Export Conversation");
        if options.asks_for_folder() {
            crate::support::files::ask_folder(window.as_ref(), &title, move |folder| {
                with(&weak, |ui| match folder {
                    Some(folder) => ui.start_in_folder(options, folder),
                    None => ui.export.set_sensitive(true),
                });
            });
            return;
        }
        let name = crate::matrix::export_file_name(&self.room_name, options);
        crate::support::files::ask_save_or_cancel(
            window.as_ref(),
            &title,
            &name,
            &kinds_of(options),
            move |chosen| {
                with(&weak, |ui| match chosen {
                    Some(chosen) => ui.start(options, chosen),
                    None => ui.export.set_sensitive(true),
                });
            },
        );
    }

    // Exports into `folder` under an unused name, with its media folder beside it.
    fn start_in_folder(self: &Rc<Self>, options: ExportOptions, folder: gtk::gio::File) {
        let ui = Rc::clone(self);
        let room_name = self.room_name.clone();
        glib::spawn_future_local(async move {
            let page = crate::support::runtime::spawn_blocking_tokio(move || {
                let name = crate::matrix::export_page_in_folder(&room_name, options, |name| {
                    folder.child(name).query_exists(gtk::gio::Cancellable::NONE)
                });
                folder.child(name)
            })
            .await;
            match page {
                Ok(page) => ui.start(options, Chosen::of(&page)),
                Err(_) => ui.export.set_sensitive(true),
            }
        });
    }

    fn start(self: &Rc<Self>, options: ExportOptions, chosen: Chosen) {
        let local = chosen.local_path().map(Path::to_path_buf);
        let options = options.for_target(local.is_some());
        let Some(staging) = chosen.staging_path() else {
            self.show_failure(ExportFailure::Other);
            return;
        };
        let plan = ExportPlan {
            options,
            staging: staging.clone(),
            chosen_name: chosen.name(),
            parent: local
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
        };
        let progress = Arc::new(ExportProgress::default());
        let stop = Arc::new(AtomicBool::new(false));
        self.stop.replace(Some(Arc::clone(&stop)));
        self.progress.reset();
        self.show_page(PROGRESS);
        self.tick(Arc::clone(&progress), Arc::clone(&stop));
        let ui = Rc::clone(self);
        let running = live::Running::new(&stop);
        glib::spawn_future_local(async move {
            let room = ui.room.clone();
            let ran = crate::support::runtime::spawn_tokio_try(crate::matrix::run_export(
                room, plan, progress, stop,
            ))
            .await;
            let outcome = match ran {
                Ok(summary) => settle(&chosen, staging, summary).await,
                Err(failure) => Err(failure),
            };
            ui.stop.replace(None);
            drop(running);
            ui.finish(&outcome, options, &chosen.name(), local);
        });
    }

    fn tick(self: &Rc<Self>, progress: Arc<ExportProgress>, stop: Arc<AtomicBool>) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
            let Some(ui) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let running = ui
                .stop
                .borrow()
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &stop));
            if !running {
                return glib::ControlFlow::Break;
            }
            ui.progress.show(&progress.snapshot());
            glib::ControlFlow::Continue
        });
    }

    // Also posts a notification if the dialog is closed.
    fn finish(
        self: &Rc<Self>,
        outcome: &Result<ExportSummary, ExportFailure>,
        options: ExportOptions,
        page_name: &str,
        page: Option<PathBuf>,
    ) {
        let (title, body) = match outcome {
            Ok(summary) => {
                let folder = summary
                    .folder
                    .as_deref()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned());
                let body =
                    text::result_body(summary, page_name, folder.as_deref(), options.media.cap);
                self.show_success(&body, page);
                (gettextrs::gettext("Conversation Exported"), body)
            }
            Err(failure) => {
                tracing::warn!(?failure, "room export did not finish");
                self.show_failure(*failure);
                (
                    gettextrs::gettext("Export Failed"),
                    text::failure_reason(*failure),
                )
            }
        };
        if self.closed.get() && *outcome != Err(ExportFailure::Stopped) {
            self.notify(title, body);
        }
    }

    fn show_success(self: &Rc<Self>, body: &str, page: Option<PathBuf>) {
        let mut buttons = Vec::new();
        if let Some(page) = page {
            {
                let shown = page.clone();
                buttons.push(
                    self.button(&gettextrs::gettext("Show in Folder"), move |ui| {
                        show_in_folder(&ui.dialog, &shown);
                    }),
                );
            }
            buttons.push(self.button(&gettextrs::gettext("Open"), move |ui| {
                crate::chat::open_own_file(&ui.dialog, &page);
            }));
        } else {
            buttons.push(self.button(&gettextrs::gettext("Close"), |ui| {
                ui.dialog.close();
            }));
        }
        self.result.show(
            "object-select-symbolic",
            &gettextrs::gettext("Conversation Exported"),
            body,
            &buttons,
        );
        self.show_page(RESULT);
    }

    fn show_failure(self: &Rc<Self>, failure: ExportFailure) {
        let close = self.button(&gettextrs::gettext("Close"), |ui| {
            ui.dialog.close();
        });
        let again = self.button(&gettextrs::gettext("Try Again"), |ui| {
            ui.show_page(FORM);
        });
        self.result.show(
            "dialog-warning-symbolic",
            &gettextrs::gettext("Export Failed"),
            &text::failure_reason(failure),
            &[close, again],
        );
        self.show_page(RESULT);
    }

    fn button(self: &Rc<Self>, label: &str, action: impl Fn(&Rc<Self>) + 'static) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| with(&weak, &action));
        button
    }

    fn notify(self: &Rc<Self>, title: String, body: String) {
        let button = gettextrs::gettext("Show");
        let (pressed, mut press) = tokio::sync::mpsc::unbounded_channel();
        crate::support::runtime::spawn_detached(async move {
            if let Err(error) =
                crate::matrix::show_action_notice(title, text::notice_body(&body), button, pressed)
                    .await
            {
                tracing::debug!(%error, "failed to post export notification");
            }
        });
        let ui = Rc::clone(self);
        glib::spawn_future_local(async move {
            if press.recv().await.is_some() {
                ui.present();
            }
        });
    }
}

fn with(weak: &Weak<Ui>, action: impl FnOnce(&Rc<Ui>)) {
    if let Some(ui) = weak.upgrade() {
        action(&ui);
    }
}

// On failure, removes what the export wrote.
async fn settle(
    chosen: &Chosen,
    staging: PathBuf,
    summary: ExportSummary,
) -> Result<ExportSummary, ExportFailure> {
    if chosen.settle(&staging).await.is_ok() {
        return Ok(summary);
    }
    // The error includes the path and isn't logged.
    tracing::warn!("failed to move export into place");
    let folder = summary.folder.clone();
    crate::support::runtime::spawn_blocking_tokio(move || {
        crate::matrix::discard_export(&staging, folder.as_deref());
    })
    .await
    .unwrap_or_default();
    Err(ExportFailure::Other)
}

fn kinds_of(options: ExportOptions) -> Kinds {
    let (label, mime) = save_type(options);
    Kinds::new(&label, &[mime])
}

fn save_type(options: ExportOptions) -> (String, &'static str) {
    if options.packaging() == ExportPackaging::Zip {
        return (gettextrs::gettext("ZIP file"), "application/zip");
    }
    let mime = match options.format {
        ExportFormat::Html => "text/html",
        ExportFormat::Markdown => "text/markdown",
        ExportFormat::Text => "text/plain",
        ExportFormat::Json => "application/json",
    };
    let label = form::offered_formats()
        .into_iter()
        .find(|(format, ..)| *format == options.format)
        .map(|(_, title, _)| title)
        .unwrap_or_default();
    (label, mime)
}

fn show_in_folder(dialog: &adw::Dialog, page: &Path) {
    let launcher = gtk::FileLauncher::new(Some(&gtk::gio::File::for_path(page)));
    let window = dialog.root().and_downcast::<gtk::Window>();
    let anchor = dialog.clone();
    launcher.open_containing_folder(
        window.as_ref(),
        gtk::gio::Cancellable::NONE,
        move |result| {
            if result.is_err() {
                crate::support::widgets::toast_near(
                    &anchor,
                    &gettextrs::gettext("No app can open this folder"),
                );
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::{ExportInclude, ExportMedia};

    fn options(format: ExportFormat, packaging: ExportPackaging) -> ExportOptions {
        ExportOptions {
            format,
            media: ExportMedia {
                include: ExportInclude::All,
                packaging,
                ..ExportMedia::default()
            },
        }
    }

    // Also returns the mock server, which must outlive the room.
    fn mock_room() -> (impl Sized, matrix_sdk::Room) {
        let runtime = crate::test_support::current_runtime();
        runtime.block_on(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!export:localhost"),
            )
            .await;
            (server, room)
        })
    }

    #[test]
    fn enter_runs_export_once() {
        skip_without_gtk!();
        let (_server, room) = mock_room();
        // A button activates only when realized. Show the dialog in a window wide enough for it
        // to float.
        let parent = gtk::Box::default();
        let window = adw::Window::builder()
            .content(&parent)
            .default_width(900)
            .default_height(700)
            .build();
        window.present();
        let ui = Ui::new(parent.upcast_ref(), room, "Apple");
        ui.present();
        crate::test_support::pump_for(std::time::Duration::from_millis(300));
        assert!(crate::test_support::pump_until(|| ui.export.is_realized()));
        assert_eq!(
            ui.dialog.default_widget().as_ref(),
            Some(ui.export.upcast_ref::<gtk::Widget>())
        );
        let clicks = Rc::new(Cell::new(0));
        ui.export.connect_clicked(glib::clone!(
            #[strong]
            clicks,
            move |_| clicks.set(clicks.get() + 1)
        ));
        // Enter activates the dialog's default widget, Export. A button takes a short press before
        // it emits `clicked`.
        ui.dialog.activate_default();
        let pressed = crate::test_support::pump_until(|| clicks.get() == 1);
        assert!(pressed, "Enter should press Export");
        assert!(!ui.export.is_sensitive(), "disabled after press");
        assert!(!ui.begin_ask(), "second press ignored");
        ui.show_page(PROGRESS);
        assert!(!ui.begin_ask());
        ui.show_page(FORM);
        assert!(ui.begin_ask());
        window.destroy();
    }

    #[test]
    fn save_dialog_filters_by_type() {
        assert_eq!(
            save_type(options(ExportFormat::Html, ExportPackaging::Zip)).1,
            "application/zip"
        );
        assert_eq!(
            save_type(options(ExportFormat::Html, ExportPackaging::PageAndFolder)).1,
            "text/html"
        );
        // ZIP doesn't apply to a format that has no media files.
        assert_eq!(
            save_type(options(ExportFormat::Json, ExportPackaging::Zip)).1,
            "application/json"
        );
        assert_eq!(
            save_type(options(ExportFormat::Markdown, ExportPackaging::Zip)).1,
            "text/markdown"
        );
        assert_eq!(
            save_type(options(ExportFormat::Text, ExportPackaging::Zip)).1,
            "text/plain"
        );
        assert!(
            !save_type(options(ExportFormat::Text, ExportPackaging::Zip))
                .0
                .is_empty()
        );
    }
}
