//! The buddy list has four stages: list beside the icon strip, names only, avatars only or nothing.
//! [`crate::domain::layout::snap_collapse`] picks a stage as the divider drags.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RosterView;
use crate::domain::layout::{Collapse, CollapseWidths};
use crate::support::widgets::SetClass;

const NAMES_ONLY: &str = "names-only";

const ICONS_ONLY: &str = "icons-only";

// Classes of a section name and of the box that pairs it with its count. Both are removed
// in the avatars column, which has no room for text.
const SECTION_CLASSES: [&str; 2] = ["roster-section", "roster-heading"];

// The measured minimum width if it lies between `below` and `above`, else `guess`. A
// measurement from another stage would put the headers out of order.
fn stands_between(measured: i32, below: i32, above: i32, guess: i32) -> i32 {
    if measured > below && measured < above {
        measured
    } else {
        guess
    }
}

/// Returns the `(icons, names)` minimum widths. An unmeasured stage sits between its
/// neighbors. Out-of-order minimum widths make the drag rule refuse every drag.
pub(super) fn narrow_min_widths(
    icon_strip: i32,
    list_min_width: i32,
    names_measured: i32,
    icons_measured: i32,
) -> (i32, i32) {
    let step = (list_min_width - icon_strip).max(3) / 3;
    let names_min_width = stands_between(
        names_measured,
        icon_strip,
        list_min_width,
        icon_strip + step * 2,
    );
    let icons_guess = icon_strip + ((names_min_width - icon_strip) / 2).max(1);
    let icons_min_width = stands_between(icons_measured, icon_strip, names_min_width, icons_guess);
    (icons_min_width, names_min_width)
}

impl RosterView {
    /// Without the control, the buddy list reappears and the saved setting stays.
    pub(crate) fn set_list_collapse_available(&self, available: bool) {
        self.imp().sidebar_toggle.set_visible(available);
        if !available {
            self.apply_collapse(Collapse::List);
        }
    }

    pub(crate) fn list_collapse_available(&self) -> bool {
        self.imp().sidebar_toggle.get_visible()
    }

    pub(crate) fn collapse(&self) -> Collapse {
        self.imp().collapse.get()
    }

    /// Persists `collapse` as the user's choice and applies the stage itself. `set_active`
    /// notifies only on a change.
    pub(crate) fn set_collapse(&self, collapse: Collapse) {
        let imp = self.imp();
        crate::settings::set_roster_collapse(collapse);
        // Also write the two older keys, for a build that reads only them.
        let (collapsed, hidden) = crate::domain::layout::settings_of_collapse(collapse);
        crate::settings::SIDEBAR_COLLAPSED.set(collapsed);
        crate::settings::ROSTER_HIDDEN.set(hidden);
        // The toggle has two states and can't show Away. Its handler is held off and neither
        // persists again nor applies a stage of its own.
        imp.suppress_collapse_persist.set(true);
        imp.sidebar_toggle.set_active(collapsed);
        imp.suppress_collapse_persist.set(false);
        self.apply_collapse(collapse);
    }

    /// Sets the stage for the narrow breakpoint without saving it. Does nothing while the collapse
    /// control is unavailable.
    pub(crate) fn set_collapse_transient(&self, collapse: Collapse) {
        let imp = self.imp();
        if !imp.sidebar_toggle.get_visible() {
            return;
        }
        imp.suppress_collapse_persist.set(true);
        imp.sidebar_toggle.set_active(collapse != Collapse::List);
        imp.suppress_collapse_persist.set(false);
        self.apply_collapse(collapse);
    }

    pub(crate) fn is_list_collapsed(&self) -> bool {
        self.collapse() != Collapse::List
    }

    /// Backs `win.toggle-sidebar`: switches between the list and the icon strip. From Away
    /// it goes to the full list. Does nothing without the control.
    pub(crate) fn toggle_list_collapse(&self) {
        let toggle = &self.imp().sidebar_toggle;
        if !toggle.get_visible() {
            return;
        }
        if self.collapse() == Collapse::Away {
            self.set_collapse(Collapse::List);
            return;
        }
        toggle.set_active(!toggle.is_active());
    }

    // Shows the widgets of `collapse` and notifies the window, which moves the `Gtk.Paned` divider.
    // When the list widens, the window shows the list after the divider glide
    // ([`Self::reveal_the_list`]). GTK warns about a visible column at icon strip width.
    fn apply_collapse(&self, collapse: Collapse) {
        let imp = self.imp();
        // Measure first. A hidden GTK widget measures nothing, and a minimum width of zero
        // stops the divider drag.
        self.measure_the_stages();
        let previous = imp.collapse.replace(collapse);
        let notify = || {
            if let Some(callback) = imp.on_collapse.borrow().as_ref() {
                callback(collapse);
                true
            } else {
                false
            }
        };
        let list = collapse.is_showing_list();
        let icon_strip = collapse != Collapse::Away;
        // The class is added before the measurement below. The minimum width reflects the rows
        // that the stage holds.
        self.restyle_rows(collapse);
        self.size_identity_avatar();
        // The pane must never hold a visible buddy list at icon strip width. To narrow,
        // hide first and then move the divider. To widen, move it first.
        if collapse.is_narrower_than(previous) {
            imp.roster_list.set_visible(list);
            imp.icon_strip_separator.set_visible(list);
            imp.icon_strip.set_visible(icon_strip);
            self.measure_the_stages();
            notify();
        } else {
            imp.icon_strip.set_visible(icon_strip);
            self.measure_the_stages();
            if !notify() {
                self.reveal_the_list();
            }
        }
        // A collapsed list keeps its actions on the icon strip. In the full list, the
        // identity header holds them.
        imp.icon_strip_actions
            .set_visible(collapse != Collapse::List);
    }

