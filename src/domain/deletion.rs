//! Joins runs of deleted rows with one sender and one deleter into a single row, for the archive
//! and the export. A run never crosses a local day.

use std::collections::HashMap;

/// Who deleted an event, and when, from `unsigned.redacted_because`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Redaction {
    pub(crate) by: String,
    pub(crate) at_ms: u64,
}

/// Fields of a deleted row that grouping uses, copied from the row so grouping borrows nothing.
#[derive(Clone, Debug)]
pub(crate) struct Deleted {
    pub(crate) id: String,
    pub(crate) sender: String,
    pub(crate) redaction: Redaction,
    pub(crate) day: String,
    /// The event this deleted edit replaces (`m.replace`). Usually `None`. A redaction removes
    /// `m.relates_to` in every stable room version.
    pub(crate) edit_of: Option<String>,
    /// Whether the row is a deleted `m.room.encrypted` event. A deleted reaction looks the
    /// same. Such a row joins only through [`Self::edit_of`]. It never joins as a
    /// neighbor, and it ends the run.
    pub(crate) encrypted: bool,
}

/// Maximum time between the redactions of neighboring rows in a group.
pub(crate) const GAP_MS: u64 = 60_000;

impl Deleted {
    // Whether `next` joins the run that ends with this row: same sender, same deleter, same
    // local day, and a redaction within [`GAP_MS`].
    fn takes(&self, next: &Self) -> bool {
        self.sender == next.sender
            && self.day == next.day
            && self.redaction.by == next.redaction.by
            && self.redaction.at_ms.abs_diff(next.redaction.at_ms) <= GAP_MS
    }
}

/// Joins each run of deleted rows that have one sender, one deleter and one local day. Each
/// redaction must be within [`GAP_MS`] of the one before it, and the rows must be adjacent
/// in `rows`. `deleted` returns `None` for a row that isn't a deleted message or names no
/// redaction. Such a row never joins and ends the run.
///
/// One exception: a deleted edit that names its message joins that message's group, even
/// with other rows in between, if the message [`Deleted::takes`] it. Edits come after other
/// messages in the timeline. Such an edit leaves no row, and the run before it stays as it
/// was. A [`Deleted::encrypted`] row joins only this way. Otherwise it stands alone and ends
/// the run.
///
/// Returns the first row of each run with the number of rows it stands for (1 for a row
/// alone). The order of `rows` stays the same.
pub(crate) fn group_deleted<T>(
    rows: Vec<T>,
    deleted: impl Fn(&T) -> Option<Deleted>,
) -> Vec<(T, usize)> {
    let mut grouped: Vec<(T, usize)> = Vec::with_capacity(rows.len());
    // Keyed by event ID, holding the group index and the row.
    let mut members: HashMap<String, (usize, Deleted)> = HashMap::new();
    let mut last: Option<Deleted> = None;
    for row in rows {
        let stamp = deleted(&row);
        let joins = matches!(
            (&last, &stamp),
            (Some(open), Some(next)) if !next.encrypted && open.takes(next)
        );
        let over = stamp.as_ref().filter(|_| !joins);
        if let Some(group) = over.and_then(|edit| edit_group(&members, edit)) {
            grouped[group].1 += 1;
            if let Some(edit) = stamp {
                members.insert(edit.id.clone(), (group, edit));
            }
            continue;
        }
        if !joins {
            grouped.push((row, 1));
        } else if let Some((_, count)) = grouped.last_mut() {
            *count += 1;
        }
        if let Some(stamp) = &stamp {
            members.insert(stamp.id.clone(), (grouped.len() - 1, stamp.clone()));
        }
        last = stamp.filter(|stamp| !stamp.encrypted);
    }
    grouped
}

// The group of the message the deleted edit `edit` replaces, if that message is a deleted
// row of the same deletion.
fn edit_group(members: &HashMap<String, (usize, Deleted)>, edit: &Deleted) -> Option<usize> {
    let (group, message) = members.get(edit.edit_of.as_deref()?)?;
    message.takes(edit).then_some(*group)
}

#[cfg(test)]
mod tests {
    use super::*;

    // A row with a redaction names a deleted event, and its label is its event ID.
    struct Row {
        label: &'static str,
        sender: &'static str,
        redaction: Option<Redaction>,
        day: &'static str,
        edit_of: Option<&'static str>,
        encrypted: bool,
    }

    fn gone(label: &'static str, sender: &'static str, by: &'static str, at_ms: u64) -> Row {
        Row {
            label,
            sender,
            redaction: Some(Redaction {
                by: by.to_owned(),
                at_ms,
            }),
            day: "2026-03-04",
            edit_of: None,
            encrypted: false,
        }
    }

    fn edit(target: &'static str, row: Row) -> Row {
        Row {
            edit_of: Some(target),
            ..row
        }
    }

