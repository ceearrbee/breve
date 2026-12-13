//! What changed in a `Set` diff that points a [`TimelineItemObject`] at a new item, split into
//! content, receipts and reactions so a bound row refreshes only what changed.

use gtk::subclass::prelude::ObjectSubclassIsExt;

use super::{ItemKind, TimelineItemObject};

#[derive(Debug, Clone)]
pub(crate) struct Facets {
    /// Hash of the rendered content (see `RowContent`).
    pub content: u64,
    /// What the list filter keys off (`crate::models::row_visible`).
    pub kind: ItemKind,
    pub receipts: Vec<String>,
    pub reactions: Vec<(String, Vec<String>)>,
    /// Image source. The remote echo of a sent image changes only this. The row must refetch.
    pub media: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ChangeMask(u8);

impl ChangeMask {
    const CONTENT: u8 = 1 << 0;
    const RECEIPTS: u8 = 1 << 1;
    const REACTIONS: u8 = 1 << 2;
    // The item may have entered or left the filtered view. The filter and grouping passes re-run.
    const VISIBILITY: u8 = 1 << 3;

    fn set(&mut self, bit: u8, changed: bool) {
        if changed {
            self.0 |= bit;
        }
    }

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    pub(crate) fn content(self) -> bool {
        self.has(Self::CONTENT)
    }

    pub(crate) fn receipts(self) -> bool {
        self.has(Self::RECEIPTS)
    }

    pub(crate) fn reactions(self) -> bool {
        self.has(Self::REACTIONS)
    }

    pub(crate) fn visibility(self) -> bool {
        self.has(Self::VISIBILITY)
    }

    pub(crate) fn merge(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// An annotation doesn't change `kind`, `sender_id` or `timestamp_ms`. It isn't structural.
    pub(crate) fn structural(self) -> bool {
        self.content() || self.visibility()
    }
}

/// What one diff batch did to the timeline. The view uses it to skip O(n) work.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BatchShape {
    pub pure_append: bool,
    /// Any diff but an in-place `Set`.
    pub structural: bool,
    pub mask: ChangeMask,
}

impl BatchShape {
    /// Forces a full filter and grouping pass, for when the view's rules change.
    pub(crate) fn full() -> Self {
        Self {
            pure_append: false,
            structural: true,
            mask: ChangeMask::default(),
        }
    }
}

impl Facets {
    pub(crate) fn of(item: &TimelineItemObject) -> Self {
        Self {
            content: item.imp().content_hash.get(),
            kind: item.kind(),
            receipts: item.read_receipts(),
            reactions: item.reactions(),
            media: item.current_media_key(),
        }
    }
}

pub(crate) fn changed_facets(before: &Facets, after: &Facets) -> ChangeMask {
    let mut mask = ChangeMask::default();
    mask.set(
        ChangeMask::CONTENT,
        before.content != after.content || before.media != after.media,
    );
    mask.set(ChangeMask::RECEIPTS, before.receipts != after.receipts);
    mask.set(ChangeMask::REACTIONS, before.reactions != after.reactions);
    mask.set(ChangeMask::VISIBILITY, before.kind != after.kind);
    mask
}

#[cfg(test)]
mod tests {
    use super::{changed_facets, ChangeMask, Facets, ItemKind};

    const CONTENT: u64 = 1;

    fn facets(content: u64, receipts: &[&str], reactions: &[(&str, &[&str])]) -> Facets {
        Facets {
            content,
            kind: ItemKind::Message,
            receipts: receipts.iter().map(ToString::to_string).collect(),
            reactions: reactions
                .iter()
                .map(|(emoji, by)| {
                    (
                        (*emoji).to_string(),
                        by.iter().map(ToString::to_string).collect(),
                    )
                })
                .collect(),
            media: None,
        }
    }

    #[test]
    fn unchanged_item_reports_nothing() {
        let before = facets(
            CONTENT,
            &["@bob:example.org"],
            &[("👍", &["@bob:example.org"])],
        );
        let after = before.clone();
        assert_eq!(changed_facets(&before, &after), ChangeMask::default());
    }

    #[test]
    fn receipt_change_touches_only_receipts() {
        let before = facets(CONTENT, &[], &[]);
        let after = facets(CONTENT, &["@bob:example.org"], &[]);
        let mask = changed_facets(&before, &after);
        assert!(mask.receipts());
        assert!(!mask.content(), "receipt re-rendered body");
        assert!(!mask.reactions());
        assert!(!mask.visibility());
        assert!(!mask.structural(), "receipt re-ran grouping");
    }

    #[test]
    fn reaction_is_its_own_facet() {
        let before = facets(CONTENT, &[], &[("👍", &["@bob:example.org"])]);
        let after = facets(
            CONTENT,
            &[],
            &[("👍", &["@bob:example.org", "@carol:example.org"])],
        );
        let mask = changed_facets(&before, &after);
        assert!(mask.reactions());
        assert!(!mask.content());
        assert!(!mask.receipts());
        assert!(!mask.structural());
    }

    #[test]
    fn edit_changes_content_not_visibility() {
        let mask = changed_facets(&facets(CONTENT, &[], &[]), &facets(2, &[], &[]));
        assert!(mask.content());
        assert!(mask.structural());
        assert!(!mask.visibility(), "visibility unchanged");
    }

    #[test]
    fn kind_change_is_visibility_change() {
        let mut redacted = facets(2, &[], &[]);
        redacted.kind = ItemKind::Technical;
        let mask = changed_facets(&facets(CONTENT, &[], &[]), &redacted);
        assert!(mask.visibility(), "filter keys off kind");
        assert!(mask.content());
    }

    #[test]
    fn merged_batch_has_every_facet() {
        let receipt = changed_facets(
            &facets(CONTENT, &[], &[]),
            &facets(CONTENT, &["@bob:example.org"], &[]),
        );
        let content = changed_facets(&facets(CONTENT, &[], &[]), &facets(2, &[], &[]));

        let batch = receipt.merge(content);
        assert!(batch.receipts());
        assert!(batch.content());
        assert!(batch.structural());
    }
}
