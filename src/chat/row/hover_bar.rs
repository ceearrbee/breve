//! Hover bar over the top edge of its message, left of the seen-by column. It covers no image, text
//! or avatar. At the top of the view it moves into its row, as the view clips above.

use adw::subclass::prelude::*;
use gtk::gdk;
use gtk::prelude::*;

use super::ChatRow;
use crate::chat::actions_visible;
use crate::support::widgets::SetClass;

const OVERLAP: i32 = 6;
const GAP: i32 = 4;

/// Top of the bar. It sits over the message top edge, or inside the row when that edge is above the
/// view. `row_in_view` is the row's top in view coordinates.
pub(crate) fn bar_y(message_top: i32, bar_height: i32, row_in_view: i32) -> i32 {
    let above = message_top - bar_height + OVERLAP;
    if row_in_view + above < 0 {
        message_top + 2
    } else {
        above
    }
}

#[expect(clippy::cast_possible_truncation)]
fn pixels(value: f32) -> i32 {
    value.round() as i32
}

pub(crate) fn bar_x(row_width: i32, bar_width: i32, column: i32) -> i32 {
    (row_width - column - GAP - bar_width).max(0)
}

impl super::imp::ChatRow {
    pub(super) fn setup_hover_bar(&self, obj: &ChatRow) {
        self.row_overlay.connect_get_child_position(glib::clone!(
            #[weak]
            obj,
            #[upgrade_or]
            None,
            move |overlay, child| {
                let bar = obj.built_action_bar()?;
                (child == bar.bar.upcast_ref::<gtk::Widget>())
                    .then(|| obj.bar_rectangle(overlay, &bar.bar))
            }
        ));
    }
}

impl ChatRow {
    /// `widget` is the row or its list item. Removes the controller from the previous widget.
    pub(super) fn watch_focus_on(&self, widget: &gtk::Widget) {
        let old = self.imp().focus_watch.take();
        if let Some(old) = old {
            if old.widget().as_ref() == Some(widget) {
                self.imp().focus_watch.replace(Some(old));
                return;
            }
            if let Some(holder) = old.widget() {
                holder.remove_controller(&old);
            }
        }
        let focus = gtk::EventControllerFocus::new();
        focus.connect_contains_focus_notify(weak!(self as row, move |focus| row
            .set_focused(focus.contains_focus())));
        widget.add_controller(focus.clone());
        self.imp().focus_watch.replace(Some(focus));
    }

    /// `.focused` reveals the time of a continuation, like hover.
    pub(super) fn set_focused(&self, focused: bool) {
        self.imp().focused.set(focused);
        self.set_class("focused", focused);
        self.update_actions();
    }

    /// The bar stays in the tree; `.revealed` drives the CSS fade, and `can-target` stops a hidden
    /// bar from taking clicks. A shown bar follows scrolling.
    pub(crate) fn update_actions(&self) {
        let imp = self.imp();
        let open = self
            .built_action_bar()
            .is_some_and(|bar| bar.react.is_active() || bar.menu.is_active());
        let shown =
            self.offers().any() && actions_visible(imp.hovered.get() || imp.focused.get(), open);
        if shown {
            let bar = &self.action_bar().bar;
            bar.add_css_class("revealed");
            bar.set_can_target(true);
            imp.row_overlay.queue_allocate();
            self.follow_scroll();
        } else if let Some(bar) = self.built_action_bar() {
            bar.bar.remove_css_class("revealed");
            bar.bar.set_can_target(false);
            self.unfollow_scroll();
        }
    }

    fn bar_rectangle(&self, overlay: &gtk::Overlay, bar: &gtk::Box) -> gdk::Rectangle {
        let imp = self.imp();
        let (_, natural) = bar.preferred_size();
        let message_top = imp
            .message_box
            .compute_point(overlay, &gtk::graphene::Point::new(0.0, 0.0))
            .map_or(0.0, |point| point.y());
        let row_in_view = self
            .ancestor(gtk::ListView::static_type())
            .and_then(|view| overlay.compute_point(&view, &gtk::graphene::Point::new(0.0, 0.0)))
            .map_or(i32::MAX / 2, |point| pixels(point.y()));
        let receipts = &imp.receipts_box;
        let column = receipts.width_request().max(receipts.width()) + receipts.margin_end();
        gdk::Rectangle::new(
            bar_x(overlay.width(), natural.width(), column),
            bar_y(pixels(message_top), natural.height(), row_in_view),
            natural.width(),
            natural.height(),
        )
    }

    // Repositions the bar on each scroll while shown. A scroll doesn't lay out the row, and the
    // top of the view can reach the bar.
    fn follow_scroll(&self) {
        if self.imp().bar_scroll_watch.borrow().is_some() {
            return;
        }
        let Some(adjustment) = self
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .map(|scroller| scroller.vadjustment())
        else {
            return;
        };
        let handler = adjustment.connect_value_changed(weak!(self as row, move |_| row
            .imp()
            .row_overlay
            .queue_allocate()));
        self.imp()
            .bar_scroll_watch
            .replace(Some((adjustment.downgrade(), handler)));
    }

    pub(in crate::chat::row) fn unfollow_scroll(&self) {
        if let Some((adjustment, handler)) = self.imp().bar_scroll_watch.take() {
            if let Some(adjustment) = adjustment.upgrade() {
                adjustment.disconnect(handler);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{bar_x, bar_y};

    #[test]
    fn hover_bar_rides_top_edge() {
        assert_eq!(bar_y(4, 32, 300), 4 - 32 + 6);
    }

    #[test]
    fn hover_bar_steps_in_top() {
        assert_eq!(bar_y(4, 32, 0), 6, "first row");
        assert_eq!(bar_y(4, 32, 10), 6, "row cut by view");
        assert_eq!(bar_y(4, 32, 22), -22, "row with room above");
    }

    #[test]
    fn hover_bar_before_seen_by() {
        assert_eq!(bar_x(600, 180, 58), 600 - 58 - 4 - 180);
        assert_eq!(bar_x(150, 180, 58), 0, "clamped to edge");
    }
}
