//! Task that owns one timeline, forwards its diff batches and serves commands.

use std::sync::Arc;

use futures_util::{FutureExt, Stream, StreamExt};
use matrix_sdk_ui::eyeball_im::VectorDiff;
use matrix_sdk_ui::timeline::TimelineItem;
use matrix_sdk_ui::Timeline;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use super::command::{handle_command, TimelineCommand};
use super::{TimelineStatus, INITIAL_FILL_PAGE_BUDGET, INITIAL_TARGET, PAGE_BUDGET};

type Loading = futures_util::future::BoxFuture<'static, Loaded>;

struct Loaded {
    repaired: bool,
    // The run of the initial fill, or `None` for a load the view asked for.
    fill: Option<Fill>,
}

enum Event {
    Batch(Option<Vec<VectorDiff<Arc<TimelineItem>>>>),
    Command(Option<TimelineCommand>),
    Loaded(Loaded),
}

/// Older history loads beside the command loop, so a send never waits for a page.
#[expect(clippy::expect_used, reason = "build invariant")]
pub(super) async fn forward(
    timeline: Timeline,
    stream: impl Stream<Item = Vec<VectorDiff<Arc<TimelineItem>>>> + Send + 'static,
    diff_tx: UnboundedSender<Vec<VectorDiff<Arc<TimelineItem>>>>,
    mut command_rx: UnboundedReceiver<TimelineCommand>,
    status_tx: UnboundedSender<TimelineStatus>,
) {
    futures_util::pin_mut!(stream);
    let timeline = Arc::new(timeline);
    let mut pump = Pump::new(&timeline, diff_tx, status_tx);
    // Pagination needs a `prev_batch` token, which can arrive after the room
    // opens. The fill runs again after each batch until it is done.
    let mut loading = Some(pump.fill(&timeline));
    // The commands that run beside the loop. A close lets them end. See `release`.
    let mut side = tokio::task::JoinSet::new();
    let members = super::member_fetch::claim(timeline.room()).then(|| {
        let timeline = Arc::clone(&timeline);
        let room = timeline.room().clone();
        side.spawn(super::member_fetch::settled(room, async move {
            timeline.fetch_members().await;
        }))
    });
    loop {
        let event = tokio::select! {
            batch = stream.next() => Event::Batch(batch),
            command = command_rx.recv() => Event::Command(command),
            loaded = async { loading.as_mut().expect("a load runs").await }, if loading.is_some() => {
                Event::Loaded(loaded)
            }
        };
        let keep = match event {
            Event::Batch(batch) => {
                let keep = pump.on_batch(batch);
                if keep && loading.is_none() && !pump.fill.done {
                    loading = Some(pump.fill(&timeline));
                }
                keep
            }
            Event::Command(Some(TimelineCommand::Paginate)) => {
                match loading {
                    Some(_) => pump.wanted.older = true,
                    None => loading = Some(pump.page(&timeline)),
                }
                true
            }
            Event::Command(Some(TimelineCommand::PaginateForward)) => {
                match loading {
                    Some(_) => pump.wanted.newer = true,
                    None => loading = Some(pump.page_newer(&timeline)),
                }
                true
            }
            Event::Command(Some(command)) if dispatch_of(&command) != Dispatch::InOrder => {
                pump.spawn_concurrent(&timeline, &mut side, command);
                true
            }
            Event::Command(command) => pump.on_command(&timeline, command).await,
            Event::Loaded(loaded) => {
                pump.on_loaded(loaded);
                loading = if pump.wanted.older {
                    Some(pump.page(&timeline))
                } else if pump.wanted.newer {
                    Some(pump.page_newer(&timeline))
                } else {
                    None
                };
                true
            }
        };
        if !keep {
            break;
        }
    }
    release(side, [pump.typing.take(), members]);
}