    // A row of [`gone`] that is a deleted `m.room.encrypted`.
    fn sealed(row: Row) -> Row {
        Row {
            encrypted: true,
            ..row
        }
    }

    fn on(day: &'static str, row: Row) -> Row {
        Row { day, ..row }
    }

    // A row nobody deleted, or one that names no redaction.
    fn live(label: &'static str) -> Row {
        Row {
            label,
            sender: "@alice",
            redaction: None,
            day: "2026-03-04",
            edit_of: None,
            encrypted: false,
        }
    }

    fn grouped(rows: Vec<Row>) -> Vec<(&'static str, usize)> {
        group_deleted(rows, |row| {
            Some(Deleted {
                id: row.label.to_owned(),
                sender: row.sender.to_owned(),
                redaction: row.redaction.clone()?,
                day: row.day.to_owned(),
                edit_of: row.edit_of.map(ToOwned::to_owned),
                encrypted: row.encrypted,
            })
        })
        .into_iter()
        .map(|(row, count)| (row.label, count))
        .collect()
    }

    #[test]
    fn empty_input_gives_no_groups() {
        assert!(grouped(Vec::new()).is_empty());
    }

    #[test]
    fn lone_deleted_row_is_group() {
        assert_eq!(grouped(vec![gone("a", "@alice", "@mod", 0)]), [("a", 1)]);
    }

    #[test]
    fn same_sender_deleter_rows_join() {
        let rows = vec![
            gone("message", "@alice", "@mod", 1_000),
            gone("edit 1", "@alice", "@mod", 1_001),
            gone("edit 2", "@alice", "@mod", 1_002),
        ];
        assert_eq!(grouped(rows), [("message", 3)], "the first row stands");
    }

