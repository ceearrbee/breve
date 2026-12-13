//! The room list of one client, shared by every window's buddy list. One task reads the SDK
//! stream. A window that opens later gets the whole list first and needs no second stream.

use matrix_sdk::Room;
use matrix_sdk_ui::eyeball_im::{Vector, VectorDiff};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::RoomDiffReceiver;

pub(crate) struct RoomFeed {
    attach: UnboundedSender<UnboundedSender<Vec<VectorDiff<Room>>>>,
}

impl RoomFeed {
    pub(super) fn new() -> (
        Self,
        UnboundedReceiver<UnboundedSender<Vec<VectorDiff<Room>>>>,
    ) {
        let (attach, requests) = mpsc::unbounded_channel();
        (Self { attach }, requests)
    }

    #[cfg(test)]
    pub(crate) fn for_test() -> (
        Self,
        UnboundedReceiver<UnboundedSender<Vec<VectorDiff<Room>>>>,
    ) {
        Self::new()
    }

    pub(crate) fn attach(&self) -> RoomDiffReceiver {
        let (tx, rx) = mpsc::unbounded_channel();
        let _ = self.attach.send(tx);
        rx
    }
}

pub(super) struct Sink<T: Clone> {
    mirror: Vector<T>,
    tx: Option<UnboundedSender<Vec<VectorDiff<T>>>>,
}

impl<T: Clone> Default for Sink<T> {
    fn default() -> Self {
        Self {
            mirror: Vector::new(),
            tx: None,
        }
    }
}

impl<T: Clone> Sink<T> {
    pub(super) fn attach(&mut self, tx: UnboundedSender<Vec<VectorDiff<T>>>) {
        if !self.mirror.is_empty() {
            let _ = tx.send(vec![VectorDiff::Reset {
                values: self.mirror.clone(),
            }]);
        }
        self.tx = Some(tx);
    }

    /// Applies `diffs` to the copy and sends them on. A closed window doesn't stop the list.
    pub(super) fn push(&mut self, diffs: Vec<VectorDiff<T>>) {
        // A window gets only the diffs the copy took. Its list stays the copy's.
        let mut kept = Vec::with_capacity(diffs.len());
        for diff in diffs {
            if !fits(&diff, self.mirror.len()) {
                tracing::warn!("room list diff out of range for local copy");
                continue;
            }
            diff.clone().apply(&mut self.mirror);
            kept.push(diff);
        }
        let diffs = kept;
        if let Some(tx) = &self.tx {
            if tx.send(diffs).is_err() {
                self.tx = None;
            }
        }
    }
}

fn fits<T: Clone>(diff: &VectorDiff<T>, len: usize) -> bool {
    match diff {
        VectorDiff::Insert { index, .. } => *index <= len,
        VectorDiff::Set { index, .. } | VectorDiff::Remove { index } => *index < len,
        VectorDiff::Truncate { length } => *length <= len,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn append(values: &[i32]) -> Vec<VectorDiff<i32>> {
        vec![VectorDiff::Append {
            values: values.iter().copied().collect(),
        }]
    }

    fn drain(rx: &mut UnboundedReceiver<Vec<VectorDiff<i32>>>) -> Vector<i32> {
        let mut list = Vector::new();
        while let Ok(batch) = rx.try_recv() {
            for diff in batch {
                diff.apply(&mut list);
            }
        }
        list
    }

    #[test]
    fn late_window_gets_whole_list() {
        let mut sink = Sink::default();
        let (first, mut first_rx) = mpsc::unbounded_channel();
        sink.attach(first);
        sink.push(append(&[1, 2]));
        assert_eq!(drain(&mut first_rx), Vector::from(vec![1, 2]));

        drop(first_rx);
        sink.push(append(&[3]));
        sink.push(vec![VectorDiff::Remove { index: 0 }]);

        let (second, mut second_rx) = mpsc::unbounded_channel();
        sink.attach(second);
        sink.push(append(&[4]));
        assert_eq!(drain(&mut second_rx), Vector::from(vec![2, 3, 4]));
    }

    #[test]
    fn empty_list_sends_no_reset() {
        let mut sink = Sink::<i32>::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        sink.attach(tx);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn list_continues_without_window() {
        let mut sink = Sink::default();
        sink.push(append(&[1]));
        let (tx, mut rx) = mpsc::unbounded_channel();
        sink.attach(tx);
        assert_eq!(drain(&mut rx), Vector::from(vec![1]));
    }

    #[test]
    fn no_diff_out_of_range() {
        let mut sink = Sink::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        sink.attach(tx);
        sink.push(append(&[1]));
        sink.push(vec![
            VectorDiff::Remove { index: 5 },
            VectorDiff::Insert { index: 1, value: 2 },
        ]);
        let mut batches = Vec::new();
        while let Ok(batch) = rx.try_recv() {
            batches.push(batch);
        }
        assert_eq!(batches.last().map(Vec::len), Some(1), "bad diff dropped");
    }

    #[test]
    fn out_of_range_diff_skipped() {
        let mut sink = Sink::default();
        sink.push(append(&[1]));
        sink.push(vec![
            VectorDiff::Remove { index: 5 },
            VectorDiff::Set { index: 1, value: 9 },
            VectorDiff::Insert { index: 3, value: 9 },
            VectorDiff::Truncate { length: 4 },
        ]);
        sink.push(vec![VectorDiff::Insert { index: 1, value: 2 }]);
        let (tx, mut rx) = mpsc::unbounded_channel();
        sink.attach(tx);
        assert_eq!(drain(&mut rx), Vector::from(vec![1, 2]));
    }
}
