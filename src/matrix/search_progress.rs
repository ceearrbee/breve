//! Progress of a read of homeserver history, which holds the oldest time reached and the number of
//! events read. The SDK runtime writes it, and Search and History poll it on a timer.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reach {
    pub oldest_ms: u64,
    pub events: usize,
    pub at_start: bool,
}

#[derive(Debug)]
pub(crate) struct ScanProgress {
    // `u64::MAX` before the first event with a time.
    oldest_ms: AtomicU64,
    events: AtomicUsize,
    at_start: AtomicBool,
}

impl Default for ScanProgress {
    fn default() -> Self {
        Self {
            oldest_ms: AtomicU64::new(u64::MAX),
            events: AtomicUsize::new(0),
            at_start: AtomicBool::new(false),
        }
    }
}

impl ScanProgress {
    /// Records one page, given each event's timestamp (0 if it has none).
    pub(crate) fn note(&self, times_ms: &[u64]) {
        self.events.fetch_add(times_ms.len(), Ordering::Relaxed);
        if let Some(oldest) = times_ms.iter().copied().filter(|ms| *ms > 0).min() {
            self.oldest_ms.fetch_min(oldest, Ordering::Relaxed);
        }
    }

    pub(crate) fn reached_start(&self) {
        self.at_start.store(true, Ordering::Relaxed);
    }

    /// `None` before the first event.
    pub(crate) fn snapshot(&self) -> Option<Reach> {
        let events = self.events.load(Ordering::Relaxed);
        let at_start = self.at_start.load(Ordering::Relaxed);
        if events == 0 && !at_start {
            return None;
        }
        let oldest = self.oldest_ms.load(Ordering::Relaxed);
        Some(Reach {
            oldest_ms: if oldest == u64::MAX { 0 } else { oldest },
            events,
            at_start,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_without_events_is_none() {
        assert_eq!(ScanProgress::default().snapshot(), None);
    }

    #[test]
    fn reach_is_oldest_time_count() {
        let scan = ScanProgress::default();
        scan.note(&[3_000, 1_000, 2_000]);
        assert_eq!(
            scan.snapshot(),
            Some(Reach {
                oldest_ms: 1_000,
                events: 3,
                at_start: false
            })
        );
        scan.note(&[5_000]);
        scan.note(&[500]);
        scan.reached_start();
        assert_eq!(
            scan.snapshot(),
            Some(Reach {
                oldest_ms: 500,
                events: 5,
                at_start: true
            })
        );
    }

    #[test]
    fn untimed_events_count_in_reach() {
        let scan = ScanProgress::default();
        scan.note(&[0, 0]);
        assert_eq!(
            scan.snapshot(),
            Some(Reach {
                oldest_ms: 0,
                events: 2,
                at_start: false
            })
        );
    }
}
