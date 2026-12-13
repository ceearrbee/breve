//! Joins SDK diff batches before the list model sees them. The SDK replaces a local echo as
//! `Remove` + `PushBack`, which makes `GtkListView` anchor on the shorter list and jump a row.

use matrix_sdk_ui::eyeball_im::VectorDiff;

fn apply_len<T>(diff: &VectorDiff<T>, len: usize) -> usize {
    match diff {
        VectorDiff::Append { values } => len + values.len(),
        VectorDiff::Clear => 0,
        VectorDiff::PushFront { .. } | VectorDiff::PushBack { .. } | VectorDiff::Insert { .. } => {
            len + 1
        }
        VectorDiff::PopFront | VectorDiff::PopBack | VectorDiff::Remove { .. } => {
            len.saturating_sub(1)
        }
        VectorDiff::Set { .. } => len,
        VectorDiff::Truncate { length } => *length,
        VectorDiff::Reset { values } => values.len(),
    }
}

/// Merges a `Remove` followed by a `PushBack` or `Insert` at the same index into one `Set`.
pub(crate) fn minimize_diffs<T>(diffs: Vec<VectorDiff<T>>, len: usize) -> Vec<VectorDiff<T>> {
    let mut len = len;
    let mut out = Vec::with_capacity(diffs.len());
    let mut rest = diffs.into_iter().peekable();

    while let Some(diff) = rest.next() {
        // Only a removal starts a pair. The next diff must put an item at the same index.
        let VectorDiff::Remove { index } = &diff else {
            len = apply_len(&diff, len);
            out.push(diff);
            continue;
        };
        let index = *index;
        let follows_same_index = match rest.peek() {
            // Removing the last item, then appending, hits the same index.
            Some(VectorDiff::PushBack { .. }) => index + 1 == len,
            Some(VectorDiff::Insert { index: at, .. }) => *at == index,
            _ => false,
        };
        if !follows_same_index {
            len = apply_len(&diff, len);
            out.push(diff);
            continue;
        }
        // `peek` already established which variant this is.
        let Some(VectorDiff::PushBack { value } | VectorDiff::Insert { value, .. }) = rest.next()
        else {
            unreachable!("peeked a PushBack or Insert")
        };
        out.push(VectorDiff::Set { index, value });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::minimize_diffs;
    use matrix_sdk_ui::eyeball_im::VectorDiff;

    #[test]
    fn remove_push_back_becomes_set() {
        let diffs = vec![
            VectorDiff::Remove { index: 4 },
            VectorDiff::PushBack { value: 99_u8 },
        ];
        let out = minimize_diffs(diffs, 5);
        assert_eq!(out.len(), 1);
        assert!(matches!(
            out[0],
            VectorDiff::Set {
                index: 4,
                value: 99
            }
        ));
    }

    #[test]
    fn remove_insert_becomes_set() {
        let diffs = vec![
            VectorDiff::Remove { index: 2 },
            VectorDiff::Insert {
                index: 2,
                value: 7_u8,
            },
        ];
        let out = minimize_diffs(diffs, 5);
        assert_eq!(out.len(), 1);
        assert!(matches!(out[0], VectorDiff::Set { index: 2, value: 7 }));
    }

    #[test]
    fn ordinary_removal_is_left_alone() {
        let out = minimize_diffs::<u8>(vec![VectorDiff::Remove { index: 4 }], 5);
        assert_eq!(out.len(), 1);
        assert!(matches!(out[0], VectorDiff::Remove { index: 4 }));

        let out = minimize_diffs(
            vec![
                VectorDiff::Remove { index: 1 },
                VectorDiff::PushBack { value: 5_u8 },
            ],
            5,
        );
        assert_eq!(out.len(), 2, "not the tail, so not a replacement");
    }

    #[test]
    fn unrelated_batches_pass_through_unchanged() {
        let out = minimize_diffs(
            vec![
                VectorDiff::PushBack { value: 1_u8 },
                VectorDiff::Set {
                    index: 0,
                    value: 2_u8,
                },
            ],
            3,
        );
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn tail_check_uses_running_length() {
        // PushBack grows the length from 2 to 3. Remove{2} removes the tail and
        // the following PushBack replaces it.
        let out = minimize_diffs(
            vec![
                VectorDiff::PushBack { value: 1_u8 },
                VectorDiff::Remove { index: 2 },
                VectorDiff::PushBack { value: 2_u8 },
            ],
            2,
        );
        assert_eq!(out.len(), 2);
        assert!(matches!(out[0], VectorDiff::PushBack { value: 1 }));
        assert!(matches!(out[1], VectorDiff::Set { index: 2, value: 2 }));
    }
}
