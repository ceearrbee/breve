//! One-time tips: the one fact to know about a feature, shown when the user first meets it. Call
//! sites use [`maybe_show`].

use adw::prelude::*;

use crate::onboarding::card::{self, Card, CardSpec};
use crate::onboarding::catalog;
use crate::onboarding::state::{self, TipId};

const fn preferred_position(id: TipId) -> gtk::PositionType {
    match id {
        // The composer is at the bottom of the window and the card goes over it.
        TipId::RoomOpened | TipId::EncryptedRoom | TipId::SendFailed | TipId::DraftKept => {
            gtk::PositionType::Top
        }
        // Every other target is in a header or at the top of a list and the card goes below.
        TipId::ThreadOpened
        | TipId::WidgetsPanel
        | TipId::InviteArrived
        | TipId::KnockArrived
        | TipId::LongRoom
        | TipId::ModeratorPowers => gtk::PositionType::Bottom,
    }
}

/// Shows the tip for `id` beside its widget, once only. `view` is the conversation that raised the
/// tip and owns the widget. Only the encryption tip uses `encrypted_room`.
pub(crate) fn maybe_show(id: TipId, view: &crate::chat::ChatView, encrypted_room: bool) {
    if !due(id, encrypted_room) {
        return;
    }
    // With no widget, leave the tip unmarked and wait for one.
    if let Some(target) = view.tip_target(id) {
        maybe_show_at(id, &target, encrypted_room);
    }
}

fn due(id: TipId, encrypted_room: bool) -> bool {
    let ctx = state::TipContext {
        encrypted_room,
        running: crate::onboarding::running(),
    };
    state::should_show_tip(id, &state::decode_seen(&crate::settings::tips_seen()), &ctx)
}

// Shows the tip for `id` once beside `target`, for a place that isn't a conversation (buddy list,
// Home, a banner over the members). The tip stays unmarked if the target isn't on screen.
fn maybe_show_at(id: TipId, target: &gtk::Widget, encrypted_room: bool) {
    if !due(id, encrypted_room) || !target.is_mapped() || target.width() == 0 {
        return;
    }
    let target = target.clone();
    let card = build_card(id);
    card::attach(&card, &target, preferred_position(id));
    card.popover.popup();
    crate::onboarding::set_running(Some(state::Surface::Tips));
    arm_dismissal(&card, &target, std::rc::Rc::new(move || mark_seen(id)));
}

const READ_TIME: std::time::Duration = std::time::Duration::from_secs(3);

fn mark_seen(id: TipId) {
    let seen = state::decode_seen(&crate::settings::tips_seen());
    if let Some(next) = state::mark(&seen, id.as_key()) {
        crate::settings::set_tips_seen(&state::encode_seen(&next));
    }
}

type Waiting = (glib::WeakRef<gtk::Widget>, glib::SignalHandlerId);

