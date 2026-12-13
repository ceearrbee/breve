// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Runs a command in the tree without stopping the main loop.

use std::ffi::OsStr;
use std::path::Path;

use gtk::gio;
use gtk::prelude::*;

pub struct Done {
    pub ok: bool,
    pub output: String,
}

fn spawn(root: &Path, argv: &[&str]) -> Result<gio::Subprocess, String> {
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE,
    );
    launcher.set_cwd(root);
    let args: Vec<&OsStr> = argv.iter().map(OsStr::new).collect();
    launcher
        .spawn(&args)
        .map_err(|error| format!("{}: {error}", argv.join(" ")))
}

pub async fn run(root: &Path, argv: &[&str]) -> Done {
    let process = match spawn(root, argv) {
        Ok(process) => process,
        Err(output) => return Done { ok: false, output },
    };
    match process.communicate_utf8_future(None).await {
        Ok((output, _)) => Done {
            ok: process.is_successful(),
            output: output.map(|text| text.to_string()).unwrap_or_default(),
        },
        Err(error) => Done {
            ok: false,
            output: error.to_string(),
        },
    }
}

/// Read errors tolerated before output stops. A non-UTF-8 line is one, but a stream that only
/// fails must end.
pub const BAD_LINES: usize = 10_000;

pub async fn run_lines(root: &Path, argv: &[&str], line: impl Fn(&str)) -> Done {
    let process = match spawn(root, argv) {
        Ok(process) => process,
        Err(output) => {
            line(&output);
            return Done { ok: false, output };
        }
    };
    let mut output = String::new();
    if let Some(out) = process.stdout_pipe() {
        let lines = gio::DataInputStream::new(&out);
        let mut bad = 0;
        loop {
            let text = match lines
                .read_line_utf8_future(gtk::glib::Priority::DEFAULT)
                .await
            {
                Ok(Some(text)) => text.to_string(),
                Ok(None) => break,
                // GLib consumes the line before refusing it; the pipe stays drained
                // and the child doesn't block.
                Err(_) if bad < BAD_LINES => {
                    bad += 1;
                    "(a line that is not UTF-8)".to_owned()
                }
                Err(_) => break,
            };
            line(&text);
            output.push_str(&text);
            output.push('\n');
        }
    }
    let _ = process.wait_future().await;
    Done {
        ok: process.is_successful(),
        output,
    }
}

/// Opens `file` at `line` in Emacs if `emacsclient` is on `PATH`, else in the default application.
pub fn open_at(root: &Path, file: &str, line: usize) {
    let path = root.join(file);
    if gtk::glib::find_program_in_path("emacsclient").is_some() {
        let line = format!("+{line}");
        let args = [
            OsStr::new("emacsclient"),
            OsStr::new("-n"),
            OsStr::new(&line),
            path.as_os_str(),
        ];
        // A GSubprocess reaps its child, where a dropped std Child stays a zombie.
        if gio::Subprocess::newv(&args, gio::SubprocessFlags::NONE).is_ok() {
            return;
        }
    }
    let uri = gio::File::for_path(&path).uri();
    if let Err(error) = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
        eprintln!("{}: {error}", path.display());
    }
}
