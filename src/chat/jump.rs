//! Jump to a date (`/jumptodate`, Go to Date). The homeserver returns the first event of that
//! day ([`crate::matrix::event_at`]), and the jump pages back until its row loads, up to a limit.

use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::ChatView;
use crate::matrix::{JumpResult, TimelineCommand};
use crate::models::{ItemKind, TimelineItemObject};

const MAX_PAGES: u8 = 12;

// Higher than `MAX_PAGES`, as a search hit can be far back and the user chose it.
const MESSAGE_PAGES: u8 = 40;

const PAGE_WAIT_MS: u64 = 700;

impl ChatView {
    /// Jumps to the first event of the local day `date` (`YYYY-MM-DD`), and failures show a toast.
    pub(super) fn jump_to_date(&self, date: &str) {
        let now_ms = u64::try_from(glib::DateTime::now_utc().map_or(0, |now| now.to_unix()))
            .unwrap_or(0)
            .saturating_mul(1000);
        let ts_ms = match crate::support::time::local_date_start_ms(date, now_ms) {
            Ok(ts_ms) => ts_ms,
            Err(problem) => {
                self.toast(&problem.message());
                return;
            }
        };
        self.jump_to_moment(ts_ms, shown_date(date));
    }

    /// Opens at the first event at or after `ts_ms`, and `shown` names the moment in the notice.
    pub(crate) fn jump_to_moment(&self, ts_ms: u64, shown: String) {
        let Some(room) = self
            .imp()
            .room
            .borrow()
            .clone()
            .and_then(|room| room.room())
        else {
            return;
        };
        let stamp = crate::support::generation::start_open();
        // Snapshot the generation, as the view can switch rooms before the answer arrives.
        let generation = self.imp().timeline_generation.current();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::event_at(&room, ts_ms).await },
            move |view, result| {
                view.date_found(result, shown, generation, stamp);
            },
        );
    }

    // Returns whether it acted. A newer open or another timeline makes the answer stale.
    fn date_found(&self, result: JumpResult, shown: String, generation: u64, stamp: u64) -> bool {
        if !self.imp().timeline_generation.is_current(generation)
            || !crate::support::generation::is_latest_open(stamp)
        {
            return false;
        }
        match result {
            // A focused view has no older history, so open a new one at the day's first event.
            JumpResult::Event(event_id) if self.is_focused() && self.can_focus() => {
                self.open_focused(&event_id);
            }
            JumpResult::Event(event_id) => {
                self.walk_back_to_event(event_id, MAX_PAGES, Landing::Date(shown), stamp);
            }
            JumpResult::NoEvent => self.toast(
                &gettextrs::gettext("No message on {date} or after it").replace("{date}", &shown),
            ),
            JumpResult::Unsupported => {
                self.toast(&gettextrs::gettext("Your homeserver can't look up a date"));
            }
            JumpResult::Failed => {
                self.toast(&gettextrs::gettext(
                    "Breve can't look up the date now. Try again",
                ));
            }
        }
        true
    }

    /// Scrolls to `event_id`, walking back through history if needed. Returns whether the row is on
    /// screen. Retries get `false` until the walk ends. Expands a collapsed leader.
    pub(crate) fn jump_to_event_walking(&self, event_id: &str) -> bool {
        self.jump_walking(event_id, Landing::Message)
    }

    /// Like [`Self::jump_to_event_walking`], but a collapsed leader stays collapsed.
    pub(crate) fn walk_to_place(&self, event_id: &str) -> bool {
        self.jump_walking(event_id, Landing::Place)
    }

    pub(super) fn walk_to_message(&self, event_id: &str) {
        let stamp = crate::support::generation::latest_open();
        self.walk_back_to_event(event_id.to_owned(), MESSAGE_PAGES, Landing::Message, stamp);
    }

    pub(super) fn walking_to_place(&self) -> bool {
        self.imp()
            .scroll
            .event_walk
            .borrow()
            .as_ref()
            .is_some_and(|walk| walk.landing == Landing::Place)
    }

    pub(super) fn stop_walk(&self) {
        self.imp().scroll.event_walk.replace(None);
    }

    #[cfg(test)]
    pub(crate) fn walking_to(&self) -> Option<String> {
        self.imp()
            .scroll
            .event_walk
            .borrow()
            .as_ref()
            .map(|walk| walk.event_id.clone())
    }

    fn jump_walking(&self, event_id: &str, landing: Landing) -> bool {
        if self.scroll_to_event(event_id, landing.expands_leader()) {
            // A walk to an older target doesn't move the timeline away from it.
            self.stop_walk();
            self.landed_at(event_id);
            return true;
        }
        let route = crate::domain::jump_route::route(
            false,
            crate::domain::jump_route::Target {
                hidden: self.hidden_kind(event_id).is_some(),
                message: landing == Landing::Message,
                can_focus: self.can_focus(),
            },
        );
        if route == crate::domain::jump_route::Route::Focus {
            self.stop_walk();
            self.open_focused(event_id);
            return false;
        }
        let stamp = crate::support::generation::latest_open();
        self.walk_back_to_event(event_id.to_owned(), MESSAGE_PAGES, landing, stamp);
        false
    }

    // Loads one older page per miss and gives up after `remaining`. It ends with its timeline,
    // an open newer than `stamp` or a new target. A repeat target keeps the larger budget.
    fn walk_back_to_event(&self, event_id: String, remaining: u8, landing: Landing, stamp: u64) {
        let replaced = {
            let mut walking = self.imp().scroll.event_walk.borrow_mut();
            if let Some(running) = walking
                .as_mut()
                .filter(|running| running.event_id == event_id)
            {
                running.landing = landing;
                running.stamp = stamp;
                running.remaining = running.remaining.max(remaining);
                return;
            }
            walking.take()
        };
        // A date names no message. The trip to the message the old walk looked for ends
        // where the timeline goes, and Back hides at the bottom.
        if let Some(old) = replaced.filter(|old| replaces_trip(&old.landing, &landing)) {
            self.settle_trip_to(&old.event_id);
        }
        let serial = self.imp().scroll.walk_serial.bump();
        self.imp().scroll.event_walk.replace(Some(Walk {
            event_id,
            landing,
            serial,
            stamp,
            remaining,
        }));
        self.walk_back_step(serial);
    }

    fn walk_of(&self, serial: u64) -> Option<Walk> {
        self.imp()
            .scroll
            .event_walk
            .borrow()
            .clone()
            .filter(|walk| walk.serial == serial)
    }

    fn finish_walk(&self, event_id: &str, toast: Option<String>) {
        self.stop_walk();
        self.end_trip_to(event_id);
        if let Some(notice) = toast {
            self.toast(&notice);
        }
    }

    // A saved place (`Landing::Place`) stays silent when the target is missing or hidden.
    fn handle_step(&self, step: Step, event_id: &str, landing: &Landing) -> bool {
        match step {
            Step::Land => {
                self.stop_walk();
                self.landed_at(event_id);
                self.settle_trip_after_layout(event_id);
            }
            Step::Hidden(kind) => {
                self.stop_walk();
                let moved = match landing {
                    Landing::Date(_) => self.scroll_near_hidden(event_id, false),
                    Landing::Place => self.scroll_near_hidden(event_id, true),
                    Landing::Message => false,
                };
                if !moved {
                    self.end_trip_to(event_id);
                    if *landing != Landing::Place {
                        self.toast(&landing.not_shown_notice(kind));
                    }
                }
            }
            Step::Missing => {
                let toast = (*landing != Landing::Place).then(|| landing.not_found());
                self.finish_walk(event_id, toast);
            }
            Step::Walk => return false,
        }
        true
    }

    fn walk_back_step(&self, serial: u64) {
        // A new timeline clears the old walk (`drop_log`), so this step does nothing. A walk to
        // a newer target, or a new walk to the same one, has its own serial.
        let Some(walk) = self.walk_of(serial) else {
            return;
        };
        let Walk {
            event_id,
            landing,
            stamp,
            remaining,
            ..
        } = walk;
        if !crate::support::generation::is_latest_open(stamp) {
            self.finish_walk(&event_id, None);
            if landing == Landing::Place && !self.on_screen() {
                let generation = self.imp().timeline_generation.current();
                self.imp()
                    .trim
                    .resume_walk
                    .replace(Some((event_id, generation)));
            }
            return;
        }
        let shown = if matches!(landing, Landing::Date(_)) {
            self.scroll_to_shown(&event_id)
        } else {
            self.scroll_to_event(&event_id, landing.expands_leader())
        };
        let hidden = if shown {
            None
        } else {
            self.hidden_kind(&event_id)
        };
        let reached_start = self
            .imp()
            .log
            .get()
            .is_some_and(crate::models::TimelineLog::reached_start);
        if self.handle_step(step_for(shown, hidden, reached_start), &event_id, &landing) {
            return;
        }
        if remaining == 0 {
            self.finish_walk(&event_id, Some(landing.too_old()));
            return;
        }
        if let Some(running) = self
            .imp()
            .scroll
            .event_walk
            .borrow_mut()
            .as_mut()
            .filter(|running| running.serial == serial)
        {
            running.remaining = remaining - 1;
        }
        self.send_command(TimelineCommand::Paginate);
        glib::timeout_add_local_once(
            std::time::Duration::from_millis(PAGE_WAIT_MS),
            weak!(self as view, move || view.walk_back_step(serial)),
        );
    }
}

