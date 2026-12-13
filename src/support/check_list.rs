//! Checked rows for dialogs that act on several rooms at once (Add to Space, Suggested Rooms,
//! Leave Space). Handlers hold the rows weakly, so a closed dialog frees them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

type Rows<T> = Rc<RefCell<Vec<(adw::ActionRow, gtk::CheckButton, T)>>>;

#[derive(Clone)]
pub(crate) struct CheckList<T> {
    pub(crate) list: gtk::ListBox,
    rows: Rows<T>,
    on_count: Rc<dyn Fn(usize)>,
    busy: Rc<Cell<bool>>,
}

impl<T: Clone + 'static> CheckList<T> {
    /// `on_count` gets the count of checked rows after each toggle.
    pub(crate) fn new(on_count: impl Fn(usize) + 'static) -> Self {
        Self {
            list: crate::support::widgets::boxed_list(),
            rows: Rc::default(),
            on_count: Rc::new(on_count),
            busy: Rc::default(),
        }
    }

    pub(crate) fn add(&self, row: &adw::ActionRow, value: T, active: bool) {
        let check = gtk::CheckButton::builder()
            .active(active)
            .valign(gtk::Align::Center)
            .build();
        row.add_prefix(&check);
        row.set_activatable_widget(Some(&check));
        let (rows, on_count) = (Rc::downgrade(&self.rows), self.on_count.clone());
        let busy = self.busy.clone();
        check.connect_toggled(move |_| {
            if busy.get() {
                return;
            }
            if let Some(rows) = rows.upgrade() {
                on_count(checked(&rows));
            }
        });
        self.list.append(row);
        self.rows.borrow_mut().push((row.clone(), check, value));
    }

    /// While busy the list ignores toggles and the action stays off until the run ends.
    pub(crate) fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        self.list.set_sensitive(!busy);
    }

    pub(crate) fn count(&self) -> usize {
        checked(&self.rows)
    }

    pub(crate) fn chosen(&self) -> Vec<T> {
        self.rows
            .borrow()
            .iter()
            .filter(|(_, check, _)| check.is_active())
            .map(|(_, _, value)| value.clone())
            .collect()
    }

    pub(crate) fn filter(&self, keep: impl Fn(&T) -> bool) {
        for (row, _, value) in self.rows.borrow().iter() {
            row.set_visible(keep(value));
        }
    }

    /// Unchecks the rows that `done` accepts, and makes them insensitive.
    pub(crate) fn finish(&self, done: impl Fn(&T) -> bool) {
        let finished: Vec<gtk::CheckButton> = self
            .rows
            .borrow()
            .iter()
            .filter(|(_, _, value)| done(value))
            .map(|(row, check, _)| {
                row.set_sensitive(false);
                check.clone()
            })
            .collect();
        // A toggle reads the rows, so no borrow is held here.
        for check in finished {
            check.set_active(false);
        }
    }
}

fn checked<T>(rows: &Rows<T>) -> usize {
    rows.borrow()
        .iter()
        .filter(|(_, check, _)| check.is_active())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn toggle_counts_finish_unchecks() {
        let seen = Rc::new(Cell::new(usize::MAX));
        let list = CheckList::new({
            let seen = seen.clone();
            move |count| seen.set(count)
        });
        for (name, active) in [("a", true), ("b", false), ("c", true)] {
            list.add(&adw::ActionRow::builder().title(name).build(), name, active);
        }
        assert_eq!(list.count(), 2);
        assert_eq!(list.chosen(), ["a", "c"]);
        list.finish(|name| *name == "a");
        assert_eq!(seen.get(), 1);
        assert_eq!(list.chosen(), ["c"]);
    }

    #[gtk::test]
    fn busy_list_reports_no_toggle() {
        let seen = Rc::new(Cell::new(0));
        let list = CheckList::new({
            let seen = seen.clone();
            move |_| seen.set(seen.get() + 1)
        });
        list.add(&adw::ActionRow::new(), "a", true);
        list.set_busy(true);
        assert!(!list.list.is_sensitive());
        list.rows.borrow()[0].1.set_active(false);
        assert_eq!(seen.get(), 0);
        list.set_busy(false);
        assert!(list.list.is_sensitive());
        list.rows.borrow()[0].1.set_active(true);
        assert_eq!(seen.get(), 1);
    }

    #[gtk::test]
    fn dropped_list_frees_its_checks() {
        let list = CheckList::new(|_| {});
        let row = adw::ActionRow::new();
        list.add(&row, 1, true);
        let check = list.rows.borrow()[0].1.downgrade();
        drop(row);
        drop(list);
        assert!(check.upgrade().is_none());
    }
}
