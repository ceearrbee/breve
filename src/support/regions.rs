//! F6 and Shift+F6 cycle focus between widgets with the [`REGION`] style class (buddy list,
//! conversation header, timeline, composer), in widget-tree order. Hidden ones are skipped.

use gtk::prelude::*;

pub(crate) const REGION: &str = "focus-region";

fn next_index(count: usize, current: Option<usize>, back: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match (current, back) {
        (None, false) => 0,
        (None, true) => count - 1,
        (Some(at), false) => (at + 1) % count,
        (Some(at), true) => (at + count - 1) % count,
    })
}

pub(crate) fn cycle(window: &gtk::Window, back: bool) {
    let mut regions = Vec::new();
    collect(window.upcast_ref(), &mut regions);
    let focus = gtk::prelude::GtkWindowExt::focus(window);
    // The last match is the innermost part that holds focus.
    let current = focus.and_then(|focus| {
        regions
            .iter()
            .rposition(|region| focus == *region || focus.is_ancestor(region))
    });
    if let Some(index) = next_index(regions.len(), current, back) {
        enter(&regions[index]);
    }
}

fn collect(widget: &gtk::Widget, regions: &mut Vec<gtk::Widget>) {
    if !widget.is_drawable() {
        return;
    }
    if widget.has_css_class(REGION) {
        regions.push(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        collect(&current, regions);
        child = current.next_sibling();
    }
}

fn enter(region: &gtk::Widget) {
    if !region.grab_focus() {
        region.child_focus(gtk::DirectionType::TabForward);
    }
}

#[cfg(test)]
mod tests {
    use super::next_index;

    #[test]
    fn forward_goes_round_parts() {
        assert_eq!(next_index(3, Some(0), false), Some(1));
        assert_eq!(next_index(3, Some(2), false), Some(0));
    }

    #[test]
    fn back_goes_round_reverse() {
        assert_eq!(next_index(3, Some(0), true), Some(2));
        assert_eq!(next_index(3, Some(2), true), Some(1));
    }

    #[test]
    fn no_focus_picks_first_last() {
        assert_eq!(next_index(4, None, false), Some(0));
        assert_eq!(next_index(4, None, true), Some(3));
    }

    #[test]
    fn single_region_cycles_to_itself() {
        assert_eq!(next_index(1, Some(0), false), Some(0));
        assert_eq!(next_index(1, Some(0), true), Some(0));
        assert_eq!(next_index(0, None, false), None);
    }
}