// Lets side commands finish after a close. A delete, pin or read marker sent just before the
// tab closed still reaches the homeserver. Typing notices and the member fetch are aborted.
fn release(mut side: tokio::task::JoinSet<()>, stops: [Option<tokio::task::AbortHandle>; 2]) {
    for handle in stops.into_iter().flatten() {
        handle.abort();
    }
    side.detach_all();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dispatch {
    InOrder,
    // Runs in its own task. It waits on the network and order does not matter.
    Concurrent,
    ReplacesPrevious,
}

fn dispatch_of(command: &TimelineCommand) -> Dispatch {
    match command {
        TimelineCommand::Typing(_) => Dispatch::ReplacesPrevious,
        TimelineCommand::MarkRead { .. }
        | TimelineCommand::SendReadReceipt { .. }
        | TimelineCommand::Redact { .. }
        | TimelineCommand::Pin(_)
        | TimelineCommand::Report { .. }
        | TimelineCommand::EditHistory { .. }
        | TimelineCommand::FullyRead { .. } => Dispatch::Concurrent,
        _ => Dispatch::InOrder,
    }
}

// Page requests that arrived while another load ran.
#[derive(Debug, Default, Clone, Copy)]
struct Wanted {
    older: bool,
    newer: bool,
}

struct Pump {
    room_id: matrix_sdk::ruma::OwnedRoomId,
    diff_tx: UnboundedSender<Vec<VectorDiff<Arc<TimelineItem>>>>,
    status_tx: UnboundedSender<TimelineStatus>,
    // One reset of the event cache per open timeline. See `cache_repair`.
    repaired: bool,
    fill: Fill,
    first_batch: bool,
    wanted: Wanted,
    typing: Option<tokio::task::AbortHandle>,
}

impl Pump {
    fn new(
        timeline: &Timeline,
        diff_tx: UnboundedSender<Vec<VectorDiff<Arc<TimelineItem>>>>,
        status_tx: UnboundedSender<TimelineStatus>,
    ) -> Self {
        Self {
            room_id: timeline.room().room_id().to_owned(),
            diff_tx,
            status_tx,
            repaired: false,
            fill: Fill::default(),
            first_batch: true,
            wanted: Wanted::default(),
            typing: None,
        }
    }

    fn fill(&self, timeline: &Arc<Timeline>) -> Loading {
        let (timeline, status_tx) = (Arc::clone(timeline), self.status_tx.clone());
        let (mut repaired, pages) = (self.repaired, self.fill.pages);
        async move {
            let fill = fill_once(&timeline, &status_tx, &mut repaired, pages).await;
            Loaded {
                repaired,
                fill: Some(fill),
            }
        }
        .boxed()
    }

    fn page(&mut self, timeline: &Arc<Timeline>) -> Loading {
        self.wanted.older = false;
        let (timeline, status_tx) = (Arc::clone(timeline), self.status_tx.clone());
        let mut repaired = self.repaired;
        async move {
            super::command::paginate(&timeline, &status_tx, &mut repaired).await;
            Loaded {
                repaired,
                fill: None,
            }
        }
        .boxed()
    }

    fn page_newer(&mut self, timeline: &Arc<Timeline>) -> Loading {
        self.wanted.newer = false;
        let (timeline, status_tx) = (Arc::clone(timeline), self.status_tx.clone());
        let repaired = self.repaired;
        async move {
            super::command::paginate_forward(&timeline, &status_tx).await;
            Loaded {
                repaired,
                fill: None,
            }
        }
        .boxed()
    }

    fn on_loaded(&mut self, loaded: Loaded) {
        self.repaired |= loaded.repaired;
        if let Some(fill) = loaded.fill {
            tracing::debug!(
                room = self.room(),
                reached_start = fill.reached_start,
                items = fill.items,
                filled = fill.done,
                "initial fill attempt"
            );
            self.fill = fill;
        }
    }

    fn on_batch(&mut self, batch: Option<Vec<VectorDiff<Arc<TimelineItem>>>>) -> bool {
        // The SDK feed ended while the room is open and nothing restarts it.
        let Some(diffs) = batch else {
            tracing::warn!(room = self.room(), "timeline feed ended");
            return false;
        };
        if self.first_batch {
            self.first_batch = false;
            tracing::debug!(room = self.room(), diffs = diffs.len(), "first live batch");
        }
        if self.diff_tx.send(diffs).is_err() {
            tracing::debug!(room = self.room(), "conversation released timeline");
            return false;
        }
        true
    }

    async fn on_command(&mut self, timeline: &Timeline, command: Option<TimelineCommand>) -> bool {
        let Some(command) = command else {
            tracing::debug!(room = self.room(), "conversation closed timeline");
            return false;
        };
        handle_command(timeline, command, &self.status_tx, &mut self.repaired).await;
        true
    }

    // A typing notice aborts the previous one, so the last state is the one sent.
    fn spawn_concurrent(
        &mut self,
        timeline: &Arc<Timeline>,
        side: &mut tokio::task::JoinSet<()>,
        command: TimelineCommand,
    ) {
        // Reap what ended, so the set does not grow.
        while side.try_join_next().is_some() {}
        let latest = dispatch_of(&command) == Dispatch::ReplacesPrevious;
        let (timeline, status_tx) = (Arc::clone(timeline), self.status_tx.clone());
        let handle = side.spawn(async move {
            // Only a page sets the repair flag, and a page is in the loop.
            handle_command(&timeline, command, &status_tx, &mut false).await;
        });
        if latest {
            if let Some(before) = self.typing.replace(handle) {
                before.abort();
            }
        }
    }

    fn room(&self) -> String {
        crate::logging::scoped(&self.room_id)
    }
}

#[derive(Default)]
struct Fill {
    pages: u16,
    done: bool,
    reached_start: bool,
    items: usize,
}

async fn fill_once(
    timeline: &Timeline,
    status_tx: &UnboundedSender<TimelineStatus>,
    repaired: &mut bool,
    pages_before: u16,
) -> Fill {
    let _ = status_tx.send(TimelineStatus::Loading);
    let run = crate::matrix::cache_repair::paginate_repairing(
        timeline,
        INITIAL_TARGET,
        PAGE_BUDGET,
        repaired,
        status_tx,
    )
    .await;
    let pages = pages_before.saturating_add(run.pages);
    let items = timeline.items().await.len();
    let done = initial_fill_done(
        run.reached_start,
        items,
        INITIAL_TARGET,
        pages,
        INITIAL_FILL_PAGE_BUDGET,
    );
    let _ = status_tx.send(crate::matrix::cache_repair::fill_status(&run, items));
    Fill {
        pages,
        done,
        reached_start: run.reached_start,
        items,
    }
}

// A room whose events fold into other items (reactions) never reaches the item target, so the
// total page budget ends the fill. Scrolling up loads the rest.
fn initial_fill_done(
    reached_start: bool,
    items: usize,
    target_total: usize,
    pages_spent: u16,
    page_budget: u16,
) -> bool {
    reached_start || items >= target_total || pages_spent >= page_budget
}

#[cfg(test)]
mod tests {
    use super::{
        dispatch_of, initial_fill_done, release, Dispatch, INITIAL_FILL_PAGE_BUDGET, PAGE_BUDGET,
    };
    use crate::matrix::timeline::command::TimelineCommand;
    use matrix_sdk_ui::timeline::TimelineEventItemId;

    fn an_id() -> TimelineEventItemId {
        TimelineEventItemId::TransactionId(matrix_sdk::ruma::TransactionId::new())
    }

    // A hung request must not hold back a send or a diff.
    #[test]
    fn unordered_commands_run_concurrently() {
        assert_eq!(
            dispatch_of(&TimelineCommand::Typing(true)),
            Dispatch::ReplacesPrevious
        );
        for beside in [
            TimelineCommand::MarkRead {
                public: true,
                stamp: 1,
            },
            TimelineCommand::SendReadReceipt {
                public: false,
                stamp: 2,
            },
            TimelineCommand::Redact {
                id: an_id(),
                reason: None,
            },
            TimelineCommand::Pin("$e".to_owned()),
        ] {
            assert_eq!(dispatch_of(&beside), Dispatch::Concurrent, "{beside:?}");
        }
        for ordered in [
            TimelineCommand::Send("hi".to_owned()),
            TimelineCommand::Edit(an_id(), "x".to_owned()),
            TimelineCommand::ToggleReaction(an_id(), "👍".to_owned()),
        ] {
            assert_eq!(dispatch_of(&ordered), Dispatch::InOrder, "{ordered:?}");
        }
    }

    #[tokio::test]
    async fn close_lets_side_command_end() {
        let (go_tx, go_rx) = tokio::sync::oneshot::channel::<()>();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let mut side = tokio::task::JoinSet::new();
        side.spawn(async move {
            let _ = go_rx.await;
            let _ = done_tx.send(());
        });
        let typing = side.spawn(std::future::pending::<()>());
        release(side, [Some(typing.clone()), None]);
        let _ = go_tx.send(());
        assert!(done_rx.await.is_ok(), "command finished");
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(typing.is_finished(), "the typing notice stops");
    }

    // The initial fill ends on a full screen, at the start of the room, or after its page budget.
    // Otherwise it keeps going: the gap token often arrives only after the room opens.
    #[test]
    fn fill_ends_full_or_budget() {
        assert!(!initial_fill_done(false, 12, 50, 3, 9));
        // The screen is full, or there is no older history.
        assert!(initial_fill_done(false, 50, 50, 3, 9));
        assert!(initial_fill_done(true, 12, 50, 3, 9));
        assert!(initial_fill_done(false, 12, 50, 9, 9));
        assert!(initial_fill_done(false, 12, 50, 11, 9));
    }

    #[test]
    fn page_budget_below_fill_budget() {
        const { assert!(PAGE_BUDGET > 0 && PAGE_BUDGET < INITIAL_FILL_PAGE_BUDGET) }
    }
}
