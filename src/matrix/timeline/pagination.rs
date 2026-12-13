//! Back-paginates older history a page at a time, under a budget.

use matrix_sdk_ui::Timeline;

use super::PAGE_SIZE;

pub(crate) struct Paginated {
    pub(crate) reached_start: bool,
    /// Pages requested. A caller can bound a run across retries.
    pub(crate) pages: u16,
    /// The run stopped on a stale event cache. See [`crate::matrix::cache_repair`].
    pub(crate) stalled_on_cache: bool,
    /// The run stopped on an error; "nothing older" is not known.
    pub(crate) failed: bool,
}

/// Back-paginates until `target_total` items, the start, a page with no progress, or `page_budget`
/// pages. `paginate_backwards` can move only the skip window without adding an item. The loop
/// counts items. Reactions and edits add none. The budget caps a burst of `/messages` calls.
pub(crate) async fn paginate_to(
    timeline: &Timeline,
    target_total: usize,
    page_budget: u16,
) -> Paginated {
    let mut last_len = timeline.items().await.len();
    let mut pages = 0u16;
    let mut stalled_on_cache = false;
    let mut failed = false;
    while last_len < target_total {
        if pages >= page_budget {
            tracing::debug!(
                pages,
                items = last_len,
                target_total,
                "back-pagination hit page budget; rest loads on scroll"
            );
            break;
        }
        pages += 1;
        match timeline.paginate_backwards(PAGE_SIZE).await {
            Ok(true) => {
                return Paginated {
                    reached_start: true,
                    pages,
                    stalled_on_cache: false,
                    failed: false,
                }
            }
            Ok(false) => {
                let len = timeline.items().await.len();
                if len == last_len {
                    // No progress means the cache is empty or has no token.
                    break;
                }
                last_len = len;
            }
            Err(error) => {
                stalled_on_cache = crate::matrix::cache_repair::is_stale_cache(&error);
                failed = true;
                tracing::debug!(%error, stalled_on_cache, "back-pagination failed");
                break;
            }
        }
    }
    Paginated {
        reached_start: false,
        pages,
        stalled_on_cache,
        failed,
    }
}
