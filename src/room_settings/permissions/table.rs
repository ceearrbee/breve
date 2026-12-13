//! The "Who can change each setting" table has a row per action, a column per role and a radio at
//! the lowest role that can do it. An unmatched level shows "Custom · N". Read-only shows marks.

use std::rc::Rc;

use adw::prelude::*;

use super::columns::{self, Column, Held};
use super::rules::{levels_of, Action, Asks};
use crate::matrix::power::view::Permissions;
use crate::matrix::power::Rule;

const MAX_LEVEL: f64 = 9_007_199_254_740_991.0;

pub(super) fn group(
    permissions: &Permissions,
    actions: &[Action],
    asks: &Asks,
    read_only: bool,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Who can change each setting"))
        .description(gettextrs::gettext("Minimum role required"))
        .build();
    let columns = columns::columns(
        permissions.levels.users_default.into(),
        !permissions.owners.is_empty(),
    );
    let grid = gtk::Grid::builder()
        .row_spacing(6)
        .column_spacing(12)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    header(&grid, &columns);
    let own = permissions.own_level();
    for (index, action) in actions.iter().enumerate() {
        let line = i32::try_from(index + 1).unwrap_or_default();
        let held = columns::held(&levels_of(permissions, action), &columns);
        let row = Row {
            title: gettextrs::gettext(action.title),
            rules: action.rules.iter().map(|spec| spec.rule.clone()).collect(),
            held,
            level: columns::level_of(held, &columns),
        };
        add_row(&grid, line, &row, &columns, own, read_only, asks);
    }
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("card");
    card.append(&grid);
    group.add(&card);
    group
}

struct Row {
    title: String,
    rules: Vec<Rule>,
    held: Held,
    level: i64,
}

fn header(grid: &gtk::Grid, columns: &[(Column, i64)]) {
    let action = caption(&gettextrs::gettext("Action"));
    action.set_xalign(0.0);
    action.set_hexpand(true);
    grid.attach(&action, 0, 0, 1, 1);
    for (index, (column, _)) in columns.iter().enumerate() {
        let at = i32::try_from(index + 1).unwrap_or_default();
        grid.attach(&caption(&column.label()), at, 0, 1, 1);
    }
}

fn caption(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("caption-heading");
    label.add_css_class("dimmed");
    label
}

fn add_row(
    grid: &gtk::Grid,
    line: i32,
    row: &Row,
    columns: &[(Column, i64)],
    own: i64,
    read_only: bool,
    asks: &Asks,
) {
    let cell = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let title = gtk::Label::builder()
        .label(&row.title)
        .xalign(0.0)
        .wrap(true)
        .hexpand(true)
        .build();
    cell.append(&title);
    let open_row = !read_only && row.level <= own;
    if let Held::Custom(level) = row.held {
        cell.append(&custom_cell(row, level, own, open_row, asks));
    } else if open_row {
        connect_level_click(&cell, row, asks);
    }
    grid.attach(&cell, 0, line, 1, 1);
    let mut first: Option<gtk::CheckButton> = None;
    for (index, (column, level)) in columns.iter().enumerate() {
        let at = i32::try_from(index + 1).unwrap_or_default();
        let selected = row.held == Held::Column(index);
        let name = format!("{}: {}", row.title, column.label());
        if read_only {
            grid.attach(&mark(selected, &name), at, line, 1, 1);
            continue;
        }
        let radio = gtk::CheckButton::builder()
            .active(selected)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .sensitive(columns::can_pick(*level, row.level, own, read_only))
            .build();
        radio.update_property(&[gtk::accessible::Property::Label(&name)]);
        if let Some(first) = &first {
            radio.set_group(Some(first));
        } else {
            first = Some(radio.clone());
        }
        let (rules, set, level, held) = (row.rules.clone(), asks.set.clone(), *level, row.held);
        radio.connect_toggled(move |radio| {
            if radio.is_active() && held != Held::Column(index) {
                set(rules.clone(), level);
            }
        });
        grid.attach(&cell_of(&radio), at, line, 1, 1);
    }
}

