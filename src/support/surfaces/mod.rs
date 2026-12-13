//! Surfaces the string editor (`just strings-edit`) opens, built only with feature `string-pick`.
//! `BREVE_SURFACE_SOCKET` names the socket. A connection sends one JSON line (`list` or `open`).

pub(crate) mod catalog;
mod open;
mod texts;

use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{gio, glib};

const SOCKET_ENV: &str = "BREVE_SURFACE_SOCKET";
const READ_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

// Whether the listener may take `path`: nothing is there, or a socket left by an
// earlier run. Never a user's file or directory.
fn may_replace(path: &std::path::Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.file_type().is_socket(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Listens where the editor asks, for the life of the process. No text goes to the log.
pub(crate) fn install() {
    let Some(path) = std::env::var_os(SOCKET_ENV).map(PathBuf::from) else {
        return;
    };
    if !may_replace(&path) {
        tracing::warn!("surface socket path holds file that is not a socket");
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
        tracing::warn!("surface socket failed to open: {error}");
        return;
    }
    service.connect_incoming(|_, connection, _| {
        let connection = connection.clone();
        glib::spawn_future_local(async move {
            let line = glib::future_with_timeout(READ_WAIT, read_line(&connection.input_stream()))
                .await
                .unwrap_or(Err("the line did not arrive in time"));
            let answer = match line {
                Ok(line) => answer(&line).await,
                Err(why) => catalog::error_line(why),
            };
            let output = connection.output_stream();
            let _ = output
                .write_all_future(answer.into_bytes(), glib::Priority::DEFAULT)
                .await;
            let _ = connection.close_future(glib::Priority::DEFAULT).await;
        });
        true
    });
    service.start();
    SERVICE.with(|kept| kept.replace(Some(service)));
}

thread_local! {
    static SERVICE: std::cell::RefCell<Option<gio::SocketService>> =
        const { std::cell::RefCell::new(None) };
}

async fn read_line(input: &gio::InputStream) -> Result<String, &'static str> {
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let chunk = input
            .read_bytes_future(1024, glib::Priority::DEFAULT)
            .await
            .map_err(|_| "the line did not arrive")?;
        if chunk.is_empty() {
            break;
        }
        pending.extend_from_slice(&chunk);
        if pending.contains(&b'\n') {
            break;
        }
        if pending.len() > catalog::LINE_CAP {
            return Err("the line is too long");
        }
    }
    let end = pending
        .iter()
        .position(|byte| *byte == b'\n')
        .unwrap_or(pending.len());
    String::from_utf8(pending[..end].to_vec()).map_err(|_| "the line is not UTF-8")
}

async fn answer(line: &str) -> String {
    match catalog::parse(line) {
        Ok(catalog::Request::List) => catalog::list_line(),
        Ok(catalog::Request::Open(id)) => {
            let Some(surface) = catalog::find(&id) else {
                return catalog::failed_line(&id, "no surface has this ID");
            };
            let Some(_busy) = open::Busy::begin() else {
                return catalog::failed_line(&id, "Another surface is opening. Try again.");
            };
            match open::open(surface).await {
                Ok(texts) => catalog::opened_line(&id, &texts),
                Err(why) => catalog::failed_line(&id, &why),
            }
        }
        Err(why) => catalog::error_line(&why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_socket_or_none_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let none = dir.path().join("none.sock");
        assert!(may_replace(&none));
        let file = dir.path().join("file");
        std::fs::write(&file, "keep").unwrap();
        assert!(!may_replace(&file));
        assert!(!may_replace(dir.path()));
        let socket = dir.path().join("s.sock");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert!(may_replace(&socket));
    }
}
