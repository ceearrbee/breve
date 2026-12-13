//! Message search results: one group per day, a row per hit with sender, room and time.

use std::rc::Rc;

use adw::prelude::*;

use crate::matrix::{SearchHit, SearchOrder};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HitAction {
    Open,
    Quote,
}

pub(crate) type OnHit = Rc<dyn Fn(HitAction, &SearchHit, &str)>;

/// Groups `hits`, already in `order`, one group per day with the day as heading. Best Match gets
/// one group with no heading. Its hits aren't in day order.
pub(super) fn groups(
    hits: &[SearchHit],
    order: SearchOrder,
) -> Vec<(Option<String>, Vec<SearchHit>)> {
    if order == SearchOrder::BestMatch {
        return if hits.is_empty() {
            Vec::new()
        } else {
            vec![(None, hits.to_vec())]
        };
    }
    let mut groups: Vec<(String, Option<String>, Vec<SearchHit>)> = Vec::new();
    for hit in hits {
        let key = crate::support::time::day_key(hit.timestamp_ms);
        match groups.last_mut() {
            Some((last, _, members)) if *last == key => members.push(hit.clone()),
            _ => groups.push((
                key,
                Some(crate::support::time::day_heading(hit.timestamp_ms)),
                vec![hit.clone()],
            )),
        }
    }
    groups
        .into_iter()
        .map(|(_, heading, members)| (heading, members))
        .collect()
}

/// Whether the row built for `built` can still show `now`, a hit for the same message and sender.
/// Compares only what the row shows or opens. Result position and edit time aren't shown.
pub(super) fn same_row(built: &SearchHit, now: &SearchHit) -> bool {
    built.room_id == now.room_id
        && built.body == now.body
        && built.action == now.action
        && built.timestamp_ms == now.timestamp_ms
        && built.sender_name == now.sender_name
        && built.thread_root == now.thread_root
}

pub(super) fn row_title(sender: &str, room: Option<&str>) -> String {
    match room.filter(|room| !room.is_empty()) {
        Some(room) => format!("{sender} · {room}"),
        None => sender.to_owned(),
    }
}

/// Each sender once, in the order of their first hit.
pub(super) fn distinct_senders(hits: &[SearchHit]) -> Vec<String> {
    let mut senders: Vec<String> = Vec::new();
    for hit in hits {
        if !senders.contains(&hit.sender) {
            senders.push(hit.sender.clone());
        }
    }
    senders
}

pub(super) fn of_sender(hits: &[SearchHit], sender: Option<&str>) -> Vec<SearchHit> {
    hits.iter()
        .filter(|hit| sender.is_none_or(|sender| hit.sender == sender))
        .cloned()
        .collect()
}

/// Sender name from the homeserver, else the name this device knows, else the ID's local part.
pub(super) fn sender_name(hit: &SearchHit) -> String {
    hit.sender_name
        .clone()
        .or_else(|| crate::matrix::user_display_name(&hit.sender))
        .unwrap_or_else(|| local_part(&hit.sender).to_owned())
}

pub(super) use crate::domain::matrix_uri::localpart as local_part;

pub(super) fn row(
    window: &adw::Dialog,
    hit: &SearchHit,
    order: SearchOrder,
    on_hit: &OnHit,
) -> adw::ActionRow {
    let room = crate::matrix::room_display_name(&hit.room_id);
    let sender = sender_name(hit);
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&row_title(
            &sender,
            room.as_deref(),
        )))
        .subtitle(glib::markup_escape_text(&hit.line(&sender)))
        .subtitle_lines(2)
        .activatable(true)
        .build();
    let time = gtk::Label::new(Some(&crate::search_history::found::row_time(
        hit.timestamp_ms,
        order,
    )));
    time.add_css_class("dimmed");
    time.add_css_class("numeric");
    row.add_suffix(&time);
    row.add_suffix(&hit_menu(window, hit, &sender, on_hit));
    let hit = hit.clone();
    row.connect_activated(glib::clone!(
        #[weak]
        window,
        #[strong]
        on_hit,
        move |_| run_after_close(&window, &on_hit, HitAction::Open, &hit, &sender)
    ));
    row
}