fn mark(selected: bool, name: &str) -> gtk::Label {
    let mark = gtk::Label::new(Some(if selected { "✓" } else { "" }));
    mark.set_halign(gtk::Align::Center);
    if selected {
        mark.update_property(&[gtk::accessible::Property::Label(name)]);
    }
    mark
}

fn custom_cell(row: &Row, level: i64, own: i64, open: bool, asks: &Asks) -> gtk::Box {
    let cell = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let label = gtk::Label::new(Some(&columns::custom_label(level)));
    label.add_css_class("dimmed");
    cell.append(&label);
    if !open {
        return cell;
    }
    let upper = as_value(own).min(MAX_LEVEL);
    let field = gtk::SpinButton::with_range(-MAX_LEVEL, upper, 1.0);
    field.set_value(as_value(level));
    field.set_numeric(true);
    field.set_valign(gtk::Align::Center);
    crate::support::widgets::name_control(
        &field,
        &gettextrs::gettext("Power level for {action}").replace("{action}", &row.title),
    );
    let set_button = gtk::Button::from_icon_name("object-select-symbolic");
    set_button.add_css_class("flat");
    set_button.set_valign(gtk::Align::Center);
    crate::support::widgets::name_control(&set_button, &gettextrs::gettext("Set level"));
    let write: Rc<dyn Fn()> = {
        let (field, rules, set) = (field.downgrade(), row.rules.clone(), asks.set.clone());
        Rc::new(move || {
            let Some(field) = field.upgrade() else {
                return;
            };
            let chosen = as_level(field.value());
            if chosen != level {
                set(rules.clone(), chosen);
            }
        })
    };
    let on_enter = write.clone();
    field.connect_activate(move |_| on_enter());
    set_button.connect_clicked(move |_| write());
    cell.append(&field);
    cell.append(&set_button);
    cell
}

#[expect(clippy::cast_precision_loss, reason = "the field holds at most 2^53")]
fn as_value(level: i64) -> f64 {
    level as f64
}

#[expect(clippy::cast_possible_truncation, reason = "field range fits i64")]
fn as_level(value: f64) -> i64 {
    value.round() as i64
}

// The radio is centered in a cell that fills its column, so a click on the cell picks it too.
fn cell_of(radio: &gtk::CheckButton) -> adw::Bin {
    let cell = adw::Bin::builder().child(radio).build();
    let click = gtk::GestureClick::new();
    click.connect_released(weak!(radio, move |_, _, _, _| {
        pick(&radio);
    }));
    cell.add_controller(click);
    cell
}

fn pick(radio: &gtk::CheckButton) {
    if radio.is_sensitive() && !radio.is_active() {
        radio.set_active(true);
    }
}

