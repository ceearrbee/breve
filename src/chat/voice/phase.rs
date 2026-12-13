//! What the recording bar does for each press, in each phase. A press while the file closes does
//! nothing. Send during a recording only stops it, which makes every recording reviewed.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Idle,
    Recording,
    Finishing,
    /// Stopped, waiting for Play, Send or Delete.
    Ready,
}

impl Phase {
    pub(crate) fn has_recording(self) -> bool {
        self != Phase::Idle
    }

    /// Opening a conversation deletes a held recording. A reopen of the same room and thread
    /// keeps a stopped one, but a running microphone or a finish in flight can't be kept.
    pub(crate) fn lost_on_open(self, same_conversation: bool) -> bool {
        self.has_recording() && !(same_conversation && self == Phase::Ready)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Press {
    Record,
    Send,
    Delete,
    Limit,
    Play,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Start,
    FinishAndKeep,
    SendKept,
    TogglePlayback,
    Discard,
    Ignore,
}

pub(crate) fn step(phase: Phase, press: Press) -> Step {
    match (phase, press) {
        (Phase::Idle, Press::Record) => Step::Start,
        (Phase::Recording, Press::Send | Press::Limit) => Step::FinishAndKeep,
        (Phase::Recording | Phase::Ready, Press::Delete) => Step::Discard,
        (Phase::Ready, Press::Send) => Step::SendKept,
        (Phase::Ready, Press::Play) => Step::TogglePlayback,
        _ => Step::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::{step, Phase, Press, Step};

    #[test]
    fn only_other_room_loses_recording() {
        assert!(Phase::Ready.lost_on_open(false));
        assert!(Phase::Recording.lost_on_open(false));
        assert!(!Phase::Ready.lost_on_open(true), "reopen keeps recording");
        assert!(!Phase::Idle.lost_on_open(false), "nothing to lose");
    }

    #[test]
    fn one_action_per_press() {
        assert_eq!(step(Phase::Idle, Press::Record), Step::Start);
        assert_eq!(step(Phase::Idle, Press::Send), Step::Ignore);
        assert_eq!(step(Phase::Recording, Press::Send), Step::FinishAndKeep);
        assert_eq!(step(Phase::Recording, Press::Delete), Step::Discard);
        assert_eq!(step(Phase::Recording, Press::Limit), Step::FinishAndKeep);
        assert_eq!(step(Phase::Recording, Press::Record), Step::Ignore);
        assert_eq!(step(Phase::Ready, Press::Send), Step::SendKept);
        assert_eq!(step(Phase::Ready, Press::Delete), Step::Discard);
        assert_eq!(step(Phase::Ready, Press::Limit), Step::Ignore);
        assert_eq!(step(Phase::Ready, Press::Play), Step::TogglePlayback);
    }

    #[test]
    fn recording_not_sent_before_kept() {
        let steps: Vec<Step> = [
            Phase::Idle,
            Phase::Recording,
            Phase::Finishing,
            Phase::Ready,
        ]
        .into_iter()
        .map(|phase| step(phase, Press::Send))
        .collect();
        assert_eq!(
            steps,
            [
                Step::Ignore,
                Step::FinishAndKeep,
                Step::Ignore,
                Step::SendKept
            ]
        );
        for phase in [Phase::Idle, Phase::Recording, Phase::Finishing] {
            assert_eq!(step(phase, Press::Play), Step::Ignore, "{phase:?}");
        }
    }

    #[test]
    fn only_idle_bar_holds_none() {
        assert!(!Phase::Idle.has_recording());
        for phase in [Phase::Recording, Phase::Finishing, Phase::Ready] {
            assert!(phase.has_recording());
        }
    }

    #[test]
    fn press_while_closing_does_nothing() {
        for press in [
            Press::Record,
            Press::Send,
            Press::Delete,
            Press::Limit,
            Press::Play,
        ] {
            assert_eq!(step(Phase::Finishing, press), Step::Ignore);
        }
    }
}
