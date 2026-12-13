//! Filters at the left of Search and History: dates, one user, kinds, and Go to Date.

use std::rc::Rc;

use adw::prelude::*;

use super::date_button::DateButton;
use super::model::{chip_start, days_range, Chip, Day, Filters, Kinds};

const WIDTH: i32 = 250;

pub(super) struct Panel {
    pub(super) root: gtk::ScrolledWindow,
    pub(super) chips: adw::ToggleGroup,
    pub(super) from: DateButton,
    pub(super) to: DateButton,
    pub(super) user_field: Rc<super::sender_filter::UserField>,
    /// Keeps only the picked user's room events, such as each join and leave.
    pub(super) only_room_events: gtk::Button,
    kinds: [gtk::CheckButton; 5],
    pub(super) goto_date: DateButton,
    pub(super) goto_time: gtk::Entry,
    pub(super) goto: gtk::Button,
}

const CHIPS: [(Chip, &str); 4] = [
    (Chip::Today, "today"),
    (Chip::Week, "week"),
    (Chip::Month, "month"),
    (Chip::AnyTime, "any"),
];

impl Panel {
    pub(super) fn new() -> Self {
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(14)
            .margin_end(14)
            .build();
        let (chips, from, to) = date_section(&column);
        let user_field = super::sender_filter::UserField::new();
        let only_room_events = gtk::Button::builder()
            .label(gettextrs::gettext("Show Only Room Events"))
            .tooltip_text(gettextrs::gettext(
                "Find when this person joined, left, or was removed or banned",
            ))
            .visible(false)
            .css_classes(["flat"])
            .halign(gtk::Align::Start)
            .build();
        let user_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
        user_box.append(&user_field.root);
        user_box.append(&only_room_events);
        column.append(&section(&gettextrs::gettext("Sender"), &user_box));
        let kinds = [
            gettextrs::gettext("Messages"),
            gettextrs::gettext("Pictures and videos"),
            gettextrs::gettext("Files"),
            gettextrs::gettext("Links"),
            gettextrs::gettext("Room events"),
        ]
        .map(|label| gtk::CheckButton::with_label(&label));
        let checks = gtk::Box::new(gtk::Orientation::Vertical, 2);
        for check in &kinds {
            checks.append(check);
        }
        column.append(&section(&gettextrs::gettext("Kind"), &checks));
        let (goto_date, goto_time, goto) = goto_section(&column);
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(WIDTH)
            .child(&column)
            .build();
        let panel = Self {
            root,
            chips,
            from,
            to,
            user_field,
            only_room_events,
            kinds,
            goto_date,
            goto_time,
            goto,
        };
        panel.reset();
        panel.connect_only_room_events();
        panel
    }

    fn connect_only_room_events(&self) {
        let (button, field) = (
            self.only_room_events.downgrade(),
            Rc::downgrade(&self.user_field),
        );
        self.user_field.connect_changed(move || {
            if let (Some(button), Some(field)) = (button.upgrade(), field.upgrade()) {
                button.set_visible(field.picked_user_id().is_some());
            }
        });
        let kinds = self.kinds.clone();
        self.only_room_events.connect_clicked(move |_| {
            for (check, on) in kinds.iter().zip([false, false, false, false, true]) {
                check.set_active(on);
            }
        });
    }

    /// Initial state: any time, anyone, every message.
    pub(super) fn reset(&self) {
        self.chips.set_active_name(Some("any"));
        self.from.set_day(None);
        self.to.set_day(None);
        self.user_field.reset();
        let kinds = Kinds::default();
        for (check, on) in self.kinds.iter().zip(kind_flags(kinds)) {
            check.set_active(on);
        }
    }

    /// `None` if a custom date is set.
    pub(super) fn chip(&self) -> Option<Chip> {
        let name = self.chips.active_name()?;
        CHIPS
            .iter()
            .find(|(_, chip)| *chip == name.as_str())
            .map(|(chip, _)| *chip)
    }

    /// The dates are in local time.
    pub(super) fn filters(&self) -> Filters {
        let now = glib::DateTime::now_local().ok();
        let (from_ms, until_ms) = match (self.chip(), &now) {
            (Some(chip), Some(now)) => (chip_start(chip, now), None),
            _ => days_range(self.from.day(), self.to.day(), &glib::TimeZone::local()),
        };
        let on: Vec<bool> = self.kinds.iter().map(CheckButtonExt::is_active).collect();
        Filters {
            from_ms,
            until_ms,
            user_id: self.picked_user_id(),
            kinds: Kinds {
                messages: on[0],
                media: on[1],
                files: on[2],
                links: on[3],
                room_events: on[4],
            },
        }
    }

    pub(super) fn custom_dates(&self) -> bool {
        self.chip().is_none() && (self.from.day().is_some() || self.to.day().is_some())
    }

    /// `None` is anyone.
    pub(super) fn picked_user_id(&self) -> Option<String> {
        self.user_field.picked_user_id()
    }

    pub(super) fn picked_user_name(&self) -> Option<String> {
        self.user_field.picked_user_name()
    }