thread_local! {
    // One waiting widget per tip. A new request replaces the old one and a list that binds many
    // rows keeps only one handler.
    static WAITING: std::cell::RefCell<Vec<(TipId, Waiting)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Shows the tip for `id` on the next main loop iteration or when `target` next maps. Use it for
/// widgets just made visible and list rows: a popover must not open in `bind`.
pub(crate) fn maybe_show_on_map(id: TipId, target: &gtk::Widget) {
    if !due(id, false) {
        return;
    }
    stop_waiting(id);
    let weak = target.downgrade();
    if target.is_mapped() {
        glib::idle_add_local_once(move || {
            if let Some(target) = weak.upgrade() {
                maybe_show_at(id, &target, false);
            }
        });
        return;
    }
    let handler = target.connect_map(move |target| {
        stop_waiting(id);
        maybe_show_on_map(id, target);
    });
    WAITING.with(|waiting| waiting.borrow_mut().push((id, (weak, handler))));
}

fn stop_waiting(id: TipId) {
    let old = WAITING.with(|waiting| {
        let mut waiting = waiting.borrow_mut();
        let index = waiting.iter().position(|(tip, _)| *tip == id)?;
        Some(waiting.swap_remove(index).1)
    });
    if let Some((weak, handler)) = old {
        if let Some(widget) = weak.upgrade() {
            widget.disconnect(handler);
        }
    }
}

type HeldCard = std::rc::Rc<std::cell::RefCell<Option<gtk::Popover>>>;

// Connects the ways a tip ends. "Close" and the tip's action mark it as read, but unmapping or
// destroying the target doesn't. After the read time, a tip still on screen counts as read. Each
// handler holds only the cell, which keeps a long-lived target such as the composer entry from
// keeping the card alive. A tip that a tab switch removed early shows again.
fn arm_dismissal(card: &Card, target: &gtk::Widget, read: std::rc::Rc<dyn Fn()>) {
    let held: HeldCard = std::rc::Rc::new(std::cell::RefCell::new(Some(card.popover.clone())));

    let on_forward = held.clone();
    let read_on_close = read.clone();
    card.forward.connect_clicked(move |_| {
        read_on_close();
        dismiss_held(&on_forward);
    });
    if let Some(action) = &card.action {
        let read_on_action = read.clone();
        action.connect_clicked(move |_| read_on_action());
    }
    let on_unmap = held.clone();
    target.connect_unmap(move |_| dismiss_held(&on_unmap));
    let on_time = std::rc::Rc::downgrade(&held);
    glib::timeout_add_local_once(READ_TIME, move || {
        if on_time
            .upgrade()
            .is_some_and(|held| held.borrow().is_some())
        {
            read();
        }
    });
    // If the target is destroyed while a card is still attached, GTK logs critical messages.
    crate::support::widgets::on_destroy(target, move || dismiss_held(&held));
}

// Removes the held card from the screen and releases it. A second call does nothing.
fn dismiss_held(held: &HeldCard) {
    let Some(popover) = held.borrow_mut().take() else {
        return;
    };
    dismiss(&popover);
}

// Safe to call twice: [`card::release`] accepts a card with no target.
fn dismiss(popover: &gtk::Popover) {
    card::release(popover);
    if crate::onboarding::running() == Some(state::Surface::Tips) {
        crate::onboarding::set_running(None);
    }
}

fn build_card(id: TipId) -> Card {
    let (body, action) = catalog::tip_copy(id);
    card::build(&CardSpec {
        title: catalog::tip_title(id),
        body,
        progress: None,
        dismiss: None,
        back: false,
        forward: gettextrs::gettext("Close"),
        action: action.map(|label| card::CardAction {
            label,
            action_name: Some(action_name(id)),
        }),
    })
}

const fn action_name(id: TipId) -> &'static str {
    match id {
        TipId::EncryptedRoom => "app.security",
        TipId::InviteArrived => "app.requests",
        _ => "",
    }
}

