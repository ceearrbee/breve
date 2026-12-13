//! Progress of a running export. The export writes it on the SDK runtime, and the dialog reads a
//! [`Snapshot`] on a timer.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Reading,
    Downloading,
}

/// Counters of one export. Each is written by one task and read by the dialog.
#[derive(Debug, Default)]
pub(crate) struct ExportProgress {
    pub(crate) messages: Arc<AtomicUsize>,
    downloading: AtomicBool,
    files_total: AtomicUsize,
    files_done: AtomicUsize,
    bytes_done: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) stage: Stage,
    pub(crate) messages: usize,
    pub(crate) files_total: usize,
    pub(crate) files_done: usize,
    pub(crate) bytes_done: u64,
}

impl ExportProgress {
    pub(crate) fn start_downloads(&self, total: usize) {
        self.files_total.store(total, Ordering::Relaxed);
        self.downloading.store(true, Ordering::Relaxed);
    }

    /// `bytes` is 0 where the file stays a link.
    pub(crate) fn file_done(&self, bytes: u64) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
        self.bytes_done.fetch_add(bytes, Ordering::Relaxed);
    }

    pub(crate) fn snapshot(&self) -> Snapshot {
        Snapshot {
            stage: if self.downloading.load(Ordering::Relaxed) {
                Stage::Downloading
            } else {
                Stage::Reading
            },
            messages: self.messages.load(Ordering::Relaxed),
            files_total: self.files_total.load(Ordering::Relaxed),
            files_done: self.files_done.load(Ordering::Relaxed),
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
        }
    }
}

impl Snapshot {
    pub(crate) fn fraction(&self) -> f64 {
        if self.files_total == 0 {
            return 0.0;
        }
        #[expect(clippy::cast_precision_loss)]
        let fraction = self.files_done as f64 / self.files_total as f64;
        fraction.clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_moves_to_downloads() {
        let progress = ExportProgress::default();
        progress.messages.store(12, Ordering::Relaxed);
        let before = progress.snapshot();
        assert_eq!(before.stage, Stage::Reading);
        assert_eq!(before.messages, 12);
        assert!(before.fraction().abs() < f64::EPSILON);

        progress.start_downloads(4);
        progress.file_done(1000);
        progress.file_done(0);
        let after = progress.snapshot();
        assert_eq!(after.stage, Stage::Downloading);
        assert_eq!((after.files_done, after.files_total), (2, 4));
        assert_eq!(after.bytes_done, 1000);
        assert!((after.fraction() - 0.5).abs() < f64::EPSILON);
    }

    #[test]
    fn zero_files_gives_zero_fraction() {
        let progress = ExportProgress::default();
        progress.start_downloads(0);
        assert!(progress.snapshot().fraction().abs() < f64::EPSILON);
        progress.file_done(1);
        progress.file_done(1);
        progress.start_downloads(1);
        assert!((progress.snapshot().fraction() - 1.0).abs() < f64::EPSILON);
    }
}