    /// Each is a user ID and a name.
    pub(super) fn set_users(&self, users: &[(String, String)]) {
        self.user_field.set_users(users);
    }

    pub(super) fn connect_changed(&self, changed: impl Fn() + 'static) {
        let changed: Rc<dyn Fn()> = Rc::new(changed);
        let chips_changed = Rc::clone(&changed);
        let (from, to) = (self.from.clone(), self.to.clone());
        self.chips.connect_active_name_notify(move |chips| {
            if chips.active_name().is_some() {
                from.set_day(None);
                to.set_day(None);
            }
            chips_changed();
        });
        for date in [&self.from, &self.to] {
            let (changed, chips) = (Rc::clone(&changed), self.chips.downgrade());
            date.connect_changed(move || {
                if let Some(chips) = chips.upgrade() {
                    chips.set_active_name(None);
                }
                changed();
            });
        }
        let user_changed = Rc::clone(&changed);
        self.user_field.connect_changed(move || user_changed());
        for check in &self.kinds {
            let changed = Rc::clone(&changed);
            check.connect_toggled(move |_| changed());
        }
    }
}

// In the order of the check buttons.
fn kind_flags(kinds: Kinds) -> [bool; 5] {
    [
        kinds.messages,
        kinds.media,
        kinds.files,
        kinds.links,
        kinds.room_events,
    ]
}

fn section(title: &str, child: &impl IsA<gtk::Widget>) -> gtk::Box {
    let section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let label = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .css_classes(["heading"])
        .build();
    section.append(&label);
    section.append(child);
    section
}

fn date_section(column: &gtk::Box) -> (adw::ToggleGroup, DateButton, DateButton) {
    let chips = adw::ToggleGroup::new();
    for (chip, name) in CHIPS {
        let label = match chip {
            Chip::Today => gettextrs::gettext("Today"),
            Chip::Week => gettextrs::gettext("7 days"),
            Chip::Month => gettextrs::gettext("30 days"),
            Chip::AnyTime => gettextrs::gettext("Any time"),
        };
        chips.add(adw::Toggle::builder().name(name).label(label).build());
    }
    // `adw::ToggleGroup` is a widget, but its binding doesn't declare `Accessible`.
    chips
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Date",
        ))]);
    let from = DateButton::new(
        &gettextrs::gettext("From"),
        &gettextrs::gettext("Any day"),
        true,
    );
    let to = DateButton::new(
        &gettextrs::gettext("To"),
        &gettextrs::gettext("Any day"),
        true,
    );
    let grid = gtk::Grid::builder()
        .row_spacing(6)
        .column_spacing(8)
        .build();
    for (row, (label, date)) in [
        (gettextrs::gettext("From"), &from),
        (gettextrs::gettext("To"), &to),
    ]
    .into_iter()
    .enumerate()
    {
        let row = i32::try_from(row).unwrap_or(0);
        grid.attach(
            &gtk::Label::builder().label(label).xalign(0.0).build(),
            0,
            row,
            1,
            1,
        );
        grid.attach(&date.button, 1, row, 1, 1);
    }
    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
    body.append(&chips);
    body.append(&grid);
    column.append(&section(&gettextrs::gettext("Date"), &body));
    (chips, from, to)
}

fn goto_section(column: &gtk::Box) -> (DateButton, gtk::Entry, gtk::Button) {
    let date = DateButton::new(
        &gettextrs::gettext("Date"),
        &gettextrs::gettext("Today"),
        false,
    );
    if let Ok(now) = glib::DateTime::now_local() {
        date.set_day(Some(Day::of(&now)));
    }
    let time = gtk::Entry::builder()
        .placeholder_text("09:00")
        .max_width_chars(5)
        .width_chars(5)
        .input_purpose(gtk::InputPurpose::Digits)
        .build();
    crate::support::widgets::name_control(&time, &gettextrs::gettext("Time"));
    time.set_tooltip_text(Some(&gettextrs::gettext("Time (HH:MM)")));
    let fields = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    fields.append(&date.button);
    fields.append(&time);
    let go = gtk::Button::with_label(&gettextrs::gettext("Go to Date"));
    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
    body.append(&fields);
    body.append(&go);
    let section = section(
        &gettextrs::gettext("Jump to a date in the conversation"),
        &body,
    );
    column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    column.append(&section);
    (date, time, go)
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;

    #[test]
    fn picked_member_offers_room_events() {
        skip_without_gtk!();
        let panel = super::Panel::new();
        assert!(!panel.only_room_events.is_visible());
        panel
            .user_field
            .set_users(&[("@alice:example.org".to_owned(), "Alice".to_owned())]);
        panel.user_field.entry.set_text("alice");
        panel.user_field.pick_first();
        assert!(panel.only_room_events.is_visible());
        panel.only_room_events.emit_clicked();
        let kinds = panel.filters().kinds;
        assert!(kinds.room_events);
        assert!(!(kinds.messages || kinds.media || kinds.files || kinds.links));
        panel.reset();
        assert!(!panel.only_room_events.is_visible());
    }
}