/// Clears every seen tip and walk-offer answer so they all show again. Used by the settings row.
pub(crate) fn reset() {
    crate::settings::set_tips_seen(&[]);
    crate::settings::set_walks_seen(&[]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::onboarding::state::ALL_TIPS;

    #[gtk::test]
    fn encryption_tip_has_security_button() {
        skip_without_gtk!();
        let card = build_card(TipId::EncryptedRoom);
        let named = card
            .popover
            .child()
            .is_some_and(|content| holds_action(&content, "app.security"));
        assert!(named, "verification button");
    }

    fn holds_action(widget: &gtk::Widget, action: &str) -> bool {
        if widget
            .downcast_ref::<gtk::Button>()
            .and_then(gtk::prelude::ActionableExt::action_name)
            .as_deref()
            == Some(action)
        {
            return true;
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            if holds_action(&current, action) {
                return true;
            }
            child = current.next_sibling();
        }
        false
    }

    #[gtk::test]
    fn every_tip_card_has_forward() {
        skip_without_gtk!();
        for tip in ALL_TIPS {
            let card = build_card(tip);
            assert!(
                !card.forward.label().unwrap_or_default().is_empty(),
                "{tip:?}"
            );
            assert!(card.back.is_none(), "{tip:?}");
            assert!(card.dismiss.is_none(), "{tip:?}");
        }
    }

    #[gtk::test]
    fn new_request_replaces_old_one() {
        skip_without_gtk!();
        let first = gtk::Button::new();
        let second = gtk::Button::new();
        maybe_show_on_map(TipId::ModeratorPowers, first.upcast_ref());
        maybe_show_on_map(TipId::ModeratorPowers, second.upcast_ref());
        let waiting = WAITING.with(|waiting| {
            waiting
                .borrow()
                .iter()
                .filter(|(tip, _)| *tip == TipId::ModeratorPowers)
                .count()
        });
        assert!(waiting <= 1, "{waiting} widgets wait for one tip");
        stop_waiting(TipId::ModeratorPowers);
    }

    #[gtk::test]
    fn dismissed_tip_leaves_no_ring() {
        skip_without_gtk!();
        let target = gtk::Button::new();
        let card = build_card(TipId::RoomOpened);
        card::attach(&card, &target, gtk::PositionType::Top);
        crate::onboarding::set_running(Some(state::Surface::Tips));
        dismiss(&card.popover);
        assert!(!target.has_css_class(card::RING_CLASS));
        assert!(crate::onboarding::running().is_none());
        dismiss(&card.popover);
    }

    // The target outlives the tip: the composer entry lives as long as the conversation.
    #[gtk::test]
    fn tip_freed_by_forward_click() {
        skip_without_gtk!();
        let target = gtk::Button::new();
        let card = build_card(TipId::RoomOpened);
        let weak = card.popover.downgrade();
        card::attach(&card, &target, gtk::PositionType::Top);
        arm_dismissal(&card, target.upcast_ref(), std::rc::Rc::new(|| {}));

        let forward = card.forward.clone();
        drop(card);
        assert!(weak.upgrade().is_some(), "card alive until dismissed");

        forward.emit_clicked();
        drop(forward);
        assert!(weak.upgrade().is_none(), "card freed");
    }

    #[gtk::test]
    fn only_close_marks_read() {
        skip_without_gtk!();
        let reads = std::rc::Rc::new(std::cell::Cell::new(0_u32));
        let counter = || {
            let reads = reads.clone();
            std::rc::Rc::new(move || reads.set(reads.get() + 1)) as std::rc::Rc<dyn Fn()>
        };

        let target = gtk::Button::new();
        let card = build_card(TipId::LongRoom);
        card::attach(&card, &target, gtk::PositionType::Top);
        arm_dismissal(&card, target.upcast_ref(), counter());
        drop(card);
        drop(target);
        assert_eq!(reads.get(), 0, "it shows again");

        let target = gtk::Button::new();
        let card = build_card(TipId::LongRoom);
        card::attach(&card, &target, gtk::PositionType::Top);
        arm_dismissal(&card, target.upcast_ref(), counter());
        card.forward.emit_clicked();
        assert_eq!(reads.get(), 1);
    }

    // A popover still parented when its target is destroyed makes GTK log critical messages.
    #[gtk::test]
    fn destroyed_target_removes_its_tip() {
        skip_without_gtk!();
        let target = gtk::Button::new();
        let card = build_card(TipId::RoomOpened);
        let weak = card.popover.downgrade();
        card::attach(&card, &target, gtk::PositionType::Top);
        arm_dismissal(&card, target.upcast_ref(), std::rc::Rc::new(|| {}));
        drop(card);

        drop(target);
        assert!(weak.upgrade().is_none(), "card freed");
    }

    #[test]
    fn tip_action_name_matches_button() {
        for tip in ALL_TIPS {
            let named = !action_name(tip).is_empty();
            assert_eq!(named, catalog::tip_copy(tip).1.is_some(), "{tip:?}");
        }
    }

    #[test]
    fn every_tip_has_valid_position() {
        for tip in ALL_TIPS {
            let position = preferred_position(tip);
            assert!(position != gtk::PositionType::Left, "{tip:?}");
        }
    }
}
