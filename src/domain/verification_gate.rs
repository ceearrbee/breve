//! Decides which verification requests get a dialog. A sender gets one open dialog and one
//! request per [`COOLDOWN`]. All others share one, at most [`OTHERS_PER_MINUTE`] a minute.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Minimum time between two requests from one sender that both get a dialog.
pub(crate) const COOLDOWN: Duration = Duration::from_secs(10);

pub(crate) const OTHERS_PER_MINUTE: usize = 3;

const MINUTE: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
pub(crate) struct VerificationGate {
    /// Senders with an open dialog, and whether each is this account.
    open: HashMap<String, bool>,
    last: HashMap<String, Instant>,
    /// When each recent dialog for another user opened.
    others: VecDeque<Instant>,
}

impl VerificationGate {
    /// `own` marks a request from this account. A request that gets a dialog stays open
    /// until [`Self::closed`].
    pub(crate) fn admit(&mut self, sender: &str, own: bool, now: Instant) -> bool {
        if self.open.contains_key(sender) {
            return false;
        }
        self.last
            .retain(|_, at| now.saturating_duration_since(*at) < COOLDOWN);
        let recent = self.last.contains_key(sender);
        self.last.insert(sender.to_owned(), now);
        if recent {
            return false;
        }
        if !own {
            while self
                .others
                .front()
                .is_some_and(|at| now.saturating_duration_since(*at) >= MINUTE)
            {
                self.others.pop_front();
            }
            let other_open = self.open.values().any(|own| !own);
            if other_open || self.others.len() >= OTHERS_PER_MINUTE {
                return false;
            }
            self.others.push_back(now);
        }
        self.open.insert(sender.to_owned(), own);
        true
    }

    pub(crate) fn closed(&mut self, sender: &str) {
        self.open.remove(sender);
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{VerificationGate, COOLDOWN, OTHERS_PER_MINUTE};

    #[test]
    fn sender_gets_one_open_dialog() {
        let mut gate = VerificationGate::default();
        let start = Instant::now();
        assert!(gate.admit("@mallory:example.org", false, start));
        assert!(!gate.admit("@mallory:example.org", false, start + COOLDOWN * 3));
        assert!(
            gate.admit("@me:example.org", true, start),
            "own device admitted"
        );
    }

    #[test]
    fn closed_dialog_admits_after_cooldown() {
        let mut gate = VerificationGate::default();
        let start = Instant::now();
        assert!(gate.admit("@bob:example.org", false, start));
        gate.closed("@bob:example.org");
        assert!(!gate.admit("@bob:example.org", false, start + Duration::from_secs(1)));
        // A refused request also restarts the wait. A flood never gets through.
        assert!(!gate.admit("@bob:example.org", false, start + COOLDOWN));
        assert!(gate.admit("@bob:example.org", false, start + COOLDOWN * 3));
    }

    #[test]
    fn gate_limits_other_senders_dialogs() {
        let mut gate = VerificationGate::default();
        let start = Instant::now();
        assert!(gate.admit("@alice:example.org", false, start));
        assert!(
            !gate.admit("@bob:example.org", false, start),
            "other person, dialog open"
        );
        assert!(
            gate.admit("@me:example.org", true, start),
            "own account admitted"
        );
        let mut at = start;
        let mut admitted = 1;
        for n in 0..10 {
            gate.closed(&format!("@{n}:x"));
            gate.closed("@alice:example.org");
            at += Duration::from_secs(1);
            if gate.admit(&format!("@{}:x", n + 1), false, at) {
                admitted += 1;
                gate.closed(&format!("@{}:x", n + 1));
            }
        }
        assert_eq!(admitted, OTHERS_PER_MINUTE);
        assert!(gate.admit("@late:example.org", false, start + Duration::from_secs(61)));
    }

    // A flood of new accounts must not grow the gate.
    #[test]
    fn old_senders_leave_gate() {
        let mut gate = VerificationGate::default();
        let start = Instant::now();
        for n in 0..100 {
            gate.admit(&format!("@{n}:x"), false, start);
        }
        gate.admit("@last:example.org", false, start + COOLDOWN);
        assert_eq!(gate.last.len(), 1);
    }
}
