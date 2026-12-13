//! Decides which steps of the welcome setup show, what mark each gets and where a run resumes.
//! It uses only `std`. The dialog passes the facts in and writes the settings.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Welcome,
    Words,
    Layout,
    Appearance,
    /// Only while this device is not verified.
    Encryption,
    Tour,
    Features,
    Conversation,
}

pub(crate) const ALL: [Step; 8] = [
    Step::Welcome,
    Step::Words,
    Step::Layout,
    Step::Appearance,
    Step::Encryption,
    Step::Tour,
    Step::Features,
    Step::Conversation,
];

impl Step {
    /// The value of `onboarding-setup-step`. It is stored and a name never changes.
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Words => "words",
            Self::Layout => "layout",
            Self::Appearance => "appearance",
            Self::Encryption => "encryption",
            Self::Tour => "tour",
            Self::Features => "features",
            Self::Conversation => "conversation",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        ALL.into_iter().find(|step| step.key() == key)
    }

    /// Skip is offered here only, and every other step goes on with Next.
    pub(crate) const fn skippable(self) -> bool {
        matches!(self, Self::Encryption)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Facts {
    pub(crate) verified: bool,
}

pub(crate) fn shown(facts: Facts) -> Vec<Step> {
    ALL.into_iter()
        .filter(|step| match step {
            Step::Encryption => !facts.verified,
            _ => true,
        })
        .collect()
}

/// Where the setup opens at start, or `None`. A stored step resumes a run that restarted for a
/// new wording set. Only Layout is a resume point, and any other value is stale.
pub(crate) fn opening(setup_seen: bool, earlier_user: bool, stored: &str) -> Option<Step> {
    match Step::from_key(stored) {
        Some(Step::Layout) => Some(Step::Layout),
        _ if setup_seen || earlier_user => None,
        _ => Some(Step::Welcome),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Done,
    Skipped,
    Current,
    Waiting,
}

#[derive(Clone, Debug)]
pub(crate) struct Run {
    steps: Vec<Step>,
    current: usize,
    completed: Vec<Step>,
    skipped: Vec<Step>,
}

impl Run {
    /// A run over the steps of `facts`, opened at `at`. The steps before it count as done.
    pub(crate) fn new(facts: Facts, at: Step) -> Self {
        let steps = shown(facts);
        let current = steps.iter().position(|step| *step >= at).unwrap_or(0);
        let completed = steps[..current].to_vec();
        Self {
            steps,
            current,
            completed,
            skipped: Vec::new(),
        }
    }

    pub(crate) fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub(crate) fn current(&self) -> Step {
        self.steps[self.current]
    }

    pub(crate) fn is_last(&self) -> bool {
        self.current + 1 == self.steps.len()
    }

    pub(crate) fn is_first(&self) -> bool {
        self.current == 0
    }

    pub(crate) fn step_number(&self, step: Step) -> Option<usize> {
        self.steps.iter().position(|s| *s == step).map(|i| i + 1)
    }

    pub(crate) fn mark_done(&mut self, step: Step) {
        self.skipped.retain(|skipped| *skipped != step);
        if self.steps.contains(&step) && !self.completed.contains(&step) {
            self.completed.push(step);
        }
    }

    /// Handles Next on the current step and returns false on the last one.
    pub(crate) fn next(&mut self) -> bool {
        let step = self.current();
        self.mark_done(step);
        self.advance()
    }

    /// Skips a skippable step and keeps an amber mark.
    pub(crate) fn skip(&mut self) -> bool {
        let step = self.current();
        if !step.skippable() {
            return false;
        }
        self.completed.retain(|done| *done != step);
        if !self.skipped.contains(&step) {
            self.skipped.push(step);
        }
        self.advance()
    }

    fn advance(&mut self) -> bool {
        if self.is_last() {
            return false;
        }
        self.current += 1;
        true
    }

    /// Back keeps every choice: each step writes its setting when made. It skips the steps
    /// that `passed` says no longer apply, such as Encryption once the device is verified. Returns
    /// false, without moving, when no earlier step remains.
    pub(crate) fn back_past(&mut self, passed: impl Fn(Step) -> bool) -> bool {
        match self.steps[..self.current]
            .iter()
            .rposition(|step| !passed(*step))
        {
            Some(index) => {
                self.current = index;
                true
            }
            None => false,
        }
    }

    pub(crate) fn go_to(&mut self, step: Step) -> bool {
        match self.steps.iter().position(|s| *s == step) {
            Some(index) => {
                self.current = index;
                true
            }
            None => false,
        }
    }

    pub(crate) fn mark(&self, step: Step) -> Mark {
        if self.steps.get(self.current) == Some(&step) {
            Mark::Current
        } else if self.skipped.contains(&step) {
            Mark::Skipped
        } else if self.completed.contains(&step) {
            Mark::Done
        } else {
            Mark::Waiting
        }
    }

    /// (steps marked done, steps shown), for the count under the step list.
    pub(crate) fn done_count(&self) -> (usize, usize) {
        let done = self
            .steps
            .iter()
            .filter(|step| self.completed.contains(step))
            .count();
        (done, self.steps.len())
    }

    /// "Step N of M" in the header bar, counted from 1.
    pub(crate) fn position(&self) -> (usize, usize) {
        (self.current + 1, self.steps.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NextLabel {
    Next,
    RestartAndContinue,
    Done,
}

pub(crate) const fn next_action_label(
    step: Step,
    is_last: bool,
    will_restart_words: bool,
) -> NextLabel {
    if matches!(step, Step::Words) && will_restart_words {
        NextLabel::RestartAndContinue
    } else if is_last {
        NextLabel::Done
    } else {
        NextLabel::Next
    }
}

/// Next on Words restarts Breve if the chosen set differs from this run's. Outside English, never.
pub(crate) fn words_restart(available: bool, active: &str, chosen: &str) -> bool {
    available && chosen != active
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: Facts = Facts { verified: false };
    const PLAIN: Facts = Facts { verified: true };

    #[test]
    fn unverified_device_shows_every_step() {
        assert_eq!(shown(NEW), ALL.to_vec());
    }

    #[test]
    fn verified_hides_encryption_step() {
        let steps = shown(PLAIN);
        assert_eq!(steps.len(), 7);
        assert!(!steps.contains(&Step::Encryption));
        assert!(steps.contains(&Step::Conversation));
        assert_eq!(Run::new(PLAIN, Step::Welcome).position(), (1, 7));
    }

    #[test]
    fn skip_marks_skipped_not_done() {
        let mut run = Run::new(NEW, Step::Encryption);
        assert!(run.skip());
        assert_eq!(run.mark(Step::Encryption), Mark::Skipped);
        assert_eq!(run.current(), Step::Tour);
    }

    #[test]
    fn only_encryption_can_be_skipped() {
        let mut run = Run::new(NEW, Step::Layout);
        assert!(!run.skip());
        assert_eq!(run.current(), Step::Layout);
    }

    #[test]
    fn next_after_skip_clears_mark() {
        let mut run = Run::new(NEW, Step::Encryption);
        run.skip();
        run.back_past(|_| false);
        run.next();
        assert_eq!(run.mark(Step::Encryption), Mark::Done);
    }

    #[test]
    fn back_past_leaves_marks_intact() {
        let mut run = Run::new(PLAIN, Step::Welcome);
        run.next();
        run.next();
        run.back_past(|_| false);
        assert_eq!(run.current(), Step::Words);
        assert_eq!(run.mark(Step::Welcome), Mark::Done);
        assert_eq!(run.mark(Step::Layout), Mark::Waiting);
        assert!(run.go_to(Step::Layout));
        assert!(run.go_to(Step::Tour));
        assert!(run.go_to(Step::Conversation));
        assert!(!run.go_to(Step::Encryption));
    }

    #[test]
    fn jump_ahead_marks_nothing_done() {
        let mut run = Run::new(NEW, Step::Welcome);
        assert_eq!(run.step_number(Step::Welcome), Some(1));
        assert_eq!(run.step_number(Step::Conversation), Some(8));
        assert_eq!(run.done_count(), (0, 8));

        run.next();
        assert_eq!(run.done_count(), (1, 8));
        assert!(run.go_to(Step::Tour));
        assert_eq!(run.current(), Step::Tour);
        assert_eq!(run.mark(Step::Welcome), Mark::Done);
        assert_eq!(run.mark(Step::Words), Mark::Waiting);
        assert_eq!(run.done_count(), (1, 8));

        run.mark_done(Step::Encryption);
        assert_eq!(run.mark(Step::Encryption), Mark::Done);
        assert_eq!(run.done_count(), (2, 8));
    }

    #[test]
    fn back_first_next_last_noop() {
        let mut run = Run::new(PLAIN, Step::Welcome);
        assert!(!run.back_past(|_| false));
        assert!(run.go_to(Step::Welcome));
        let mut last = Run::new(PLAIN, Step::Conversation);
        assert!(last.is_last());
        assert!(!last.next());
    }

    #[test]
    fn resumed_run_counts_done_steps() {
        let run = Run::new(PLAIN, Step::Layout);
        assert_eq!(run.mark(Step::Welcome), Mark::Done);
        assert_eq!(run.mark(Step::Words), Mark::Done);
        assert_eq!(run.mark(Step::Layout), Mark::Current);
        assert_eq!(run.done_count(), (2, 7));
        assert_eq!(run.position(), (3, 7));
    }

    #[test]
    fn hidden_opening_step_opens_next() {
        let run = Run::new(PLAIN, Step::Encryption);
        assert_eq!(run.current(), Step::Tour);
    }

    #[test]
    fn first_session_opens_on_welcome() {
        assert_eq!(opening(false, false, ""), Some(Step::Welcome));
    }

    #[test]
    fn finished_setup_opens_nothing() {
        assert_eq!(opening(false, true, ""), None);
        assert_eq!(opening(true, false, ""), None);
    }

    #[test]
    fn new_words_restart_resumes_layout() {
        assert_eq!(opening(false, false, "layout"), Some(Step::Layout));
        assert_eq!(opening(true, true, "layout"), Some(Step::Layout));
    }

    #[test]
    fn unknown_stored_step_is_ignored() {
        assert_eq!(opening(true, false, "tour"), None);
        assert_eq!(opening(true, false, "from-a-newer-version"), None);
        assert_eq!(opening(false, false, "tour"), Some(Step::Welcome));
    }

    #[test]
    fn stored_keys_do_not_change() {
        let keys: Vec<&str> = ALL.iter().map(|step| step.key()).collect();
        assert_eq!(
            keys,
            [
                "welcome",
                "words",
                "layout",
                "appearance",
                "encryption",
                "tour",
                "features",
                "conversation"
            ]
        );
        assert!(ALL
            .iter()
            .all(|step| Step::from_key(step.key()) == Some(*step)));
    }

    #[test]
    fn back_passes_inapplicable_step() {
        let mut run = Run::new(NEW, Step::Tour);
        assert!(run.back_past(|step| step == Step::Encryption));
        assert_eq!(run.current(), Step::Appearance);
    }

    #[test]
    fn back_without_earlier_step_is_noop() {
        let mut run = Run::new(NEW, Step::Words);
        assert!(!run.back_past(|step| step == Step::Welcome));
        assert_eq!(run.current(), Step::Words);
    }

    #[test]
    fn new_set_restarts() {
        assert!(words_restart(true, "matrix", "discord"));
    }

    #[test]
    fn running_set_does_not_restart() {
        assert!(!words_restart(true, "discord", "discord"));
    }

    #[test]
    fn outside_english_nothing_restarts() {
        assert!(!words_restart(false, "matrix", "discord"));
    }

    #[test]
    fn next_label_matches_step_state() {
        assert_eq!(
            next_action_label(Step::Words, false, true),
            NextLabel::RestartAndContinue
        );
        assert_eq!(
            next_action_label(Step::Words, false, false),
            NextLabel::Next
        );
        assert_eq!(
            next_action_label(Step::Layout, false, true),
            NextLabel::Next
        );
        assert_eq!(
            next_action_label(Step::Conversation, true, false),
            NextLabel::Done
        );
    }
}
