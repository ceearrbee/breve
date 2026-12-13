//! Join All on a space page asks once, then joins each unjoined room in turn, with "Joined 3
//! of 12" and Stop. `crate::matrix::join_all_children` runs the joins.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::SpaceView;
use crate::models::RoomObject;

pub(super) fn progress_words(count: crate::matrix::SpaceJoined) -> String {
    let joined = gettextrs::gettext("Joined {joined} of {total}")
        .replace("{joined}", &count.joined.to_string())
        .replace("{total}", &count.total.to_string());
    if count.failed == 0 {
        return joined;
    }
    let n = u32::try_from(count.failed).unwrap_or(u32::MAX);
    let failed = gettextrs::ngettext("Couldn't join {n}", "Couldn't join {n}", n)
        .replace("{n}", &count.failed.to_string());
    format!("{joined} · {failed}")
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct JoinAll {
    pub joins: Vec<crate::matrix::ChildJoin>,
    /// `(name, reason)` per room left out. Its join rule needs an invite, a request or a space the
    /// user isn't in.
    pub left_out: Vec<(String, String)>,
}

/// Join All joins only a room that a plain join enters, or one that invited the user.
pub(super) fn split(
    unjoined: &[(String, crate::matrix::ChildSummary)],
    joined: &std::collections::HashSet<String>,
    invited: &std::collections::HashSet<String>,
) -> JoinAll {
    use crate::domain::directory::join_action::Primary;
    let mut out = JoinAll::default();
    for (id, summary) in unjoined {
        let plan = super::children::join_plan(summary, joined, invited.contains(id));
        let room_id = matrix_sdk::ruma::RoomId::parse(id);
        let open = matches!(
            plan.primary,
            Primary::Join | Primary::JoinAgain | Primary::AcceptInvite
        );
        match (&plan.primary, room_id) {
            (_, Ok(room_id)) if open => out.joins.push((room_id, summary.via.clone())),
            (primary, _) => out.left_out.push((summary.name.clone(), primary.label())),
        }
    }
    out
}

fn ask_body(left_out: &[(String, String)]) -> String {
    let mut body = gettextrs::gettext(
        "Join all remaining rooms in this space one at a time. You can cancel anytime.",
    );
    if !left_out.is_empty() {
        body.push_str("\n\n");
        body.push_str(&gettextrs::gettext("These rooms will be skipped:"));
        for (name, why) in left_out {
            body.push_str("\n• ");
            body.push_str(name);
            body.push_str(": ");
            body.push_str(why);
        }
    }
    body
}

fn is_bar_visible(running: Option<&str>, shown: Option<&str>) -> bool {
    running.is_some() && running == shown
}

impl SpaceView {
    pub(super) fn offer_join_all(&self, rooms: JoinAll) {
        let imp = self.imp();
        let running = imp.join_all_stop_flag.borrow().is_some();
        imp.join_all_button
            .set_visible(!rooms.joins.is_empty() && !running);
        imp.join_all_rooms.replace(rooms);
        self.sync_join_all_bar();
    }

    pub(super) fn sync_join_all_bar(&self) {
        let imp = self.imp();
        let shown = imp.space.borrow().as_ref().map(RoomObject::room_id);
        imp.join_all_bar.set_visible(is_bar_visible(
            imp.join_all_space.borrow().as_deref(),
            shown.as_deref(),
        ));
    }

    pub(super) fn connect_join_all(&self) {
        let imp = self.imp();
        imp.join_all_button
            .connect_clicked(weak!(self as view, move |button| view.ask_join_all(button)));
        imp.join_all_stop
            .connect_clicked(weak!(self as view, move |button| {
                let imp = view.imp();
                if let Some(stop) = imp.join_all_stop_flag.borrow().as_ref() {
                    stop.store(true, Ordering::Relaxed);
                }
                // The join in progress finishes first, which can take a while.
                button.set_sensitive(false);
                imp.join_all_label
                    .set_label(&gettextrs::gettext("Stopping after the current join…"));
            }));
    }

    fn ask_join_all(&self, button: &gtk::Button) {
        let rooms = self.imp().join_all_rooms.borrow().clone();
        let count = rooms.joins.len();
        let n = u32::try_from(count).unwrap_or(u32::MAX);
        let heading = gettextrs::ngettext("Join {n} Room?", "Join {n} Rooms?", n)
            .replace("{n}", &count.to_string());
        crate::support::widgets::ask(
            button,
            &heading,
            &ask_body(&rooms.left_out),
            &gettextrs::gettext("Join All"),
            weak!(self as view, move || view.run_join_all()),
        );
    }

    fn run_join_all(&self) {
        let imp = self.imp();
        let Some(space) = self.shown_sdk_space() else {
            return;
        };
        let rooms = imp.join_all_rooms.borrow().joins.clone();
        let stop = Arc::new(AtomicBool::new(false));
        imp.join_all_stop_flag.replace(Some(stop.clone()));
        imp.join_all_space
            .replace(Some(space.room_id().to_string()));
        imp.join_all_button.set_visible(false);
        imp.join_all_stop.set_sensitive(true);
        imp.join_all_bar.set_visible(true);
        imp.join_all_label
            .set_label(&progress_words(crate::matrix::SpaceJoined {
                total: rooms.len(),
                ..Default::default()
            }));
        let (progress, mut steps) = tokio::sync::mpsc::unbounded_channel();
        let label = imp.join_all_label.downgrade();
        let stopping = stop.clone();
        glib::spawn_future_local(async move {
            while let Some(count) = steps.recv().await {
                if stopping.load(Ordering::Relaxed) {
                    continue;
                }
                if let Some(label) = label.upgrade() {
                    label.set_label(&progress_words(count));
                }
            }
        });
        crate::support::widgets::on_tokio(
            self,
            crate::matrix::join_all_children(space, rooms, progress, stop),
            |view, count| {
                let imp = view.imp();
                imp.join_all_stop_flag.replace(None);
                imp.join_all_space.replace(None);
                imp.join_all_bar.set_visible(false);
                if let Ok(count) = count {
                    crate::support::widgets::toast_near(view, &progress_words(count));
                }
                // The rooms that joined move to the joined list.
                let space = imp.space.borrow().clone();
                if let Some(space) = space {
                    view.set_space(&space);
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{is_bar_visible, progress_words};

    fn child(name: &str, rule: crate::domain::directory::JoinRule) -> crate::matrix::ChildSummary {
        crate::matrix::ChildSummary {
            name: name.to_owned(),
            topic: String::new(),
            avatar_url: None,
            is_space: false,
            members: 3,
            join_rule: rule,
            allowed_rooms: Vec::new(),
            suggested: false,
            via: vec![matrix_sdk::ruma::owned_server_name!("remote.org")],
        }
    }

    #[test]
    fn join_all_splits_open_closed() {
        use crate::domain::directory::JoinRule;
        let rooms = vec![
            (
                "!open:example.org".to_owned(),
                child("Open", JoinRule::Public),
            ),
            (
                "!inv:example.org".to_owned(),
                child("Private", JoinRule::Invite),
            ),
            (
                "!knock:example.org".to_owned(),
                child("Door", JoinRule::Knock),
            ),
        ];
        let invited = std::collections::HashSet::from(["!knock:example.org".to_owned()]);
        let split = super::split(&rooms[..2], &std::collections::HashSet::new(), &invited);
        assert_eq!(split.joins.len(), 1, "no invite to !inv");
        let split = super::split(&rooms, &std::collections::HashSet::new(), &invited);
        let joins: Vec<String> = split.joins.iter().map(|(id, _)| id.to_string()).collect();
        assert_eq!(
            joins,
            ["!open:example.org", "!knock:example.org"],
            "invite opens knock room"
        );
        let none = std::collections::HashSet::new();
        let split = super::split(&rooms, &none, &none);
        let joins: Vec<String> = split.joins.iter().map(|(id, _)| id.to_string()).collect();
        assert_eq!(joins, ["!open:example.org"]);
        let names: Vec<&str> = split.left_out.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Private", "Door"]);
        let via: Vec<String> = split.joins[0].1.iter().map(ToString::to_string).collect();
        assert_eq!(via, ["remote.org"], "keeps hierarchy servers");
        let body = super::ask_body(&split.left_out);
        assert!(body.contains("Private: Needs an Invite"), "{body}");
    }

    #[test]
    fn join_bar_only_on_space() {
        assert!(is_bar_visible(
            Some("!a:example.org"),
            Some("!a:example.org")
        ));
        assert!(!is_bar_visible(
            Some("!a:example.org"),
            Some("!b:example.org")
        ));
        assert!(!is_bar_visible(None, Some("!a:example.org")));
        assert!(!is_bar_visible(None, None));
    }
    use crate::matrix::SpaceJoined;

    #[test]
    fn line_counts_joins_and_failures() {
        let count = SpaceJoined {
            joined: 3,
            failed: 0,
            total: 12,
        };
        assert_eq!(progress_words(count), "Joined 3 of 12");
        let count = SpaceJoined { failed: 2, ..count };
        assert_eq!(progress_words(count), "Joined 3 of 12 · Couldn't join 2");
    }
}
