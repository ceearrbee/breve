//! First steps card, on Home or over the buddy list when the layout has no Home. One card per
//! place. [`refresh_all`] redraws every live card to check a step off in all windows.

use std::cell::RefCell;

use adw::prelude::*;

use crate::onboarding::catalog;
use crate::onboarding::checklist::{self, Facts, Item};
use crate::onboarding::state::{decode_seen, encode_seen};
use crate::support::session_scope::LocalScopedKey;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    Home,
    BuddyList,
}

// A created card and the steps it draws now, or `None` while hidden.
struct Slot {
    card: glib::WeakRef<gtk::Box>,
    place: Place,
    drawn: Option<Vec<Row>>,
}

thread_local! {
    static CARDS: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

/// Empty and hidden until [`refresh_all`] finds a step to show.
pub(crate) fn new(place: Place) -> gtk::Box {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .visible(false)
        .accessible_role(gtk::AccessibleRole::Group)
        .css_classes(["whats-new", "first-steps"])
        .build();
    if place == Place::BuddyList {
        card.set_margin_start(6);
        card.set_margin_end(6);
        card.set_margin_top(6);
    }
    CARDS.with(|cards| {
        let mut cards = cards.borrow_mut();
        cards.retain(|slot| slot.card.upgrade().is_some());
        cards.push(Slot {
            card: card.downgrade(),
            place,
            drawn: None,
        });
    });
    refresh(&card, place);
    card
}

/// Records `item` as done and checks it off on each card. Writes settings only for a new step.
pub(crate) fn record(item: Item) {
    let done = decode_seen(&crate::settings::checklist_done());
    if let Some(next) = super::state::mark(&done, item.as_key()) {
        crate::settings::set_checklist_done(&encode_seen(&next));
        refresh_all();
    }
}

/// Shows the card again, or returns false when every step is done and there is nothing to show.
pub(crate) fn reopen() -> bool {
    crate::settings::ONBOARDING_CHECKLIST_OPEN.set(true);
    refresh_all();
    !checklist::items_left(&done(), facts()).is_empty()
}

pub(crate) fn refresh_all() {
    let cards: Vec<(gtk::Box, Place)> = CARDS.with(|cards| {
        cards
            .borrow()
            .iter()
            .filter_map(|slot| slot.card.upgrade().map(|card| (card, slot.place)))
            .collect()
    });
    for (card, place) in cards {
        refresh(&card, place);
    }
}

type Row = (Item, bool);

// Records the steps that `card` draws. Returns whether they differ from the last draw.
fn record_drawn(card: &gtk::Box, steps: Option<&[Row]>) -> bool {
    CARDS.with(|cards| {
        let mut cards = cards.borrow_mut();
        let Some(slot) = cards
            .iter_mut()
            .find(|slot| slot.card.upgrade().as_ref() == Some(card))
        else {
            return true;
        };
        let changed = slot.drawn.as_deref() != steps;
        slot.drawn = steps.map(<[Row]>::to_vec);
        changed
    })
}

// Redraws `card` only if its steps changed. A redraw keeps keyboard focus in the card: the
// first control of the new card takes focus.
fn refresh(card: &gtk::Box, place: Place) {
    let steps = wanted(place);
    if !record_drawn(card, steps.as_deref()) {
        return;
    }
    let had_focus = card.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN);
    card.set_visible(steps.is_some());
    crate::support::widgets::empty_box(card);
    if let Some(rows) = steps {
        draw(card, &rows);
        if had_focus {
            card.child_focus(gtk::DirectionType::TabForward);
        }
    }
}

fn done() -> std::collections::BTreeSet<String> {
    decode_seen(&crate::settings::checklist_done())
}

thread_local! {
    // Whether the account has an avatar, or `None` until the profile loads. Session end clears it.
    static ACCOUNT_HAS_AVATAR: crate::support::session_scope::LocalScoped<Option<bool>> =
        const { crate::support::session_scope::LocalScoped::new(|| None) };
}

/// Clears the signed-out account's avatar state. The session end may have emptied the store
/// first and the cards always redraw.
pub(crate) fn forget_account_has_avatar() {
    ACCOUNT_HAS_AVATAR.with_borrow_mut(Option::take);
    refresh_all();
}

pub(crate) fn set_account_has_avatar(has: bool) {
    if ACCOUNT_HAS_AVATAR.with_borrow_mut(|known| known.replace(has)) != Some(has) {
        refresh_all();
    }
}

fn facts() -> Facts {
    Facts {
        layout_chosen: crate::settings::ONBOARDING_LAYOUT_SEEN.get(),
        // With an unknown profile, the avatar step isn't shown yet.
        account_has_avatar: ACCOUNT_HAS_AVATAR.with_borrow(|known| *known),
    }
}

fn place_is_live(place: Place) -> bool {
    let home = crate::settings::layout_toggles().home_surface;
    (place == Place::Home) == home
}

// Steps the card at `place` shows now, from the settings, or `None` if it is hidden.
fn wanted(place: Place) -> Option<Vec<Row>> {
    let facts = facts();
    let left = checklist::items_left(&done(), facts);
    let open = crate::settings::ONBOARDING_CHECKLIST_OPEN.get();
    if open && left.is_empty() {
        crate::settings::ONBOARDING_CHECKLIST_OPEN.set(false);
    }
    let show = checklist::should_show(open, &left, crate::onboarding::running().is_some())
        && place_is_live(place);
    show.then(|| rows(&checklist::steps(facts), &left))
}

