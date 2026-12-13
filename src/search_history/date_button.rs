use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;

use super::model::Day;

type Changed = Cell<Option<Rc<dyn Fn()>>>;

#[derive(Clone)]
pub(super) struct DateButton {
    pub(super) button: gtk::MenuButton,
    calendar: gtk::Calendar,
    day: Rc<Cell<Option<Day>>>,
    empty: String,
    changed: Rc<Changed>,
}

impl DateButton {
    /// `name` labels it for screen readers, `empty` is the no-day label, `clearable` adds Clear.
    pub(super) fn new(name: &str, empty: &str, clearable: bool) -> Self {
        let calendar = gtk::Calendar::new();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.append(&calendar);
        let popover = gtk::Popover::builder().child(&content).build();
        let button = gtk::MenuButton::builder()
            .label(empty)
            .popover(&popover)
            .tooltip_text(name)
            .hexpand(true)
            .build();
        button.update_property(&[gtk::accessible::Property::Label(name)]);
        let this = Self {
            button,
            calendar: calendar.clone(),
            day: Rc::default(),
            empty: empty.to_owned(),
            changed: Rc::default(),
        };
        if clearable {
            let clear = gtk::Button::with_label(&gettextrs::gettext("Clear"));
            clear.add_css_class("flat");
            let (weak, popover) = (this.downgrade(), popover.downgrade());
            clear.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.set_day(None);
                    this.notify();
                }
                if let Some(popover) = popover.upgrade() {
                    popover.popdown();
                }
            });
            content.append(&clear);
        }
        let (weak, popover) = (this.downgrade(), popover.downgrade());
        calendar.connect_day_selected(move |calendar| {
            let Some(this) = weak.upgrade() else {
                return;
            };
            // A day selected by `set_day` comes back here and isn't a change.
            let day = Day::of(&calendar.date());
            if this.day() == Some(day) {
                return;
            }
            this.set_day(Some(day));
            this.notify();
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        this
    }

    pub(super) fn day(&self) -> Option<Day> {
        self.day.get()
    }

    /// Sets `day` without notifying the handler.
    pub(super) fn set_day(&self, day: Option<Day>) {
        self.day.set(day);
        let label = day.map_or_else(|| self.empty.clone(), shown);
        self.button.set_label(&label);
        // The calendar already shows the day after a click.
        let Some(day) = day.filter(|day| *day != Day::of(&self.calendar.date())) else {
            return;
        };
        if let Ok(time) = glib::DateTime::from_local(day.year, day.month, day.day, 12, 0, 0.0) {
            self.calendar.select_day(&time);
        }
    }

    pub(super) fn connect_changed(&self, changed: impl Fn() + 'static) {
        self.changed.set(Some(Rc::new(changed)));
    }

    fn notify(&self) {
        let changed = self.changed.take();
        if let Some(changed) = &changed {
            changed();
        }
        self.changed.set(changed);
    }

    fn downgrade(&self) -> WeakDateButton {
        WeakDateButton {
            button: self.button.downgrade(),
            calendar: self.calendar.downgrade(),
            day: Rc::downgrade(&self.day),
            empty: self.empty.clone(),
            changed: Rc::downgrade(&self.changed),
        }
    }
}

// Held weakly by the handlers of its own widgets.
struct WeakDateButton {
    button: glib::WeakRef<gtk::MenuButton>,
    calendar: glib::WeakRef<gtk::Calendar>,
    day: std::rc::Weak<Cell<Option<Day>>>,
    empty: String,
    changed: std::rc::Weak<Changed>,
}

impl WeakDateButton {
    fn upgrade(&self) -> Option<DateButton> {
        Some(DateButton {
            button: self.button.upgrade()?,
            calendar: self.calendar.upgrade()?,
            day: self.day.upgrade()?,
            empty: self.empty.clone(),
            changed: self.changed.upgrade()?,
        })
    }
}

/// In the locale's date format.
pub(super) fn shown(day: Day) -> String {
    glib::DateTime::from_local(day.year, day.month, day.day, 12, 0, 0.0)
        .and_then(|time| time.format("%x"))
        .map_or_else(
            |_| format!("{:04}-{:02}-{:02}", day.year, day.month, day.day),
            |text| text.to_string(),
        )
}
