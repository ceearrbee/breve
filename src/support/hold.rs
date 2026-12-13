//! Dialog state that lives as long as the dialog. Widget handlers hold it weakly, so no cycle
//! keeps a closed dialog in memory.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

/// Keeps `value` until `dialog` closes or is destroyed. Handlers of its widgets must hold
/// `value` through a `Weak`. An `Rc` makes a cycle.
pub(crate) fn hold_until_closed<T: 'static>(dialog: &adw::Dialog, value: T) {
    let held = Rc::new(RefCell::new(Some(value)));
    let on_close = Rc::clone(&held);
    dialog.connect_closed(move |_| drop(on_close.borrow_mut().take()));
    dialog.connect_destroy(move |_| drop(held.borrow_mut().take()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_value_goes_with_close() {
        skip_without_gtk!();
        let host = adw::Window::new();
        host.present();
        let dialog = adw::Dialog::new();
        let value = Rc::new(());
        let weak = Rc::downgrade(&value);
        hold_until_closed(&dialog, value);
        dialog.present(Some(&host));
        crate::test_support::pump();
        assert!(weak.upgrade().is_some(), "kept while open");
        dialog.force_close();
        crate::test_support::pump_until(|| weak.upgrade().is_none());
        assert!(weak.upgrade().is_none(), "dropped on close");
        host.destroy();
    }

    #[test]
    fn held_value_goes_with_window() {
        skip_without_gtk!();
        let host = adw::Window::new();
        host.present();
        let dialog = adw::Dialog::new();
        let value = Rc::new(());
        let weak = Rc::downgrade(&value);
        hold_until_closed(&dialog, value);
        dialog.present(Some(&host));
        crate::test_support::pump();
        host.destroy();
        drop((dialog, host));
        crate::test_support::pump_until(|| weak.upgrade().is_none());
        assert!(weak.upgrade().is_none(), "dropped with window");
    }
}
