//! Reads a clipboard stream to the end, capped by total size and by time between reads.

use std::time::Duration;

use gtk::prelude::*;
use gtk::{gio, glib};

pub(super) const PASTE_STALL: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub(super) enum SpoolStop {
    Failed(glib::Error),
    TooLarge,
    Silent,
}

pub(super) async fn spool(
    stream: &gio::InputStream,
    budget: u64,
    stall: Duration,
) -> Result<Vec<u8>, SpoolStop> {
    use futures_util::future::{select, Either};
    let mut bytes = Vec::new();
    loop {
        let read = stream.read_bytes_future(64 * 1024, glib::Priority::DEFAULT);
        // Dropping the future cancels the read.
        let chunk = match select(read, glib::timeout_future(stall)).await {
            Either::Left((Ok(chunk), _)) => chunk,
            Either::Left((Err(error), _)) => return Err(SpoolStop::Failed(error)),
            Either::Right(_) => return Err(SpoolStop::Silent),
        };
        if chunk.is_empty() {
            return Ok(bytes);
        }
        if (bytes.len() + chunk.len()) as u64 > budget {
            return Err(SpoolStop::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::{spool, SpoolStop};
    use futures_util::future::{select, Either};
    use gtk::prelude::*;
    use gtk::{gio, glib};
    use std::time::Duration;

    fn memory(len: usize) -> gio::InputStream {
        gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(vec![7u8; len])).upcast()
    }

    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        glib::MainContext::default().block_on(future)
    }

    #[test]
    fn stream_read_to_end() {
        let read = run(spool(&memory(200_000), 1 << 20, Duration::from_secs(5)));
        assert_eq!(read.expect("the bytes").len(), 200_000);
    }

    #[test]
    fn stream_over_budget_is_refused() {
        let read = run(spool(&memory(200_000), 100_000, Duration::from_secs(5)));
        assert!(matches!(read, Err(SpoolStop::TooLarge)));
    }

    pub(in crate::chat) fn silent_stream(
        dir: &std::path::Path,
    ) -> (gio::InputStream, std::thread::JoinHandle<()>) {
        use std::os::unix::ffi::OsStrExt;
        let fifo = dir.join("silent");
        let c_path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).expect("a path");
        // SAFETY: a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0, "mkfifo");
        let writer_path = fifo.clone();
        let writer = std::thread::spawn(move || {
            let _held = std::fs::OpenOptions::new().write(true).open(writer_path);
            std::thread::sleep(Duration::from_secs(4));
        });
        let stream = gio::File::for_path(&fifo)
            .read(gio::Cancellable::NONE)
            .expect("the pipe opens");
        (stream.upcast(), writer)
    }

    #[test]
    fn silent_source_ends_read() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let (stream, _writer) = silent_stream(dir.path());
        let outcome = run(async {
            let read = std::pin::pin!(spool(&stream, 1 << 20, Duration::from_millis(100)));
            let bound = std::pin::pin!(glib::timeout_future(Duration::from_secs(2)));
            match select(read, bound).await {
                Either::Left((read, _)) => Some(read),
                Either::Right(_) => None,
            }
        });
        assert!(
            matches!(outcome, Some(Err(SpoolStop::Silent))),
            "silent source: {outcome:?}"
        );
    }
}