    #[test]
    fn different_deleter_splits_run() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            gone("b", "@alice", "@other", 1_001),
            gone("c", "@alice", "@other", 1_002),
        ];
        assert_eq!(grouped(rows), [("a", 1), ("b", 2)]);
    }

    #[test]
    fn self_deleted_rows_join() {
        let rows = vec![
            gone("a", "@alice", "@alice", 1_000),
            gone("b", "@alice", "@alice", 1_500),
        ];
        assert_eq!(grouped(rows), [("a", 2)]);
    }

    #[test]
    fn different_sender_splits_run() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            gone("b", "@bob", "@mod", 1_001),
            gone("c", "@bob", "@mod", 1_002),
        ];
        assert_eq!(grouped(rows), [("a", 1), ("b", 2)]);
    }

    #[test]
    fn redaction_gap_is_one_minute() {
        let at = |gap: u64| {
            grouped(vec![
                gone("a", "@alice", "@mod", 10_000),
                gone("b", "@alice", "@mod", 10_000 + gap),
            ])
        };
        assert_eq!(at(60_000), [("a", 2)]);
        assert_eq!(at(61_000), [("a", 1), ("b", 1)]);
    }

    #[test]
    fn slow_purge_forms_one_group() {
        let rows = (0..5)
            .map(|step| gone("row", "@alice", "@mod", step * 50_000))
            .collect();
        assert_eq!(grouped(rows), [("row", 5)]);
    }

    // A purge can run newest to oldest, which makes redaction time go down.
    #[test]
    fn gap_ignores_direction() {
        let rows = vec![
            gone("a", "@alice", "@mod", 100_000),
            gone("b", "@alice", "@mod", 60_000),
            gone("c", "@alice", "@mod", 0),
        ];
        assert_eq!(grouped(rows), [("a", 3)]);
    }

    #[test]
    fn run_never_crosses_local_day() {
        let rows = vec![
            gone("late", "@alice", "@mod", 1_000),
            gone("later", "@alice", "@mod", 1_001),
            on("2026-03-05", gone("next day", "@alice", "@mod", 1_002)),
            on("2026-03-05", gone("next day too", "@alice", "@mod", 1_003)),
        ];
        assert_eq!(grouped(rows), [("late", 2), ("next day", 2)]);
    }

    #[test]
    fn other_day_row_ends_run() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            on("2026-03-05", gone("b", "@alice", "@mod", 1_001)),
            gone("c", "@alice", "@mod", 1_002),
        ];
        assert_eq!(grouped(rows), [("a", 1), ("b", 1), ("c", 1)]);
    }

    #[test]
    fn live_row_splits_deleted_rows() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            gone("b", "@alice", "@mod", 1_001),
            live("between"),
            gone("c", "@alice", "@mod", 1_002),
            gone("d", "@alice", "@mod", 1_003),
        ];
        assert_eq!(grouped(rows), [("a", 2), ("between", 1), ("c", 2)]);
    }

    #[test]
    fn unredacted_row_never_joins() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            live("unnamed"),
            live("unnamed too"),
            gone("b", "@alice", "@mod", 1_001),
        ];
        assert_eq!(
            grouped(rows),
            [("a", 1), ("unnamed", 1), ("unnamed too", 1), ("b", 1)]
        );
    }

    #[test]
    fn grouping_preserves_row_order() {
        let rows = vec![
            live("one"),
            gone("two", "@alice", "@mod", 1_000),
            gone("three", "@alice", "@mod", 1_001),
            live("four"),
            gone("five", "@bob", "@mod", 1_002),
        ];
        assert_eq!(
            grouped(rows),
            [("one", 1), ("two", 2), ("four", 1), ("five", 1)]
        );
    }

    // Edits come after other messages in the timeline. A purge deletes them with their
    // message. They join their message's row even with other rows in between.
    #[test]
    fn edits_join_message_over_rows() {
        let rows = vec![
            gone("message", "@alice", "@mod", 1_000),
            live("other"),
            edit("message", gone("edit 1", "@alice", "@mod", 1_001)),
            live("more"),
            edit("message", gone("edit 2", "@alice", "@mod", 1_002)),
        ];
        assert_eq!(grouped(rows), [("message", 3), ("other", 1), ("more", 1)]);
    }

    #[test]
    fn edit_joins_message_inside_run() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            gone("b", "@alice", "@mod", 1_001),
            live("other"),
            edit("b", gone("edit of b", "@alice", "@mod", 1_002)),
        ];
        assert_eq!(grouped(rows), [("a", 3), ("other", 1)]);
    }

    #[test]
    fn unrelated_message_splits_purge_rows() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            live("other"),
            gone("b", "@alice", "@mod", 1_001),
        ];
        assert_eq!(grouped(rows), [("a", 1), ("other", 1), ("b", 1)]);
    }

    #[test]
    fn edit_outside_run_no_join() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            live("other"),
            edit("elsewhere", gone("edit", "@alice", "@mod", 1_001)),
        ];
        assert_eq!(grouped(rows), [("a", 1), ("other", 1), ("edit", 1)]);
    }

    // An edit of a message from another deletion stays apart. Another user deleted it, or it
    // was deleted more than [`GAP_MS`] after the message.
    #[test]
    fn other_deletion_edit_no_join() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            live("other"),
            edit("a", gone("by other", "@alice", "@other", 1_001)),
            edit("a", gone("late", "@alice", "@mod", 100_000)),
        ];
        assert_eq!(
            grouped(rows),
            [("a", 1), ("other", 1), ("by other", 1), ("late", 1)]
        );
    }

    #[test]
    fn row_after_edit_starts_new_group() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            live("other"),
            edit("a", gone("edit", "@alice", "@mod", 1_001)),
            gone("b", "@alice", "@mod", 1_002),
        ];
        assert_eq!(grouped(rows), [("a", 2), ("other", 1), ("b", 1)]);
    }

    #[test]
    fn deleted_encrypted_edit_joins_message() {
        let rows = vec![
            sealed(gone("message", "@alice", "@mod", 1_000)),
            sealed(edit("message", gone("edit 1", "@alice", "@mod", 1_001))),
            live("other"),
            sealed(edit("message", gone("edit 2", "@alice", "@mod", 1_002))),
        ];
        assert_eq!(grouped(rows), [("message", 3), ("other", 1)]);
    }

    // A deleted encrypted row naming no message can be a deleted reaction, so it stays alone
    // and ends the run.
    #[test]
    fn encrypted_row_alone_ends_run() {
        let rows = vec![
            gone("a", "@alice", "@mod", 1_000),
            sealed(gone("sealed", "@alice", "@mod", 1_001)),
            gone("b", "@alice", "@mod", 1_002),
            sealed(gone("sealed too", "@alice", "@mod", 1_003)),
        ];
        assert_eq!(
            grouped(rows),
            [("a", 1), ("sealed", 1), ("b", 1), ("sealed too", 1)]
        );
    }

    // A deleted encrypted reaction (`m.annotation`) gives no `edit_of`. It doesn't join
    // the message it annotates.
    #[test]
    fn deleted_encrypted_annotation_not_merged() {
        let rows = vec![
            gone("message", "@alice", "@mod", 1_000),
            sealed(gone("reaction", "@alice", "@mod", 1_001)),
        ];
        assert_eq!(grouped(rows), [("message", 1), ("reaction", 1)]);
    }

    #[test]
    fn encrypted_edit_other_deletion_alone() {
        let rows = vec![
            gone("message", "@alice", "@mod", 1_000),
            sealed(edit("message", gone("late", "@alice", "@mod", 100_000))),
        ];
        assert_eq!(grouped(rows), [("message", 1), ("late", 1)]);
    }
}
