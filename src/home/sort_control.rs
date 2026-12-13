//! Sort control of the catch-up page: a flat icon button on the heading with a radio popover.

use gtk::pango;
use gtk::prelude::*;

use super::sort::{HomeSort, MODES};

/// `on_pick` runs only for a new order, never for the active one.
pub(crate) fn sort_button<F>(current: HomeSort, on_pick: F) -> gtk::MenuButton
where
    F: Fn(HomeSort) + 'static,
{
    let button = gtk::MenuButton::builder()
        .icon_name("view-sort-descending-symbolic")
        .tooltip_text(gettextrs::gettext("Change the sort order"))
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button.add_css_class("heading-sort");
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Change the sort order",
    ))]);
    button.set_popover(Some(&popover(current, on_pick)));
    button
}

fn popover<F>(current: HomeSort, on_pick: F) -> gtk::Popover
where
    F: Fn(HomeSort) + 'static,
{
    let on_pick = std::rc::Rc::new(on_pick);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let mut first: Option<gtk::CheckButton> = None;
    for mode in MODES {
        let choice = gtk::CheckButton::with_label(&mode.title());
        match &first {
            Some(head) => choice.set_group(Some(head)),
            None => first = Some(choice.clone()),
        }
        choice.set_active(mode == current);
        // Joining the group deactivates the head, so only a toggle that turns on reports a pick.
        choice.connect_toggled(glib::clone!(
            #[strong]
            on_pick,
            #[strong]
            mode,
            move |choice| {
                if choice.is_active() && mode != current {
                    on_pick(mode);
                }
            }
        ));
        if let Some(label) = choice.child().and_downcast::<gtk::Label>() {
            label.set_ellipsize(pango::EllipsizeMode::End);
        }
        column.append(&choice);
    }
    gtk::Popover::builder().child(&column).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popover_marks_order_in_force() {
        skip_without_gtk!();
        let button = sort_button(HomeSort::Name, |_| {});
        let popover = button.popover().expect("the control has a popover");
        let column = popover
            .child()
            .and_downcast::<gtk::Box>()
            .expect("the popover holds a column");

        let mut labels = Vec::new();
        let mut active = Vec::new();
        let mut child = column.first_child();
        while let Some(widget) = child {
            let choice = widget
                .clone()
                .downcast::<gtk::CheckButton>()
                .expect("every row is a choice");
            labels.push(choice.label().map(|l| l.to_string()).unwrap_or_default());
            if choice.is_active() {
                active.push(labels.len() - 1);
            }
            child = widget.next_sibling();
        }

        assert_eq!(labels.len(), MODES.len());
        assert_eq!(active, vec![2], "chosen order marked");
    }

    #[test]
    fn sort_pick_reports_once() {
        skip_without_gtk!();
        let picked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let button = sort_button(HomeSort::Attention, {
            let picked = picked.clone();
            move |mode| picked.borrow_mut().push(mode)
        });
        let column = button
            .popover()
            .and_then(|p| p.child())
            .and_downcast::<gtk::Box>()
            .expect("the popover holds a column");

        let first = column
            .first_child()
            .and_downcast::<gtk::CheckButton>()
            .expect("Attention is first");
        let second = first
            .next_sibling()
            .and_downcast::<gtk::CheckButton>()
            .expect("Activity is second");

        first.set_active(true);
        assert!(picked.borrow().is_empty());

        second.set_active(true);
        assert_eq!(*picked.borrow(), vec![HomeSort::Activity]);
    }
}
