//! Popover that contains the expression picker.

use adw::prelude::*;

/// A pick inside the picker closes the popover that contains it (see
/// [`PickerShell::containing`]).
pub(super) const CLASS: &str = "expression-popover";

#[derive(Clone, Debug)]
pub(super) struct PickerShell(pub(super) gtk::Popover);

impl PickerShell {
    pub(super) fn new() -> Self {
        let popover = gtk::Popover::new();
        popover.set_width_request(360);
        popover.add_css_class(CLASS);
        Self(popover)
    }

    pub(super) fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    pub(super) fn set_child(&self, child: &impl IsA<gtk::Widget>) {
        self.0.set_child(Some(child));
    }

    pub(super) fn close(&self) {
        self.0.popdown();
    }

    /// For handlers that hold only a weak reference.
    pub(super) fn close_widget(widget: &gtk::Widget) {
        if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
            popover.popdown();
        }
    }

    pub(super) fn connect_opened(&self, callback: impl Fn() + 'static) {
        self.0.connect_show(move |_| callback());
    }

    pub(super) fn connect_closed(&self, callback: impl Fn() + 'static) {
        self.0.connect_closed(move |_| callback());
    }

    pub(super) fn containing(widget: &impl IsA<gtk::Widget>) -> Option<Self> {
        let mut near = widget.as_ref().parent();
        while let Some(widget) = near {
            if widget.has_css_class(CLASS) {
                if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
                    return Some(Self(popover.clone()));
                }
            }
            near = widget.parent();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_finds_holding_picker() {
        skip_without_gtk!();
        let shell = PickerShell::new();
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let pick = gtk::Button::new();
        outer.append(&pick);
        shell.set_child(&outer);
        let found = PickerShell::containing(&pick).expect("the picker of the pick");
        assert_eq!(found.widget(), shell.widget());
        assert!(PickerShell::containing(&gtk::Button::new()).is_none());
    }

    #[test]
    fn plain_popover_is_not_picker() {
        skip_without_gtk!();
        let popover = gtk::Popover::new();
        let pick = gtk::Button::new();
        popover.set_child(Some(&pick));
        assert!(PickerShell::containing(&pick).is_none());
    }
}