    /// The window calls this after the divider glide. Without a window,
    /// [`Self::apply_collapse`] calls it.
    pub(crate) fn reveal_the_list(&self) {
        let imp = self.imp();
        let list = self.collapse().is_showing_list();
        imp.roster_list.set_visible(list);
        imp.icon_strip_separator.set_visible(list);
        self.measure_the_stages();
    }

    // The class sets the spacing, and each row rebinds to drop the parts the stage does not
    // show.
    fn restyle_rows(&self, collapse: Collapse) {
        use super::liveliness::RowStage;

        let stage = match collapse {
            Collapse::Names => RowStage::Names,
            Collapse::IconStrip => RowStage::Icons,
            Collapse::List | Collapse::Away => RowStage::Rows,
        };
        if super::liveliness::stage() == stage {
            return;
        }
        super::liveliness::set_row_stage(stage);
        let imp = self.imp();
        for (class, wanted) in [
            (NAMES_ONLY, stage == RowStage::Names),
            (ICONS_ONLY, stage == RowStage::Icons),
        ] {
            imp.roster_list.set_class(class, wanted);
        }
        // A narrow column can't fit these headers. The icon strip holds their actions.
        // A hidden row of text still sets the column's width.
        let rows = stage == RowStage::Rows;
        imp.identity_card.set_visible(rows);
        imp.search_bar.set_visible(rows);
        imp.catch_up_revealer.set_visible(rows);
        imp.user_search_revealer.set_visible(rows);
        // The section names go, but the expanders stay. A section still collapses. The rows
        // keep their widgets and change their styling in place.
        imp.avatars_only.set(stage == RowStage::Icons);
        self.restyle(stage != RowStage::Icons);
    }

    // Walks every section and room row, and runs once per stage change.
    fn restyle(&self, named: bool) {
        fn walk(widget: &gtk::Widget, named: bool) {
            if let Some(row) = widget.downcast_ref::<super::row::RoomRow>() {
                row.restyle();
                return;
            }
            if let Some(row) = widget.downcast_ref::<super::grouped::GroupRow>() {
                row.restyle(!named);
            }
            if SECTION_CLASSES
                .iter()
                .any(|class| widget.has_css_class(class))
            {
                widget.set_visible(named);
                return;
            }
            let mut child = widget.first_child();
            while let Some(node) = child {
                child = node.next_sibling();
                walk(&node, named);
            }
        }
        walk(self.imp().roster_list.upcast_ref(), named);
    }

    pub(crate) fn connect_collapse(&self, callback: impl Fn(Collapse) + 'static) {
        self.imp().on_collapse.replace(Some(Box::new(callback)));
    }

    fn measure_the_stages(&self) {
        let imp = self.imp();
        if !imp.icon_strip.get_visible() {
            return;
        }
        let icon_strip = imp.icon_strip.measure(gtk::Orientation::Horizontal, -1).1;
        if icon_strip > 0 {
            imp.widths.icon_strip.set(icon_strip);
        }
        // Each minimum width is measured in its own stage only.
        if imp.roster_list.get_visible() {
            let column = imp.roster_list.measure(gtk::Orientation::Horizontal, -1).0;
            imp.widths.of(self.collapse()).set(icon_strip + column);
        }
    }

    /// An unmeasured minimum width is a guess until its stage is on screen.
    pub(crate) fn collapse_widths(&self) -> CollapseWidths {
        self.measure_the_stages();
        self.imp().widths.collapse_widths()
    }

    /// Called when the user picks an icon strip filter or a space.
    pub(super) fn expand_list_if_collapsed(&self) {
        if self.list_collapse_available() && self.is_list_collapsed() {
            self.set_collapse(Collapse::List);
        }
    }
}

pub(crate) fn toggle_label(collapsed: bool) -> &'static str {
    if collapsed {
        crate::support::i18n::N_("Expand list")
    } else {
        crate::support::i18n::N_("Collapse list")
    }
}

#[cfg(test)]
mod min_width_tests {
    #[test]
    fn toggle_names_what_press_does() {
        assert_eq!(super::toggle_label(true), "Expand list");
        assert_eq!(super::toggle_label(false), "Collapse list");
    }

    use super::narrow_min_widths;

    #[test]
    fn icons_stage_fits_names_column() {
        let (icons, names) = narrow_min_widths(60, 324, 148, 0);
        assert_eq!(names, 148);
        assert!(60 < icons && icons < names, "icons {icons} names {names}");
    }

    #[test]
    fn unmeasured_stages_stand_in_order() {
        let (icons, names) = narrow_min_widths(60, 324, 0, 0);
        assert!(60 < icons && icons < names && names < 324);
    }

    #[test]
    fn only_measure_between_neighbors_kept() {
        assert_eq!(narrow_min_widths(60, 324, 400, 0).1, 60 + 88 * 2);
        assert_eq!(narrow_min_widths(60, 324, 200, 90), (90, 200));
        let (icons, _) = narrow_min_widths(60, 324, 200, 250);
        assert!(icons < 200);
    }
}

#[cfg(test)]
mod tile_tests {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    // The @ filter is a filter tile: it shows with the full list too, beside All and Unread.
    #[test]
    fn mentions_tile_beside_filters() {
        skip_without_gtk!();
        let view = super::RosterView::default();
        let imp = view.imp();
        let tile = imp.mentions_filter_button.get();
        assert!(!tile.is_ancestor(&imp.icon_strip_actions.get()));
        assert_eq!(tile.parent(), imp.unread_button.parent());
    }
}
