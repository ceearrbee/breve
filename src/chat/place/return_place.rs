//! Way back after the timeline opens at a message (pin, search result, file).
//! The row stays marked for a few seconds. [`Trip`] has the rules.

use std::time::Duration;

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::Place;
use crate::chat::ChatView;
use crate::support::widgets::SetClass;

const LANDED: &str = "landed";
const MARK_FOR: Duration = Duration::from_secs(4);

#[derive(Debug, Default, Clone, PartialEq)]
pub(in crate::chat) struct Trip {
    target: Option<String>,
    from: Option<Place>,
    landed: bool,
    kept: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::chat) struct Pills {
    pub(in crate::chat) back: bool,
    pub(in crate::chat) newest: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(in crate::chat) enum Back {
    Newest,
    Event { event_id: String, offset: f64 },
}

impl Trip {
    /// A second jump while one is open keeps the first place, as the user was there before both.
    pub(in crate::chat) fn start(&mut self, target: &str, from: Option<Place>) {
        if self.target.is_none() {
            self.from = from;
        }
        if self.target.as_deref() != Some(target) {
            if self.landed {
                self.kept.clone_from(&self.target);
            }
            self.landed = false;
        }
        self.target = Some(target.to_owned());
    }

    pub(in crate::chat) fn is_to(&self, event_id: &str) -> bool {
        self.target.as_deref() == Some(event_id)
    }

    pub(in crate::chat) fn is_open(&self) -> bool {
        self.target.is_some()
    }

    pub(in crate::chat) fn land(&mut self, event_id: &str) -> bool {
        let hit = self.target.as_deref() == Some(event_id);
        self.landed |= hit;
        if hit {
            self.kept = None;
        }
        hit
    }

    /// A place at the trip's message, or at the bottom, needs no way back.
    pub(in crate::chat) fn pills(&self, at_bottom: bool) -> Pills {
        let open = self.is_open();
        let back = open
            && matches!(&self.from, Some(Place::At { event_id, .. })
                if self.target.as_deref() != Some(event_id.as_str()));
        Pills {
            back,
            newest: open && !at_bottom,
        }
    }

    pub(in crate::chat) fn should_end(&self, at_bottom: bool) -> bool {
        let pills = self.pills(at_bottom);
        self.landed && !pills.back && !pills.newest
    }

    pub(in crate::chat) fn back(&mut self) -> Back {
        match std::mem::take(self).from {
            Some(Place::At { event_id, offset }) => Back::Event { event_id, offset },
            _ => Back::Newest,
        }
    }

    pub(in crate::chat) fn end(&mut self) {
        *self = Self::default();
    }

    /// Called when a jump with no message (a date jump) follows the jump to `event_id`. The trip
    /// counts as landed and ends where no pill shows. A trip to another message stays.
    pub(in crate::chat) fn settle(&mut self, event_id: &str) {
        if self.target.as_deref() == Some(event_id) {
            self.landed = true;
        }
    }

    /// A leg to `event_id` ended short. The trip goes back to an earlier leg that landed, else
    /// ends. A trip to another message stays.
    pub(in crate::chat) fn end_for(&mut self, event_id: &str) {
        if self.target.as_deref() != Some(event_id) {
            return;
        }
        match self.kept.take() {
            Some(kept) => {
                self.target = Some(kept);
                self.landed = true;
            }
            None => self.end(),
        }
    }
}

impl ChatView {
    pub(in crate::chat) fn setup_return_pills(&self) {
        let imp = self.imp();
        imp.return_back
            .connect_clicked(weak!(self as view, move |_| view.go_back_to_place()));
        imp.return_newest
            .connect_clicked(weak!(self as view, move |_| view.go_to_newest()));
    }

    /// Opens at `event_id`, walking back if needed, and keeps the way back. Returns whether shown.
    pub(crate) fn open_at_message(&self, event_id: &str) -> bool {
        let from = self.current_place();
        self.imp()
            .scroll
            .return_trip
            .borrow_mut()
            .start(event_id, from);
        let shown = self.jump_to_event_walking(event_id);
        // The scroll applies at the next layout, and the timeline still reads as at the end.
        // Ending the trip now would hide Go to Newest. After that layout, a trip that needs
        // no pill ends, even where nothing moved.
        self.style_return_pills(false);
        self.settle_trip_after_layout(event_id);
        shown
    }

    /// After the next layout, shows the trip's pills and ends it where it needs none. A view out of
    /// sight keeps a stale position, and a later trip settles itself.
    pub(in crate::chat) fn settle_trip_after_layout(&self, event_id: &str) {
        let target = event_id.to_owned();
        let first = std::cell::Cell::new(true);
        self.add_tick_callback(move |view, _| {
            if first.replace(false) {
                return glib::ControlFlow::Continue;
            }
            let ours = view.imp().scroll.return_trip.borrow().is_to(&target);
            if ours && view.is_mapped() {
                view.show_return_pills();
            }
            glib::ControlFlow::Break
        });
    }

    pub(in crate::chat) fn landed_at(&self, event_id: &str) {
        if self.imp().scroll.return_trip.borrow_mut().land(event_id) {
            self.mark_landing(event_id);
        }
    }

    pub(in crate::chat) fn end_walk(&self) {
        self.stop_walk();
        self.imp().scroll.return_trip.borrow_mut().end();
        self.show_return_pills();
    }

    pub(in crate::chat) fn settle_trip_to(&self, event_id: &str) {
        self.imp().scroll.return_trip.borrow_mut().settle(event_id);
        self.show_return_pills();
    }

    pub(in crate::chat) fn end_trip_to(&self, event_id: &str) {
        self.imp().scroll.return_trip.borrow_mut().end_for(event_id);
        self.show_return_pills();
    }

    pub(in crate::chat) fn show_return_pills(&self) {
        self.style_return_pills(true);
    }

    fn style_return_pills(&self, may_end: bool) {
        let imp = self.imp();
        let at_bottom = self.at_bottom();
        let pills = {
            let mut trip = imp.scroll.return_trip.borrow_mut();
            if may_end && trip.should_end(at_bottom) {
                trip.end();
            }
            trip.pills(at_bottom)
        };
        let newest = pills.newest || self.is_focused();
        imp.return_back.set_visible(pills.back);
        imp.return_newest.set_visible(newest);
        imp.return_revealer.set_reveal_child(pills.back || newest);
        if newest {
            imp.jump_revealer.set_reveal_child(false);
        }
    }

    pub(in crate::chat) fn go_back_to_place(&self) {
        crate::support::generation::start_open();
        self.stop_walk();
        let back = self.imp().scroll.return_trip.borrow_mut().back();
        self.show_return_pills();
        let place = match &back {
            Back::Newest => None,
            Back::Event { event_id, offset } => Some(Place::At {
                event_id: event_id.clone(),
                offset: *offset,
            }),
        };
        if self.leave_focus(place) {
            return;
        }
        match back {
            Back::Newest => self.animate_jump_to_latest(),
            Back::Event { event_id, offset } => {
                let read = &self.imp().read;
                read.pending_place.replace(Some((event_id.clone(), offset)));
                self.try_restore_place();
                if read.pending_place.take().is_some() {
                    self.walk_to_place(&event_id);
                }
            }
        }
    }

    pub(in crate::chat) fn go_to_newest(&self) {
        crate::support::generation::start_open();
        self.imp().scroll.return_trip.borrow_mut().end();
        self.show_return_pills();
        if self.leave_focus(None) {
            return;
        }
        self.animate_jump_to_latest();
    }

    // The mark belongs to the message, so rows gain or lose the class on bind. Each ends only
    // itself.
    fn mark_landing(&self, event_id: &str) {
        let serial = self
            .imp()
            .scroll
            .landing
            .borrow_mut()
            .set(event_id, std::time::Instant::now());
        self.mark_landed_rows();
        let view = self.downgrade();
        glib::timeout_add_local_once(MARK_FOR, move || {
            if let Some(view) = view.upgrade() {
                if view.imp().scroll.landing.borrow_mut().clear_if(serial) {
                    view.mark_landed_rows();
                }
            }
        });
    }

    fn mark_landed_rows(&self) {
        let list = self.imp().timeline_list.get();
        for row in crate::chat::unread_jump::realized_rows(list.upcast_ref()) {
            let item = row.imp().bound_item.borrow().clone();
            match item {
                Some(item) => self.mark_landed(&row, &item),
                None => row.remove_css_class(LANDED),
            }
        }
    }

    pub(in crate::chat) fn mark_landed(
        &self,
        row: &crate::chat::row::ChatRow,
        item: &crate::models::TimelineItemObject,
    ) {
        let marked = self
            .imp()
            .scroll
            .landing
            .borrow()
            .marks(|id| item.has_event_id(id), std::time::Instant::now());
        row.set_class(LANDED, marked);
    }
}

pub(in crate::chat) fn unmark_landed(row: &crate::chat::row::ChatRow) {
    row.remove_css_class(LANDED);
}

/// Marked message and expiry. A new mark replaces the old one, and only its own timeout ends it.
#[derive(Debug, Default)]
pub(in crate::chat) struct Landing {
    mark: Option<(String, std::time::Instant)>,
    serial: u64,
}

impl Landing {
    pub(in crate::chat) fn set(&mut self, event_id: &str, now: std::time::Instant) -> u64 {
        self.serial = self.serial.wrapping_add(1);
        self.mark = Some((event_id.to_owned(), now + MARK_FOR));
        self.serial
    }

    pub(in crate::chat) fn clear_if(&mut self, serial: u64) -> bool {
        if self.serial != serial || self.mark.is_none() {
            return false;
        }
        self.mark = None;
        true
    }

    pub(in crate::chat) fn marks(
        &self,
        is: impl Fn(&str) -> bool,
        now: std::time::Instant,
    ) -> bool {
        self.mark
            .as_ref()
            .is_some_and(|(id, until)| now < *until && is(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(event_id: &str) -> Place {
        Place::At {
            event_id: event_id.to_owned(),
            offset: 12.0,
        }
    }

    #[test]
    fn mark_expires_stale_clear_ignored() {
        let now = std::time::Instant::now();
        let mut landing = Landing::default();
        assert!(!landing.marks(|_| true, now), "no mark at first");
        let first = landing.set("$a", now);
        assert!(landing.marks(|id| id == "$a", now));
        assert!(!landing.marks(|id| id == "$b", now));
        assert!(
            !landing.marks(|id| id == "$a", now + MARK_FOR),
            "the time ends it"
        );
        let second = landing.set("$b", now);
        assert!(!landing.clear_if(first), "new mark kept");
        assert!(landing.marks(|id| id == "$b", now));
        assert!(landing.clear_if(second));
        assert!(!landing.marks(|_| true, now));
        assert!(!landing.clear_if(second), "one end only");
    }

    #[test]
    fn no_trip_shows_no_pill() {
        let trip = Trip::default();
        assert_eq!(
            trip.pills(false),
            Pills {
                back: false,
                newest: false
            }
        );
        assert!(!trip.should_end(false), "nothing to end");
    }

    #[test]
    fn place_trip_offers_both_ways() {
        let mut trip = Trip::default();
        trip.start("$pin", Some(at("$read")));
        assert_eq!(
            trip.pills(false),
            Pills {
                back: true,
                newest: true
            }
        );
        assert_eq!(
            trip.back(),
            Back::Event {
                event_id: "$read".to_owned(),
                offset: 12.0
            }
        );
        assert!(!trip.is_open(), "trip ends");
    }

    #[test]
    fn bottom_trip_returns_to_newest() {
        for from in [Some(Place::Bottom), None] {
            let mut trip = Trip::default();
            trip.start("$pin", from);
            assert!(!trip.pills(false).back, "Go to Newest is the way back");
            assert!(trip.pills(false).newest);
            assert_eq!(trip.back(), Back::Newest);
        }
    }

    #[test]
    fn second_jump_returns_to_origin() {
        let mut trip = Trip::default();
        trip.start("$one", Some(at("$read")));
        trip.start("$two", Some(at("$one")));
        assert!(!trip.land("$one"), "stale target");
        assert!(trip.land("$two"));
        assert!(matches!(trip.back(), Back::Event { event_id, .. } if event_id == "$read"));
    }

    #[test]
    fn jump_retry_reuses_landing_place() {
        let mut trip = Trip::default();
        trip.start("$pin", Some(at("$read")));
        assert!(trip.land("$pin"));
        trip.start("$pin", Some(at("$pin")));
        assert!(trip.pills(false).back, "origin kept");
        assert!(!trip.should_end(true), "Back still shows");
    }

    #[test]
    fn own_place_jump_no_back() {
        let mut trip = Trip::default();
        trip.start("$pin", Some(at("$pin")));
        assert!(!trip.pills(false).back);
    }

    #[test]
    fn landed_trip_ends_without_back() {
        let mut trip = Trip::default();
        trip.start("$pin", Some(Place::Bottom));
        assert!(!trip.should_end(true), "not before it lands");
        assert!(trip.land("$pin"));
        assert!(!trip.should_end(false), "Go to Newest shows");
        assert!(trip.should_end(true));
        trip.end();
        assert_eq!(trip, Trip::default());
    }

    #[test]
    fn short_walk_ends_own_trip() {
        let mut trip = Trip::default();
        trip.start("$pin", Some(at("$read")));
        trip.end_for("$other");
        assert!(trip.is_open(), "other message");
        trip.end_for("$pin");
        assert_eq!(trip, Trip::default());
    }

    #[test]
    fn short_second_leg_leaves_trip_open() {
        let mut trip = Trip::default();
        trip.start("$a", Some(at("$read")));
        assert!(trip.land("$a"));
        trip.start("$b", Some(at("$a")));
        trip.end_for("$b");
        assert!(trip.is_open(), "trip to $a ended");
        assert!(!trip.land("$b"), "short leg");
        assert!(trip.pills(false).back, "Return to Previous Position went");
        assert!(!trip.should_end(true), "Back still shows");
        assert!(matches!(trip.back(), Back::Event { event_id, .. } if event_id == "$read"));
    }

    #[test]
    fn landingless_short_leg_ends_trip() {
        let mut trip = Trip::default();
        trip.start("$a", Some(at("$read")));
        trip.start("$b", Some(at("$read")));
        trip.end_for("$b");
        assert_eq!(trip, Trip::default());
        trip.start("$a", Some(at("$read")));
        assert!(trip.land("$a"));
        trip.start("$b", None);
        assert!(trip.land("$b"));
        trip.start("$c", None);
        trip.end_for("$c");
        assert!(trip.land("$b"), "returns to last leg");
    }

    #[test]
    fn settled_trip_ends_at_bottom() {
        let mut trip = Trip::default();
        trip.start("$m", Some(Place::Bottom));
        trip.settle("$other");
        assert!(!trip.should_end(true), "another walk settled it");
        trip.settle("$m");
        assert!(!trip.should_end(false), "Go to Newest shows");
        assert!(trip.should_end(true));
    }

    #[test]
    fn landing_elsewhere_marks_nothing() {
        let mut trip = Trip::default();
        assert!(!trip.land("$a"), "no trip");
        trip.start("$pin", None);
        assert!(!trip.land("$other"));
        assert!(!trip.should_end(true));
    }
}
