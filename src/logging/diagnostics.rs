//! Diagnostics a user copies into a problem report, ending with the tail of the log.
//! The log can be megabytes, so read it on a worker thread.

use std::path::Path;

const TAIL_LINES: usize = 120;

const TAIL_BYTES: u64 = 256 * 1024;

// The end of the log, at most `TAIL_BYTES`, from the first whole line. A cut never splits one.
fn tail_of(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let start = size.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let whole = if start == 0 {
        &bytes[..]
    } else {
        bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(&[][..], |at| &bytes[at + 1..])
    };
    Some(String::from_utf8_lossy(whole).into_owned())
}

pub(crate) fn report(memory: &str, log: Option<&Path>) -> String {
    let mut text = format!(
        "Breve {}\nApp ID: {}\nSystem: {} ({})\nMemory: {memory}\nStartup: {}\n",
        crate::shell::updates::shown_version(),
        crate::config::APP_ID,
        std::env::consts::OS,
        std::env::consts::ARCH,
        crate::support::metrics::startup_line(),
    );
    if let Some(tail) = log.and_then(tail_of) {
        let lines: Vec<&str> = tail.lines().collect();
        text.push_str("\n--- recent log ---\n");
        text.push_str(&lines[lines.len().saturating_sub(TAIL_LINES)..].join("\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{report, TAIL_LINES};

    #[test]
    fn report_keeps_newest_log_lines() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("breve.log");
        let log: Vec<String> = (0..200).map(|n| format!("line {n}")).collect();
        std::fs::write(&path, log.join("\n")).expect("write");

        let text = report("rss 1 MiB", Some(&path));

        assert!(text.contains("Memory: rss 1 MiB"));
        assert!(text.contains("line 199"));
        assert!(text.contains(&format!("line {}", 200 - TAIL_LINES)));
        assert!(!text.contains(&format!("line {}\n", 200 - TAIL_LINES - 1)));
    }

    #[test]
    fn large_log_reads_from_end() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("breve.log");
        let mut log = "é".repeat(usize::try_from(super::TAIL_BYTES).expect("a size"));
        for n in 0..200 {
            std::fmt::Write::write_fmt(&mut log, format_args!("\nline {n}")).expect("text");
        }
        std::fs::write(&path, log).expect("write");
        let tail = super::tail_of(&path).expect("a tail");
        assert!(tail.len() as u64 <= super::TAIL_BYTES);
        assert!(tail.ends_with("line 199"));
        let text = report("m", Some(&path));
        assert!(text.contains("line 199"));
        assert!(!text.contains('\u{fffd}'));
    }

    #[test]
    fn missing_log_gives_only_header() {
        let dir = tempfile::tempdir().expect("tempdir");
        let text = report("m", Some(&dir.path().join("absent.log")));
        assert!(text.starts_with("Breve "));
        assert!(!text.contains("recent log"));
        assert!(!report("m", None).contains("recent log"));
    }
}
