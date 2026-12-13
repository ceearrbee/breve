//! Left side of a message row. It is the avatar gutter in the rows and bubbles styles, IRC's fixed
//! column, or warm's time column, and warm puts the avatar beside the name.

use gtk::prelude::*;

use crate::appearance::{zoomed, ThemeMetrics};
use crate::settings::MessageStyle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GutterPlan {
    pub(crate) gutter: i32,
    pub(crate) avatar: i32,
    pub(crate) avatar_beside_name: bool,
}

pub(crate) fn gutter_plan(
    metrics: &ThemeMetrics,
    style: MessageStyle,
    direct: bool,
    zoom: f64,
) -> GutterPlan {
    let (avatar, gutter) = metrics.chat_gutter(direct);
    match style {
        // Width of "HH:MM nick", which grows with the text.
        MessageStyle::Irc => GutterPlan {
            gutter: zoomed(super::IRC_GUTTER, zoom),
            avatar: zoomed(avatar, zoom),
            avatar_beside_name: false,
        },
        MessageStyle::Warm => GutterPlan {
            gutter: zoomed(metrics.warm_time_column, zoom),
            avatar: zoomed(metrics.warm_avatar, zoom),
            avatar_beside_name: true,
        },
        MessageStyle::Rows | MessageStyle::Bubbles => GutterPlan {
            gutter: zoomed(gutter, zoom),
            avatar: zoomed(avatar, zoom),
            avatar_beside_name: false,
        },
    }
}

/// One slot in a direct message and three in a group. The last shows "+N" when more users read.
pub(crate) const fn receipt_slots(direct: bool) -> usize {
    if direct {
        1
    } else {
        3
    }
}

// Overlap in pixels, matching `.receipt-avatar` and `.receipt-overflow` in `composer.css`.
const RECEIPT_OVERLAP: i32 = 4;

pub(crate) fn receipt_column(avatar_size: i32, slots: usize, spacing: i32) -> i32 {
    let slots = i32::try_from(slots).unwrap_or(1).max(1);
    avatar_size + (slots - 1) * (avatar_size + spacing - RECEIPT_OVERLAP)
}

impl super::imp::ChatRow {
    /// A style change rebuilds the row factory (`ChatView::apply_message_style`), so the style read
    /// at setup is current.
    pub(super) fn resize_gutter(&self, direct: bool) {
        let plan = gutter_plan(
            &crate::appearance::metrics(),
            crate::settings::message_style(),
            direct,
            self.avatar_zoom.get(),
        );
        self.avatar_gutter.set_width_request(plan.gutter);
        self.place_avatar(plan.avatar_beside_name);
        self.avatar_slot.set_visible(plan.avatar_beside_name);
        self.avatar_slot.set_width_request(plan.avatar);
        let spacing = self.message_box.spacing();
        let slot = if plan.avatar_beside_name {
            plan.avatar + spacing
        } else {
            0
        };
        let column = plan.gutter + spacing + slot;
        for line in [
            self.gap_before_label.upcast_ref::<gtk::Widget>(),
            self.divider_label.upcast_ref(),
            self.state_button.upcast_ref(),
            self.tech_summary_button.upcast_ref(),
        ] {
            line.set_margin_start(column);
        }
        self.avatar.set_size(plan.avatar);
        // Keep the seen-by column's width whether or not anyone has read the event.
        let slots = receipt_slots(direct);
        self.receipts.slots.set(slots);
        let avatar_size = crate::appearance::zoomed(
            crate::appearance::metrics().avatar_receipt,
            self.avatar_zoom.get(),
        );
        self.receipts_box.set_width_request(receipt_column(
            avatar_size,
            slots,
            self.receipts_box.spacing(),
        ));
    }

    // Moves the one avatar widget, and its rings and click go with it.
    fn place_avatar(&self, beside_name: bool) {
        let avatar = self.avatar.get();
        let target = if beside_name {
            self.avatar_slot.get()
        } else {
            self.avatar_gutter.get()
        };
        if avatar.parent().as_ref() == Some(target.upcast_ref()) {
            return;
        }
        if let Some(holder) = avatar.parent().and_downcast::<gtk::Box>() {
            holder.remove(&avatar);
        }
        target.prepend(&avatar);
    }
}

#[cfg(test)]
mod tests {
    use super::{receipt_column, receipt_slots};

    #[test]
    fn seen_by_column_holds_slots() {
        assert_eq!(receipt_slots(true), 1);
        assert_eq!(receipt_slots(false), 3);
        assert_eq!(receipt_column(10, 3, 2), 10 + 2 * (10 + 2 - 4));
        assert_eq!(receipt_column(10, 1, 2), 10);
        assert_eq!(
            receipt_column(20, 3, 2),
            20 + 2 * (20 + 2 - 4),
            "a zoomed avatar"
        );
    }
}
