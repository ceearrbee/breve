// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Asks the Preview Breve to open a surface (a window, page, menu or dialog) over [`socket_path`]
//! (`src/support/surfaces/` in Breve), one JSON line per connection, with a one-line answer.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use breve_strings::matcher;
use breve_strings::po::Entry;

const WAIT: Duration = Duration::from_secs(15);
const ANSWER_CAP: u64 = 4 * 1024 * 1024;

/// Socket in the user's runtime directory. Without one, GLib falls back to the user's cache
/// directory, never a shared `/tmp` where another user could claim the name first.
pub fn socket_path() -> PathBuf {
    gtk::glib::user_runtime_dir().join("breve-strings-surfaces.sock")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Surface {
    pub id: String,
    pub group: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    List(Vec<Surface>),
    Opened { id: String, texts: Vec<String> },
    Failed { id: String, why: String },
    Error(String),
}

pub fn list_request() -> String {
    "{\"list\":true}\n".to_owned()
}

pub fn open_request(id: &str) -> String {
    let mut line = serde_json::json!({ "open": id }).to_string();
    line.push('\n');
    line
}

pub fn parse(line: &str) -> Option<Answer> {
    let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let text = |key: &str| value.get(key).and_then(serde_json::Value::as_str);
    if let Some(list) = value.get("surfaces").and_then(serde_json::Value::as_array) {
        let surfaces = list
            .iter()
            .filter_map(|item| {
                let field = |key: &str| item.get(key)?.as_str().map(str::to_owned);
                Some(Surface {
                    id: field("id")?,
                    group: field("group")?,
                    title: field("title")?,
                })
            })
            .collect();
        return Some(Answer::List(surfaces));
    }
    if let Some(id) = text("opened") {
        let texts = value
            .get("texts")
            .and_then(serde_json::Value::as_array)
            .map(|texts| {
                texts
                    .iter()
                    .filter_map(|text| text.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        return Some(Answer::Opened {
            id: id.to_owned(),
            texts,
        });
    }
    if let (Some(id), Some(why)) = (text("failed"), text("why")) {
        return Some(Answer::Failed {
            id: id.to_owned(),
            why: why.to_owned(),
        });
    }
    text("error").map(|why| Answer::Error(why.to_owned()))
}

/// Asks Breve one question and waits for the answer. Blocks; call it off the main thread.
pub fn ask(request: &str) -> Result<Answer, String> {
    ask_at(&socket_path(), request)
}

fn ask_at(path: &std::path::Path, request: &str) -> Result<Answer, String> {
    let mut stream = UnixStream::connect(path).map_err(|_| {
        "The Preview Breve isn't listening. Press Preview, and sign in there.".to_owned()
    })?;
    stream
        .set_read_timeout(Some(WAIT))
        .and_then(|()| stream.set_write_timeout(Some(WAIT)))
        .and_then(|()| stream.write_all(request.as_bytes()))
        .map_err(|e| format!("Couldn't send the question to Breve: {e}"))?;
    let mut line = String::new();
    BufReader::new(std::io::Read::take(stream, ANSWER_CAP))
        .read_line(&mut line)
        .map_err(|e| format!("Breve didn't answer: {e}"))?;
    parse(&line).ok_or_else(|| "Breve gave an answer that the editor can't read.".to_owned())
}

/// Entries that can show a surface's texts. An exact entry for a text wins; with none, the best
/// pattern match counts.
pub fn entries_of(entries: &[Entry], texts: &[String]) -> BTreeSet<usize> {
    texts
        .iter()
        .flat_map(|text| {
            let found = matcher::find(entries, text);
            let exact: Vec<usize> = found.iter().filter(|f| f.exact).map(|f| f.index).collect();
            if exact.is_empty() {
                found.first().map(|f| f.index).into_iter().collect()
            } else {
                exact
            }
        })
        .collect()
}

pub fn done_path(root: &std::path::Path) -> PathBuf {
    root.join("po/.surfaces-done")
}

/// A missing file is an empty set. Any other read error is returned; a write can't wipe it.
pub fn read_done(root: &std::path::Path) -> std::io::Result<BTreeSet<String>> {
    let text = match std::fs::read_to_string(done_path(root)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    Ok(text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

pub fn write_done(root: &std::path::Path, done: &BTreeSet<String>) -> std::io::Result<()> {
    let mut text: String = done.iter().map(|id| format!("{id}\n")).collect();
    if text.is_empty() {
        text.push('\n');
    }
    breve_strings::write::replace_file(&done_path(root), &text)
}

/// The first surface after `current` that isn't done, or from the start for `None`. Wraps once.
pub fn next_after<'a>(
    surfaces: &'a [Surface],
    current: Option<&str>,
    done: &BTreeSet<String>,
) -> Option<&'a Surface> {
    let start = current
        .and_then(|id| surfaces.iter().position(|s| s.id == id))
        .map_or(0, |at| at + 1);
    surfaces
        .iter()
        .cycle()
        .skip(start)
        .take(surfaces.len())
        .find(|surface| !done.contains(&surface.id))
}

/// Handles `--surface <id>` and `--surfaces`: asks Breve and prints the answer. `None` otherwise.
pub fn from_args(args: &[String]) -> Option<std::process::ExitCode> {
    let request = match args.get(1..)? {
        [flag] if flag == "--surfaces" => list_request(),
        [flag, id] if flag == "--surface" => open_request(id),
        _ => return None,
    };
    Some(match ask(&request) {
        Ok(Answer::List(surfaces)) => {
            for surface in surfaces {
                println!("{}\t{}\t{}", surface.id, surface.group, surface.title);
            }
            std::process::ExitCode::SUCCESS
        }
        Ok(Answer::Opened { id, texts }) => {
            println!("{id}: {} texts", texts.len());
            for text in texts {
                println!("  {}", text.replace('\n', " "));
            }
            std::process::ExitCode::SUCCESS
        }
        Ok(Answer::Failed { id, why }) => {
            eprintln!("{id}: {why}");
            std::process::ExitCode::FAILURE
        }
        Ok(Answer::Error(why)) | Err(why) => {
            eprintln!("{why}");
            std::process::ExitCode::FAILURE
        }
    })
}

#[cfg(test)]
mod tests;