impl ChatView {
    pub(super) fn scroll_to_shown(&self, event_id: &str) -> bool {
        self.flush_pending_filter();
        let Some((position, _)) = self.loaded_event(event_id) else {
            return false;
        };
        self.scroll_to_position(position);
        true
    }

    /// Scrolls to the collapsed leader of the hidden row `event_id`, else the next visible row.
    /// With `before` (saved positions), the nearest visible row before it, else after.
    pub(super) fn scroll_near_hidden(&self, event_id: &str, before: bool) -> bool {
        let (Some(log), Some(list)) = (self.imp().log.get(), self.imp().timeline_list.model())
        else {
            return false;
        };
        let Some((at, _)) = log.row_of(event_id) else {
            return false;
        };
        let leader = if before {
            None
        } else {
            log.collapsed_leader(at)
        };
        let store = log.model();
        // The rows of a joined earlier room come first in the list.
        let offset = (0..list.n_items())
            .find(|&i| {
                list.item(i)
                    .and_downcast::<TimelineItemObject>()
                    .is_none_or(|item| !item.earlier())
            })
            .unwrap_or(list.n_items());
        let mut shown = Vec::new();
        for index in 0..store.n_items() {
            let row = store.item(index);
            let next = u32::try_from(shown.len()).unwrap_or(u32::MAX);
            if row.is_some() && row == list.item(offset.saturating_add(next)) {
                shown.push(index as usize);
            }
        }
        let Some(position) = landing_in(&shown, at, leader, before)
            .and_then(|position| u32::try_from(position).ok())
            .map(|position| position.saturating_add(offset))
        else {
            return false;
        };
        self.scroll_to_position(position);
        true
    }
}

