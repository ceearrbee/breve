//! Caps the size of one run's log. Past the cap only warnings and errors go in, and warnings
//! stop sooner to keep room for a panic line. A dropped line isn't a writer error.

use std::io::Write;

pub(super) const RUN_BYTES: u64 = 10 * 1024 * 1024;

// Bytes past the limit that a full log still takes, warnings and errors together.
const ERROR_BYTES: u64 = 1024 * 1024;

// Warnings may use this share of `ERROR_BYTES`, and errors get the rest.
const WARN_BYTES: u64 = ERROR_BYTES / 2;

const NOTICE: &[u8] = b"This run's log is full. Only warning and error lines follow.\n";

pub(super) struct Capped<W> {
    inner: W,
    limit: u64,
    written: u64,
    noted: bool,
}

impl<W: Write> Capped<W> {
    pub(super) fn new(inner: W, limit: u64) -> Self {
        Self {
            inner,
            limit,
            written: 0,
            noted: false,
        }
    }
}

fn has_level(buf: &[u8], level: &[u8]) -> bool {
    buf.windows(level.len()).any(|word| word == level)
}

// The bytes past the limit that this line may use, or `None` if a full log drops it.
fn extra_allowed(buf: &[u8]) -> Option<u64> {
    if has_level(buf, b" ERROR ") {
        Some(ERROR_BYTES)
    } else if has_level(buf, b" WARN ") {
        Some(WARN_BYTES)
    } else {
        None
    }
}

impl<W: Write> Write for Capped<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let len = buf.len() as u64;
        if self.written + len <= self.limit {
            self.inner.write_all(buf)?;
            self.written += len;
            return Ok(buf.len());
        }
        if !self.noted {
            self.noted = true;
            self.inner.write_all(NOTICE)?;
            self.written = self.limit;
        }
        if extra_allowed(buf).is_some_and(|extra| self.written + len <= self.limit + extra) {
            self.inner.write_all(buf)?;
            self.written += len;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(capped: &Capped<Vec<u8>>) -> String {
        String::from_utf8(capped.inner.clone()).expect("text")
    }

    #[test]
    fn past_limit_keeps_warn_error() {
        let mut capped = Capped::new(Vec::new(), 20);
        for line in [
            "a INFO one\n",
            "b INFO two\n",
            "c DEBUG three\n",
            "d ERROR panic\n",
            "e INFO four\n",
            "f  WARN slow\n",
            "g TRACE five\n",
        ] {
            assert_eq!(capped.write(line.as_bytes()).expect("ok"), line.len());
        }
        let written = text(&capped);
        assert_eq!(
            written,
            format!(
                "a INFO one\n{}d ERROR panic\nf  WARN slow\n",
                String::from_utf8_lossy(NOTICE)
            )
        );
        assert_eq!(written.matches("full").count(), 1);
    }

    #[test]
    fn warn_flood_leaves_error_room() {
        let mut capped = Capped::new(Vec::new(), 0);
        let warn = format!("x  WARN {}\n", "y".repeat(1000));
        for _ in 0..2000 {
            capped.write_all(warn.as_bytes()).expect("ok");
        }
        let flooded = capped.inner.len() as u64;
        assert!(flooded <= WARN_BYTES + NOTICE.len() as u64, "{flooded}");
        assert!(flooded > WARN_BYTES / 2);
        capped.write_all(b"z ERROR panic\n").expect("ok");
        assert!(text(&capped).ends_with("z ERROR panic\n"));
    }

    #[test]
    fn error_lines_past_limit_bounded() {
        let mut capped = Capped::new(Vec::new(), 0);
        let line = format!("x ERROR {}\n", "y".repeat(1000));
        for _ in 0..2000 {
            capped.write_all(line.as_bytes()).expect("ok");
        }
        let size = capped.inner.len() as u64;
        assert!(size <= ERROR_BYTES + NOTICE.len() as u64, "{size}");
        assert!(size > ERROR_BYTES / 2);
    }
}