// The room takes focus only after the dialog returns it, which jumping to a message and quoting
// need.
fn run_after_close(
    window: &adw::Dialog,
    on_hit: &OnHit,
    action: HitAction,
    hit: &SearchHit,
    sender: &str,
) {
    window.close();
    let on_hit = Rc::clone(on_hit);
    let hit = hit.clone();
    let sender = sender.to_owned();
    glib::idle_add_local_once(move || on_hit(action, &hit, &sender));
}

fn hit_menu(
    window: &adw::Dialog,
    hit: &SearchHit,
    sender: &str,
    on_hit: &OnHit,
) -> gtk::MenuButton {
    let quote = gtk::Button::with_label(&gettextrs::gettext("Quote"));
    let copy = gtk::Button::with_label(&gettextrs::gettext("Copy Text"));
    let items = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for button in [&quote, &copy] {
        button.add_css_class("flat");
        if let Some(label) = button.child().and_downcast::<gtk::Label>() {
            label.set_xalign(0.0);
        }
        items.append(button);
    }
    let popover = gtk::Popover::new();
    popover.add_css_class("menu");
    popover.set_child(Some(&items));
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .valign(gtk::Align::Center)
        .tooltip_text(gettextrs::gettext("Message menu"))
        .popover(&popover)
        .build();
    menu.add_css_class("flat");
    menu.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Message menu",
    ))]);
    let (hit_q, sender_q) = (hit.clone(), sender.to_owned());
    quote.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        popover,
        #[strong]
        on_hit,
        move |_| {
            popover.popdown();
            run_after_close(&window, &on_hit, HitAction::Quote, &hit_q, &sender_q);
        }
    ));
    let body = hit.line(sender);
    copy.connect_clicked(weak!(popover, move |button| {
        popover.popdown();
        button.clipboard().set_text(&body);
        crate::support::widgets::toast_near(button, &gettextrs::gettext("Text copied"));
    }));
    menu
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400_000;
    // Noon of 2026-03-04 in UTC, which is the same day in any time zone near it.
    const NOON: u64 = 1_772_625_600_000;

    fn hit(event_id: &str, sender: &str, timestamp_ms: u64) -> SearchHit {
        SearchHit {
            event_id: event_id.to_owned(),
            sender: sender.to_owned(),
            timestamp_ms,
            ..SearchHit::default()
        }
    }

    #[test]
    fn same_day_hits_share_heading() {
        let hits = [
            hit("$a", "@alice:example.org", NOON + DAY),
            hit("$b", "@bob:example.org", NOON + 60_000),
            hit("$c", "@alice:example.org", NOON),
        ];
        let groups = groups(&hits, SearchOrder::Newest);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].1.len(), 2);
        assert!(groups.iter().all(|(heading, _)| heading.is_some()));
        let best = super::groups(&hits, SearchOrder::BestMatch);
        assert_eq!(best.len(), 1);
        assert!(best[0].0.is_none());
        assert!(super::groups(&[], SearchOrder::BestMatch).is_empty());
    }

    #[test]
    fn row_says_who_and_where() {
        assert_eq!(
            row_title("Alice", Some("Weekend Trip")),
            "Alice · Weekend Trip"
        );
        assert_eq!(row_title("Alice", None), "Alice");
        assert_eq!(row_title("Alice", Some("")), "Alice");
        assert!(
            crate::search_history::found::row_time(NOON, SearchOrder::BestMatch).len()
                > crate::search_history::found::row_time(NOON, SearchOrder::Newest).len()
        );
    }

    #[test]
    fn senders_listed_once_filter_hits() {
        let hits = [
            hit("$a", "@alice:example.org", 3),
            hit("$b", "@bob:example.org", 2),
            hit("$c", "@alice:example.org", 1),
        ];
        assert_eq!(
            distinct_senders(&hits),
            ["@alice:example.org", "@bob:example.org"]
        );
        assert_eq!(of_sender(&hits, Some("@alice:example.org")).len(), 2);
        assert_eq!(of_sender(&hits, None).len(), 3);
        assert_eq!(local_part("@alice:example.org"), "alice");
    }

    #[test]
    fn row_follows_its_hit() {
        let built = SearchHit {
            room_id: "!r:example.org".to_owned(),
            body: "words".to_owned(),
            ..hit("$a", "@alice:example.org", NOON)
        };
        assert!(same_row(&built, &built.clone()));
        let kept = SearchHit {
            match_order: 7,
            edited_ms: Some(NOON + 1),
            ..built.clone()
        };
        assert!(same_row(&built, &kept));
        let changes = [
            SearchHit {
                body: "newer".to_owned(),
                ..built.clone()
            },
            SearchHit {
                action: true,
                ..built.clone()
            },
            SearchHit {
                timestamp_ms: NOON - DAY,
                ..built.clone()
            },
            SearchHit {
                sender_name: Some("Alice".to_owned()),
                ..built.clone()
            },
            SearchHit {
                thread_root: Some("$root".to_owned()),
                ..built.clone()
            },
            SearchHit {
                room_id: "!other:example.org".to_owned(),
                ..built.clone()
            },
        ];
        for changed in changes {
            assert!(!same_row(&built, &changed), "{changed:?}");
        }
    }

    fn all_of<T: IsA<gtk::Widget>>(widget: &gtk::Widget, out: &mut Vec<T>) {
        if let Some(found) = widget.downcast_ref::<T>() {
            out.push(found.clone());
        }
        if let Some(popover) = widget
            .downcast_ref::<gtk::MenuButton>()
            .and_then(gtk::MenuButton::popover)
        {
            all_of(popover.upcast_ref(), out);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            all_of(&current, out);
            child = current.next_sibling();
        }
    }

    #[test]
    fn hit_actions_reach_handler() {
        skip_without_gtk!();
        let host = adw::Window::new();
        host.present();
        let seen: Rc<std::cell::RefCell<Vec<(HitAction, String, String)>>> = Rc::default();
        let record = Rc::clone(&seen);
        let on_hit: OnHit = Rc::new(move |action, hit, sender| {
            record
                .borrow_mut()
                .push((action, hit.event_id.clone(), sender.to_owned()));
        });
        let hit = SearchHit {
            sender_name: Some("Carol".to_owned()),
            ..hit("$e", "@carol:example.org", 0)
        };
        for action in [HitAction::Open, HitAction::Quote] {
            let dialog = adw::Dialog::new();
            let row = row(&dialog, &hit, SearchOrder::Newest, &on_hit);
            dialog.set_child(Some(&row));
            dialog.present(Some(&host));
            crate::test_support::pump();
            match action {
                HitAction::Open => {
                    row.emit_by_name::<()>("activated", &[]);
                }
                HitAction::Quote => {
                    let mut buttons: Vec<gtk::Button> = Vec::new();
                    all_of(row.upcast_ref(), &mut buttons);
                    let quote = buttons
                        .iter()
                        .find(|button| button.label().as_deref() == Some("Quote"))
                        .expect("the menu holds Quote");
                    quote.emit_clicked();
                }
            }
            crate::test_support::pump_until(|| {
                seen.borrow().len() > usize::from(action == HitAction::Quote)
            });
        }
        assert_eq!(
            *seen.borrow(),
            [
                (HitAction::Open, "$e".to_owned(), "Carol".to_owned()),
                (HitAction::Quote, "$e".to_owned(), "Carol".to_owned()),
            ]
        );
        host.destroy();
    }
}
