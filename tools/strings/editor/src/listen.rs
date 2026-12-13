// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Receives picks from Breve. A Ctrl+Shift+click on a widget sends its texts to this socket as one
//! JSON line, `{"texts": ["…"]}`, and the editor selects the entry that shows them.

use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use breve_strings::matcher;

use crate::window::Ui;

pub fn socket_path() -> PathBuf {
    glib::user_runtime_dir().join("breve-strings-editor.sock")
}

pub fn texts(line: &str) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let texts = value.get("texts")?.as_array()?;
    Some(
        texts
            .iter()
            .filter_map(|text| text.as_str().map(str::to_owned))
            .collect(),
    )
}

// Longest pick line. A longer one closes its connection.
const LINE_CAP: usize = 64 * 1024;

// Appends `chunk` to `pending` and returns whole lines; `None` if the rest outgrows [`LINE_CAP`].
fn take_lines(pending: &mut Vec<u8>, chunk: &[u8]) -> Option<Vec<String>> {
    pending.extend_from_slice(chunk);
    let mut lines = Vec::new();
    while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
        let line: Vec<u8> = pending.drain(..=end).collect();
        lines.push(String::from_utf8_lossy(&line[..end]).into_owned());
    }
    (pending.len() <= LINE_CAP).then_some(lines)
}

/// Listens on [`socket_path`] while the window is open. A socket that answers belongs to another
/// editor, which keeps it.
pub fn listen(ui: &Rc<Ui>) {
    let path = socket_path();
    use crate::status::Picks;
    if std::os::unix::net::UnixStream::connect(&path).is_ok() {
        ui.status
            .set_picks(Picks::Off("another string editor takes them".to_owned()));
        return;
    }
    let _ = std::fs::remove_file(&path);
    let service = gio::SocketService::new();
    let address = gio::UnixSocketAddress::new(&path);
    if let Err(error) = service.add_address(
        &address,
        gio::SocketType::Stream,
        gio::SocketProtocol::Default,
        None::<&glib::Object>,
    ) {
        ui.status.log(&format!("{}: {error}", path.display()));
        ui.status.set_picks(Picks::Off(error.to_string()));
        return;
    }
    let weak = Rc::downgrade(ui);
    service.connect_incoming(move |_, connection, _| {
        let weak = weak.clone();
        let input = connection.input_stream();
        // The service drops the connection when this handler returns, which closes its streams.
        let connection = connection.clone();
        glib::spawn_future_local(async move {
            let _connection = connection;
            let mut pending = Vec::new();
            while let Ok(chunk) = input.read_bytes_future(4096, glib::Priority::DEFAULT).await {
                if chunk.is_empty() {
                    break;
                }
                let Some(lines) = take_lines(&mut pending, &chunk) else {
                    break;
                };
                for line in lines {
                    if let (Some(ui), Some(texts)) = (weak.upgrade(), texts(&line)) {
                        pick(&ui, &texts);
                    }
                }
            }
        });
        true
    });
    service.start();
    ui.status.set_picks(Picks::Waiting);
    let keep = service.clone();
    ui.window.connect_unrealize(move |_| {
        keep.stop();
        let _ = std::fs::remove_file(socket_path());
    });
}

fn pick(ui: &Rc<Ui>, texts: &[String]) {
    if let Some(first) = texts.iter().find(|text| !text.trim().is_empty()) {
        ui.status
            .set_picks(crate::status::Picks::Got(first.clone()));
    }
    let found = {
        let draft = ui.state.draft.borrow();
        texts.iter().find_map(|text| {
            let found = matcher::find(&draft.entries, text);
            (!found.is_empty()).then_some(found)
        })
    };
    let Some(found) = found else {
        ui.window.present();
        ui.toast("No string holds this text. It comes from data, such as a name or a message.");
        return;
    };
    ui.reveal(found[0].index);
    if found.len() > 1 {
        ui.toast(&format!(
            "{} strings can show this text. This is the closest.",
            found.len()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_line_gives_texts() {
        let line = r#"{"texts": ["Open", "Show the \"room\""]}"#;
        assert_eq!(texts(line).unwrap(), vec!["Open", "Show the \"room\""]);
    }

    #[test]
    fn non_pick_line_gives_nothing() {
        assert!(texts("not json").is_none());
        assert!(texts(r#"{"other": 1}"#).is_none());
        assert_eq!(texts(r#"{"texts": [1, "a"]}"#).unwrap(), vec!["a"]);
    }

    #[test]
    fn partial_line_waits() {
        let mut pending = Vec::new();
        assert_eq!(take_lines(&mut pending, b"one\ntw").unwrap(), vec!["one"]);
        assert_eq!(take_lines(&mut pending, b"o\n").unwrap(), vec!["two"]);
        assert!(pending.is_empty());
    }

    #[test]
    fn over_cap_line_closes_connection() {
        let mut pending = Vec::new();
        let long = vec![b'x'; LINE_CAP + 1];
        assert!(take_lines(&mut pending, &long).is_none());
    }
}