fn connect_level_click(cell: &gtk::Box, row: &Row, asks: &Asks) {
    let ask = {
        let (rules, custom, held, title) = (
            row.rules.clone(),
            asks.custom.clone(),
            row.level,
            row.title.clone(),
        );
        Rc::new(move || custom(rules.clone(), held, title.clone()))
    };
    let click = gtk::GestureClick::builder()
        .button(gtk::gdk::BUTTON_SECONDARY)
        .build();
    let on_click = ask.clone();
    click.connect_pressed(move |_, _, _, _| on_click());
    cell.add_controller(click);
    let press = gtk::GestureLongPress::new();
    press.connect_pressed(move |_, _, _| ask());
    cell.add_controller(press);
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, owned_user_id};

    use super::*;

    // The field's own handler must not keep the field alive.
    #[test]
    fn custom_level_field_follows_cell() {
        skip_without_gtk!();
        let row = Row {
            title: "Change the name".to_owned(),
            rules: Vec::new(),
            held: Held::Custom(60),
            level: 60,
        };
        let asks = Asks {
            set: Rc::new(|_, _| {}),
            custom: Rc::new(|_, _, _| {}),
        };
        let cell = custom_cell(&row, 60, 100, true, &asks);
        let field = cell
            .first_child()
            .and_then(|label| label.next_sibling())
            .and_downcast::<gtk::SpinButton>()
            .expect("the level field");
        drop(cell);
        crate::test_support::assert_dropped(field);
    }

    fn permissions(own: i64) -> Permissions {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content.users.insert(
            owned_user_id!("@me:example.org"),
            matrix_sdk::ruma::Int::new(own).expect("a level"),
        );
        content.events.insert("m.room.name".into(), int!(75));
        Permissions {
            levels: RoomPowerLevels::new(
                RoomPowerLevelsSource::Original(content),
                &AuthorizationRules::V11,
                Vec::new(),
            ),
            own: owned_user_id!("@me:example.org"),
            owners: Vec::new(),
            names: std::collections::HashMap::new(),
            is_space: false,
        }
    }

    fn asks() -> Asks {
        Asks {
            set: Rc::new(|_, _| {}),
            custom: Rc::new(|_, _, _| {}),
        }
    }

    fn all<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Vec<T> {
        let mut found = Vec::new();
        if let Some(hit) = widget.downcast_ref::<T>() {
            found.push(hit.clone());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            found.extend(all::<T>(&next));
            child = next.next_sibling();
        }
        found
    }

    #[test]
    fn moderator_cannot_pick_higher_role() {
        skip_without_gtk!();
        let held = permissions(50);
        let actions = super::super::rules::actions(false);
        let table = group(&held, &actions, &asks(), false);
        let radios = all::<gtk::CheckButton>(table.upcast_ref());
        assert_eq!(radios.len(), actions.len() * 3, "three columns, no owners");
        assert!(radios[0].is_sensitive());
        assert!(radios[1].is_sensitive());
        assert!(!radios[2].is_sensitive());
    }

    #[test]
    fn no_power_table_marks_only() {
        skip_without_gtk!();
        let held = permissions(0);
        let actions = super::super::rules::actions(false);
        let table = group(&held, &actions, &asks(), true);
        assert!(all::<gtk::CheckButton>(table.upcast_ref()).is_empty());
        assert!(all::<gtk::SpinButton>(table.upcast_ref()).is_empty());
        let marks = all::<gtk::Label>(table.upcast_ref())
            .into_iter()
            .filter(|label| label.label() == "✓")
            .count();
        // The name row is at 75, which matches no column and gets no mark.
        assert_eq!(marks, actions.len() - 1, "name row custom");
    }

    #[test]
    fn custom_level_number_and_field() {
        skip_without_gtk!();
        let held = permissions(100);
        let actions = super::super::rules::actions(false);
        let table = group(&held, &actions, &asks(), false);
        let custom = all::<gtk::Label>(table.upcast_ref())
            .into_iter()
            .any(|label| label.label() == "Custom · 75");
        assert!(custom);
        assert_eq!(all::<gtk::SpinButton>(table.upcast_ref()).len(), 1);
    }

    #[test]
    fn cell_click_picks_role() {
        skip_without_gtk!();
        let held = permissions(50);
        let actions = super::super::rules::actions(false);
        let picked = Rc::new(std::cell::Cell::new(None));
        let seen = picked.clone();
        let asks = Asks {
            set: Rc::new(move |_, level| seen.set(Some(level))),
            custom: Rc::new(|_, _, _| {}),
        };
        let table = group(&held, &actions, &asks, false);
        let radios = all::<gtk::CheckButton>(table.upcast_ref());
        let cell = radios[1].parent().and_downcast::<adw::Bin>();
        let cell = cell.expect("a cell around the radio takes the click");
        let clicks = cell.observe_controllers();
        let has_click = (0..clicks.n_items())
            .filter_map(|index| clicks.item(index))
            .any(|controller| controller.is::<gtk::GestureClick>());
        assert!(has_click, "cell click gesture");
        let off = radios
            .iter()
            .find(|radio| !radio.is_active() && radio.is_sensitive());
        let off = off.expect("a role to pick");
        pick(off);
        assert!(off.is_active());
        assert!(picked.get().is_some());
        picked.set(None);
        pick(&radios[2]);
        assert!(!radios[2].is_active(), "higher role stays off");
        assert!(picked.get().is_none());
    }
}