fn rows(steps: &[Item], left: &[Item]) -> Vec<Row> {
    steps
        .iter()
        .map(|item| (*item, !left.contains(item)))
        .collect()
}

fn draw(card: &gtk::Box, rows: &[Row]) {
    let title = catalog::checklist_title();
    card.update_property(&[gtk::accessible::Property::Label(&title)]);
    let heading = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let title_label = crate::support::widgets::heading_label(&title, 2);
    title_label.set_xalign(0.0);
    title_label.set_wrap(true);
    title_label.set_hexpand(true);
    title_label.add_css_class("heading");
    heading.append(&title_label);
    heading.append(&label(
        &catalog::checklist_progress(rows.iter().filter(|(_, done)| *done).count(), rows.len()),
        &["caption", "dimmed"],
        false,
    ));
    card.append(&heading);
    for (item, done) in rows {
        card.append(&step_row(*item, *done));
    }
    let close = gtk::Button::builder()
        .label(gettextrs::gettext("Close"))
        .halign(gtk::Align::End)
        .css_classes(["flat"])
        .build();
    close.connect_clicked(|_| {
        crate::settings::ONBOARDING_CHECKLIST_OPEN.set(false);
        refresh_all();
    });
    card.append(&close);
}

fn label(text: &str, classes: &[&str], expand: bool) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .hexpand(expand)
        .build();
    for class in classes {
        label.add_css_class(class);
    }
    label
}

const fn step_icon(is_done: bool, has_action: bool) -> Option<&'static str> {
    match (is_done, has_action) {
        (true, _) => Some("object-select-symbolic"),
        (false, true) => Some("go-next-symbolic"),
        (false, false) => None,
    }
}

fn step_row(item: Item, is_done: bool) -> gtk::Widget {
    let words = catalog::checklist_label(item);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("step");
    // An empty image keeps the text of every step in one column.
    let mark = gtk::Image::new();
    mark.set_icon_size(gtk::IconSize::Normal);
    mark.set_size_request(16, 16);
    if let Some(icon) = step_icon(is_done, item.action().is_some()) {
        mark.set_icon_name(Some(icon));
    }
    mark.set_accessible_role(gtk::AccessibleRole::Presentation);
    row.append(&mark);
    let text = label(&words, if is_done { &["dimmed"] } else { &[] }, true);
    row.append(&text);
    if is_done {
        row.set_accessible_role(gtk::AccessibleRole::Group);
        row.update_property(&[gtk::accessible::Property::Label(
            &catalog::checklist_done_label(item),
        )]);
        return row.upcast();
    }
    let Some(action) = item.action() else {
        return row.upcast();
    };
    row.remove_css_class("step");
    let button = gtk::Button::builder()
        .child(&row)
        .action_name(action)
        .css_classes(["flat", "step"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&words)]);
    button.upcast()
}

#[cfg(test)]
pub(crate) fn sample(left: &[Item]) -> gtk::Box {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .css_classes(["whats-new", "first-steps"])
        .margin_start(12)
        .margin_end(12)
        .margin_top(12)
        .margin_bottom(12)
        .build();
    draw(&card, &rows(&checklist::ALL_ITEMS, left));
    card
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(widget: &gtk::Widget, out: &mut Vec<String>) {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            out.push(label.label().to_string());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            texts(&next, out);
            child = next.next_sibling();
        }
    }

    #[test]
    fn ending_session_clears_picture_state() {
        set_account_has_avatar(true);
        assert_eq!(ACCOUNT_HAS_AVATAR.with_borrow(|known| *known), Some(true));
        crate::support::session_scope::end();
        assert_eq!(ACCOUNT_HAS_AVATAR.with_borrow(|known| *known), None);
    }

    #[gtk::test]
    fn each_step_row_matches_state() {
        assert!(step_row(Item::Layout, false).is::<gtk::Button>());
        assert!(!step_row(Item::Layout, true).is::<gtk::Button>());
        assert!(!step_row(Item::Message, false).is::<gtk::Button>());
        let mut words = Vec::new();
        texts(&step_row(Item::Recovery, false), &mut words);
        assert_eq!(words, vec![catalog::checklist_label(Item::Recovery)]);
    }

    // Three of six steps done, at Home width. `BREVE_FIGURE_DIR` selects where it is written.
    #[test]
    #[ignore = "writes PNG files; run it to see the card"]
    fn render_checklist_figure() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        let card = sample(&[Item::Recovery, Item::Verify, Item::Conversation]);
        crate::home::figures::render(&card, 420, 300, &format!("{directory}/first-steps.png"));
    }

    #[test]
    fn only_actionable_step_shows_arrow() {
        assert_eq!(step_icon(true, true), Some("object-select-symbolic"));
        assert_eq!(step_icon(true, false), Some("object-select-symbolic"));
        assert_eq!(step_icon(false, true), Some("go-next-symbolic"));
        assert_eq!(step_icon(false, false), None);
    }

    #[gtk::test]
    fn same_steps_keep_card() {
        let card = new(Place::Home);
        let steps = [(Item::Recovery, false), (Item::Verify, true)];
        assert!(record_drawn(&card, Some(&steps)));
        assert!(!record_drawn(&card, Some(&steps)), "same steps redrawn");
        assert!(record_drawn(&card, Some(&steps[..1])));
        assert!(record_drawn(&card, None));
        assert!(!record_drawn(&card, None));
    }

    #[gtk::test]
    fn closed_card_hidden_and_empty() {
        let card = new(Place::Home);
        assert!(!card.is_visible());
        assert!(card.first_child().is_none());
    }
}
