// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Preview: compiles the review into a catalog of the build tree and starts that tree's Breve with it,
//! changing no source file. Each preview restarts Breve, because it loads its catalog at startup.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::run::run;
use crate::window::Ui;

const APP_ID: &str = "io.github.ceearrbee.Breve";

thread_local! {
    static STARTED: RefCell<Option<gio::Subprocess>> = const { RefCell::new(None) };
    static STARTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn locale_dir(root: &Path) -> PathBuf {
    root.join("_build/dev-locale")
}

pub fn start(ui: &Rc<Ui>) {
    if STARTING.with(|starting| starting.replace(true)) {
        return;
    }
    if !ui.save_quietly() {
        STARTING.with(|starting| starting.set(false));
        return;
    }
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        let task = ui.status.start_task("Starting Breve with the edits");
        let started = preview(&ui).await;
        ui.status.end_task(task);
        STARTING.with(|starting| starting.set(false));
        if let Err(error) = started {
            ui.fail(&error);
        }
    });
}

pub fn stop(ui: &Rc<Ui>) {
    let ui = ui.clone();
    glib::spawn_future_local(async move {
        if stop_started().await {
            ui.status.set_preview(crate::status::Preview::None);
            ui.status.note("The Preview Breve stopped", false);
        }
    });
}

fn follow(ui: &Rc<Ui>, process: &gio::Subprocess) {
    if let Some(out) = process.stdout_pipe() {
        let lines = gio::DataInputStream::new(&out);
        let weak = Rc::downgrade(ui);
        glib::spawn_future_local(async move {
            let mut bad = 0;
            loop {
                let line = match lines.read_line_utf8_future(glib::Priority::LOW).await {
                    Ok(Some(line)) => line.to_string(),
                    Ok(None) => break,
                    // Read and drop a line that isn't UTF-8; the pipe must stay drained,
                    // or the child blocks when it fills.
                    Err(_) if bad < crate::run::BAD_LINES => {
                        bad += 1;
                        "(a line that is not UTF-8)".to_owned()
                    }
                    Err(_) => break,
                };
                let Some(ui) = weak.upgrade() else {
                    break;
                };
                ui.status.log(&line);
            }
        });
    }
    let weak = Rc::downgrade(ui);
    let process = process.clone();
    glib::spawn_future_local(async move {
        let _ = process.wait_future().await;
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let current = STARTED.with(|started| {
            started
                .borrow()
                .as_ref()
                .is_some_and(|held| held == &process)
        });
        // A Breve stopped by Stop or by a new Preview logs nothing more.
        if !current {
            return;
        }
        STARTED.with(|started| started.borrow_mut().take());
        let code = process.has_exited().then(|| process.exit_status());
        ui.status.set_preview(crate::status::Preview::Stopped(code));
        if code != Some(0) {
            ui.fail("The Preview Breve stopped with an error. Press Output for the reason.");
        }
    });
}

async fn preview(ui: &Rc<Ui>) -> Result<(), String> {
    let root = ui.state.root.clone();
    let binary = root.join("_build/src/breve");
    if !binary.exists() {
        return Err("Breve isn't built yet. Run 'just build' first.".to_owned());
    }
    let ours = stop_started().await;
    if !ours && someone_runs_breve().await {
        return Err(
            "Breve is already running. Quit it, including a Flatpak Breve, then press Preview again.".to_owned(),
        );
    }
    let messages = locale_dir(&root).join("en/LC_MESSAGES");
    std::fs::create_dir_all(&messages).map_err(|e| format!("{}: {e}", messages.display()))?;
    let catalog = messages.join("breve.mo");
    let catalog = catalog.to_string_lossy();
    let compiled = run(
        &root,
        &[
            "msgfmt",
            "--use-fuzzy",
            "-o",
            &catalog,
            crate::state::REVIEW,
        ],
    )
    .await;
    ui.status.log(&compiled.output);
    if !compiled.ok {
        return Err(format!("msgfmt: {}", compiled.output.trim()));
    }
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE,
    );
    launcher.set_cwd(&root);
    launcher.setenv("GSETTINGS_SCHEMA_DIR", root.join("_build/data"), true);
    launcher.setenv("LANGUAGE", "en", true);
    launcher.setenv("BREVE_DEV_LOCALEDIR", locale_dir(&root), true);
    launcher.setenv("BREVE_STRING_PICK", crate::listen::socket_path(), true);
    launcher.setenv("BREVE_SURFACE_SOCKET", crate::surfaces::socket_path(), true);
    let process = launcher
        .spawn(&[binary.as_os_str()])
        .map_err(|e| format!("Breve didn't start: {e}"))?;
    STARTED.with(|started| started.replace(Some(process.clone())));
    ui.status.set_preview(crate::status::Preview::Running);
    follow(ui, &process);
    ui.toast("Breve is starting with the edits. Ctrl+Shift+click a text to find its string.");
    Ok(())
}

pub fn stop_now() {
    if let Some(process) = STARTED.with(|started| started.take()) {
        if !process.has_exited() {
            process.send_signal(15);
        }
    }
}

async fn stop_started() -> bool {
    let Some(process) = STARTED.with(|started| started.take()) else {
        return false;
    };
    if process.has_exited() {
        return false;
    }
    process.send_signal(15);
    let _ = process.wait_future().await;
    true
}

// Whether a Breve owns its name on the session bus. False when there is no bus, as under WSL.
async fn someone_runs_breve() -> bool {
    let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else {
        return false;
    };
    let reply = bus
        .call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(APP_ID,).to_variant()),
            Some(glib::VariantTy::new("(b)").expect("a type")),
            gio::DBusCallFlags::NONE,
            -1,
        )
        .await;
    reply
        .ok()
        .and_then(|reply| reply.get::<(bool,)>())
        .is_some_and(|(owned,)| owned)
}