// Index into `shown` (store indices of visible rows) where a jump to the hidden row `at` stops.
// `leader` hides it. With `before`, stops on the nearest row before `at`, else after it.
fn landing_in(shown: &[usize], at: usize, leader: Option<usize>, before: bool) -> Option<usize> {
    let after = |from: usize| shown.iter().position(|&index| index >= from);
    if before {
        return shown
            .iter()
            .rposition(|&index| index < at)
            .or_else(|| after(at + 1));
    }
    after(leader.unwrap_or(at + 1))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Land,
    Walk,
    Hidden(ItemKind),
    // Timeline reached its first row without the target, so no older page has it.
    Missing,
}

// `shown`: the target is on screen now. `hidden`: it's loaded with a kind the timeline doesn't
// show. `reached_start`: the timeline has its first row.
fn step_for(shown: bool, hidden: Option<ItemKind>, reached_start: bool) -> Step {
    match (shown, hidden, reached_start) {
        (true, _, _) => Step::Land,
        (false, Some(kind), _) => Step::Hidden(kind),
        (false, None, true) => Step::Missing,
        (false, None, false) => Step::Walk,
    }
}

fn kind_hidden_notice(kind: ItemKind) -> String {
    if kind == ItemKind::Technical {
        gettextrs::gettext(
            "This room hides that type of event. Show it under Look and Reading in Room Settings.",
        )
    } else {
        gettextrs::gettext("That event isn't shown in this conversation.")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Landing {
    Date(String),
    Message,
    Place,
}

impl Landing {
    // A date names no event and a saved place keeps its collapse. Only `Message` expands.
    fn expands_leader(&self) -> bool {
        matches!(self, Self::Message)
    }

    fn too_old(&self) -> String {
        match self {
            Self::Date(_) => gettextrs::gettext(
                "Messages from that date aren't loaded yet. Scroll up to load older history.",
            ),
            Self::Message | Self::Place => gettextrs::gettext(
                "Breve couldn't reach that message. Scroll up to get older messages.",
            ),
        }
    }

    fn not_found(&self) -> String {
        match self {
            Self::Date(_) => gettextrs::gettext("Breve couldn't find a message for that date."),
            Self::Message | Self::Place => {
                gettextrs::gettext("Breve couldn't find that message in this conversation.")
            }
        }
    }

    fn not_shown_notice(&self, kind: ItemKind) -> String {
        match self {
            Self::Date(shown) => {
                gettextrs::gettext("No messages on or after {date}").replace("{date}", shown)
            }
            Self::Message | Self::Place => kind_hidden_notice(kind),
        }
    }
}

fn shown_date(date: &str) -> String {
    let mut parts = date.splitn(3, '-').map(str::parse::<i32>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day))) =
        (parts.next(), parts.next(), parts.next())
    else {
        return date.to_owned();
    };
    glib::DateTime::from_local(year, month, day, 0, 0, 0.0)
        .and_then(|time| time.format("%x"))
        .map_or_else(|_| date.to_owned(), |text| text.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Walk {
    pub(crate) event_id: String,
    landing: Landing,
    serial: u64,
    stamp: u64,
    remaining: u8,
}

// A date walk ends the trip of the message walk it replaces.
fn replaces_trip(old: &Landing, new: &Landing) -> bool {
    matches!(old, Landing::Message) && matches!(new, Landing::Date(_))
}

#[cfg(test)]
mod tests;
