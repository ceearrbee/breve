//! Tour-page examples: real widgets with sample content from [`crate::shell::samples`]. A part that
//! needs a live window (a menu, Home) uses a stand-in with the same labels, icons and CSS classes.

mod chat;
mod list;
mod other;
mod panels;

use adw::prelude::*;

pub(crate) use chat::{attachments, composer, expression, find, reactions, tabs, threads};
#[cfg(test)]
pub(crate) use list::overview;
pub(crate) use list::{account, buddy_list, collapse, home, icon_strip, start, tour_overview};
pub(crate) use other::{encryption, help, make_it_yours, notifications, people, words};
pub(crate) use panels::{panels, room_settings};

use std::cell::Cell;
use std::rc::Rc;

// Runs `step` every `period_ms` until the user touches `widget` or it is destroyed. Steps run only
// while `widget` is mapped and motion is allowed, and stop when reduced motion turns on.
fn autoplay(widget: &impl IsA<gtk::Widget>, period_ms: u64, step: impl Fn(usize) + 'static) {
    autoplay_steps(widget, period_ms, usize::MAX, step);
}

fn autoplay_steps(
    widget: &impl IsA<gtk::Widget>,
    period_ms: u64,
    steps: usize,
    step: impl Fn(usize) + 'static,
) {
    if !crate::appearance::motion_allowed() {
        crate::appearance::when_motion_allowed(widget.upcast_ref(), move |widget| {
            start_autoplay(&widget, period_ms, steps, step);
        });
        return;
    }
    start_autoplay(widget.upcast_ref(), period_ms, steps, step);
}

fn start_autoplay(
    widget: &gtk::Widget,
    period_ms: u64,
    steps: usize,
    step: impl Fn(usize) + 'static,
) {
    let touched = touched_flag(widget);
    let weak = widget.downgrade();
    let count = Cell::new(0_usize);
    glib::timeout_add_local(std::time::Duration::from_millis(period_ms), move || {
        let widget = weak.upgrade();
        match tick(
            widget.is_some() && count.get() < steps,
            touched.get(),
            widget.as_ref().is_some_and(gtk::Widget::is_mapped)
                && crate::appearance::motion_allowed(),
        ) {
            Tick::Stop => return glib::ControlFlow::Break,
            Tick::Skip => {}
            Tick::Step => {
                step(count.get());
                count.set(count.get().wrapping_add(1));
            }
        }
        glib::ControlFlow::Continue
    });
}

#[derive(Debug, PartialEq, Eq)]
enum Tick {
    Stop,
    Skip,
    Step,
}

// What a demo does on a tick, given `alive`, `touched` and `play` (mapped, motion allowed).
fn tick(alive: bool, touched: bool, play: bool) -> Tick {
    if !alive || touched {
        Tick::Stop
    } else if play {
        Tick::Step
    } else {
        Tick::Skip
    }
}

// Flag set by the first click or key press inside `widget`, after which the demonstration stops.
fn touched_flag(widget: &gtk::Widget) -> Rc<Cell<bool>> {
    let touched = Rc::new(Cell::new(false));
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let on_click = touched.clone();
    click.connect_pressed(move |_, _, _, _| on_click.set(true));
    widget.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let on_key = touched.clone();
    keys.connect_key_pressed(move |_, _, _, _| {
        on_key.set(true);
        glib::Propagation::Proceed
    });
    widget.add_controller(keys);
    touched
}

// Line under an example that says what to try. The manual's figures hide it through its CSS class.
fn try_it(words: &str) -> gtk::Label {
    let label = text(words, &["caption", "dimmed", "example-hint"]);
    label.set_halign(gtk::Align::Center);
    label.set_justify(gtk::Justification::Center);
    label.set_margin_top(6);
    label
}

fn with_hint(widget: &impl IsA<gtk::Widget>, hint: &str) -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(widget);
    column.append(&try_it(hint));
    sized(&column)
}

// Maximum example width in pixels, as a wider one looks like a second window.
const EXAMPLE_WIDTH: i32 = 440;

fn sized(widget: &impl IsA<gtk::Widget>) -> gtk::Widget {
    adw::Clamp::builder()
        .maximum_size(EXAMPLE_WIDTH)
        .child(widget)
        .build()
        .upcast()
}

fn padded(orientation: gtk::Orientation, spacing: i32) -> gtk::Box {
    let column = gtk::Box::new(orientation, spacing);
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    column
}

fn text(words: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(words));
    label.set_xalign(0.0);
    label.set_wrap(true);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

// Small heading over a part of a window, in header capitalization.
fn heading(words: &str) -> gtk::Label {
    text(words, &["caption-heading", "dimmed"])
}

fn open_menu(icon: &str, name: &str, items: &[(&str, String)]) -> gtk::Widget {
    let column = padded(gtk::Orientation::Vertical, 6);
    let button = gtk::Button::from_icon_name(icon);
    crate::support::widgets::name_control(&button, name);
    button.add_css_class("onboarding-spot");
    button.set_halign(gtk::Align::End);
    column.append(&button);
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
    menu.add_css_class("card");
    for (item_icon, label) in items {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.set_margin_top(8);
        row.set_margin_bottom(8);
        row.set_margin_start(12);
        row.set_margin_end(12);
        row.append(&gtk::Image::from_icon_name(item_icon));
        row.append(&text(label, &[]));
        menu.append(&row);
    }
    column.append(&menu);
    sized(&crate::shell::samples::framed(&column))
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;

    #[gtk::test]
    fn every_page_builds_its_example() {
        skip_without_gtk!();
        for page in crate::onboarding::catalog::pages() {
            let example = (page.example)();
            assert!(example.first_child().is_some(), "{} is empty", page.id);
        }
    }

    #[test]
    fn example_starts_when_motion_returns() {
        skip_without_gtk!();
        let settings = gtk::Settings::default().expect("the settings of the display");
        settings.set_gtk_enable_animations(false);
        let label = gtk::Label::new(Some("example"));
        let window = gtk::Window::builder().child(&label).build();
        window.present();
        let steps = std::rc::Rc::new(std::cell::Cell::new(0_usize));
        let counted = steps.clone();
        super::autoplay(&label, 20, move |_| counted.set(counted.get() + 1));

        settings.set_gtk_enable_animations(true);
        crate::appearance::apply_motion(true);
        assert!(
            crate::test_support::pump_until(|| steps.get() > 0),
            "the example didn't start"
        );
        window.destroy();
    }

    #[test]
    fn waiting_example_frees_widgets() {
        skip_without_gtk!();
        let settings = gtk::Settings::default().expect("the settings of the display");
        settings.set_gtk_enable_animations(false);
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let label = gtk::Label::new(Some("example"));
        let weak = label.downgrade();
        super::autoplay(&frame, 20, move |_| label.set_text("step"));

        drop(frame);

        assert!(weak.upgrade().is_none(), "label freed");
    }

    #[test]
    fn tick_steps_when_shown_moving() {
        use super::{tick, Tick};
        assert_eq!(tick(true, false, true), Tick::Step);
        assert_eq!(tick(true, false, false), Tick::Skip);
        assert_eq!(tick(false, false, true), Tick::Stop);
        assert_eq!(tick(true, true, true), Tick::Stop);
    }
}
