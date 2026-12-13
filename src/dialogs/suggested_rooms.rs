//! Shown after joining a space. Lists its suggested rooms, all unchecked, and the join button stays
//! disabled until the user checks a room, which keeps any room from joining unasked.

use std::collections::HashSet;

use adw::prelude::*;

use crate::matrix::ChildSummary;
use crate::support::check_list::CheckList;

/// Suggested rooms the user hasn't joined and can join directly or by invite, sorted by name.
/// Sub-spaces are excluded. A room that needs a join request shows on the space page.
pub(crate) fn offered(
    suggested: &HashSet<String>,
    summaries: &std::collections::HashMap<String, ChildSummary>,
    joined: &HashSet<String>,
    invited: &HashSet<String>,
) -> Vec<(String, ChildSummary)> {
    let mut out: Vec<(String, ChildSummary)> = summaries
        .iter()
        .filter(|(id, summary)| {
            suggested.contains(*id) && !joined.contains(*id) && !summary.is_space
        })
        .filter(|(id, summary)| {
            use crate::domain::directory::join_action::{plan, JoinFacts, Primary};
            if invited.contains(*id) {
                return true;
            }
            let facts = JoinFacts {
                join_rule: summary.join_rule,
                allowed_rooms: summary.allowed_rooms.clone(),
                joined_rooms: joined.clone(),
                ..Default::default()
            };
            matches!(plan(&facts).primary, Primary::Join | Primary::JoinAgain)
        })
        .map(|(id, summary)| (id.clone(), summary.clone()))
        .collect();
    out.sort_by_cached_key(|(_, summary)| crate::support::casefold::key(&summary.name));
    out
}

pub(crate) fn action_label(count: usize) -> String {
    match count {
        0 | 1 => gettextrs::gettext("Join Selected Room"),
        _ => gettextrs::gettext("Join {count} Rooms").replace("{count}", &count.to_string()),
    }
}

/// Fetches the suggested rooms of `space` and shows the dialog only if there are any.
pub(crate) fn present_after_join(parent: &impl IsA<gtk::Widget>, space: matrix_sdk::Room) {
    let held = space.clone();
    crate::support::widgets::on_tokio_ok(
        parent.upcast_ref::<gtk::Widget>(),
        async move { crate::matrix::space_overview(&held, crate::matrix::SPACE_PAGES).await },
        move |parent, overview| {
            let Ok(overview) = overview else {
                return;
            };
            let joined: HashSet<String> = space
                .client()
                .joined_rooms()
                .iter()
                .map(|room| room.room_id().to_string())
                .collect();
            let invited: HashSet<String> = space
                .client()
                .invited_rooms()
                .iter()
                .map(|room| room.room_id().to_string())
                .collect();
            let rooms = offered(&overview.suggested, &overview.summaries, &joined, &invited);
            if !rooms.is_empty() {
                ask(parent, &space, &rooms);
            }
        },
    );
}

fn ask(parent: &gtk::Widget, space: &matrix_sdk::Room, rooms: &[(String, ChildSummary)]) {
    let name = crate::matrix::room_label(space);
    let dialog = crate::support::widgets::alert(
        Some(&gettextrs::gettext("You Joined {space}").replace("{space}", &name)),
        Some(&gettextrs::gettext("The space suggests these rooms.")),
        &[
            ("later", &gettextrs::gettext("Not Now")),
            ("join", &action_label(0)),
        ],
    );
    dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("join", false);
    dialog.set_default_response(Some("later"));
    let choices = CheckList::new(weak!(dialog, move |count| {
        dialog.set_response_label("join", &action_label(count));
        dialog.set_response_enabled("join", count > 0);
    }));
    for (id, summary) in rooms {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&summary.name))
            .subtitle(glib::markup_escape_text(&crate::domain::counts::people(
                summary.members,
            )))
            .build();
        show_risk(&row, &space.client(), id, summary);
        choices.add(&row, id.clone(), false);
    }
    dialog.set_extra_child(Some(&choices.list));
    let vias: std::collections::HashMap<String, Vec<matrix_sdk::ruma::OwnedServerName>> = rooms
        .iter()
        .map(|(id, summary)| (id.clone(), summary.via.clone()))
        .collect();
    let space = space.clone();
    let weak = parent.downgrade();
    dialog.connect_response(Some("join"), move |_, _| {
        let rooms: Vec<crate::matrix::ChildJoin> = choices
            .chosen()
            .iter()
            .filter_map(|id| {
                let room_id = matrix_sdk::ruma::RoomId::parse(id).ok()?;
                Some((room_id, vias.get(id).cloned().unwrap_or_default()))
            })
            .collect();
        let Some(parent) = weak.upgrade() else {
            return;
        };
        let space = space.clone();
        // Same pacing as Join All. Nothing reads the progress channel.
        let (progress, _) = tokio::sync::mpsc::unbounded_channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        crate::support::widgets::on_tokio_ok(
            &parent,
            crate::matrix::join_all_children(space, rooms, progress, stop),
            |parent, count| {
                if count.failed > 0 {
                    crate::support::widgets::toast_near(
                        parent,
                        &gettextrs::gettext("Couldn't join {count} of the rooms.")
                            .replace("{count}", &count.failed.to_string()),
                    );
                }
            },
        );
    });
    dialog.present(Some(parent));
}

// Shows the room's main risk, taken from its summary, under its name. If the summary doesn't
// arrive, the member count stays.
fn show_risk(row: &adw::ActionRow, client: &matrix_sdk::Client, id: &str, child: &ChildSummary) {
    let Ok(target) = matrix_sdk::ruma::OwnedRoomOrAliasId::try_from(id) else {
        return;
    };
    let (client, via, members) = (client.clone(), child.via.clone(), child.members);
    crate::support::widgets::on_tokio_ok(
        row,
        async move { crate::matrix::room_summary(&client, &target, via).await },
        move |row, answer| {
            let crate::matrix::SummaryResult::Summary(summary) = answer else {
                return;
            };
            let facts = crate::domain::join_sheet::SheetFacts {
                encrypted: Some(summary.encrypted),
                world_readable: summary.world_readable,
                ..Default::default()
            };
            let people = crate::domain::counts::people(members);
            let line = match crate::domain::join_sheet::main_risk(&facts) {
                Some(risk) => {
                    row.add_css_class("warning");
                    format!("{risk} · {people}")
                }
                None => format!("{} · {people}", gettextrs::gettext("Encrypted")),
            };
            row.set_subtitle(&glib::markup_escape_text(&line));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(name: &str, is_space: bool) -> ChildSummary {
        ChildSummary {
            name: name.to_owned(),
            topic: String::new(),
            avatar_url: None,
            is_space,
            members: 2,
            join_rule: crate::domain::directory::JoinRule::Public,
            allowed_rooms: Vec::new(),
            suggested: false,
            via: Vec::new(),
        }
    }

    #[test]
    fn only_unjoined_suggested_rooms_offered() {
        let summaries = [
            ("!a".to_owned(), summary("Beta", false)),
            ("!b".to_owned(), summary("alpha", false)),
            ("!c".to_owned(), summary("Joined", false)),
            ("!d".to_owned(), summary("Sub", true)),
            ("!e".to_owned(), summary("Plain", false)),
            (
                "!f".to_owned(),
                ChildSummary {
                    join_rule: crate::domain::directory::JoinRule::Invite,
                    ..summary("Private", false)
                },
            ),
        ]
        .into_iter()
        .collect();
        let suggested: HashSet<String> =
            ["!a", "!b", "!c", "!d", "!f"].map(ToOwned::to_owned).into();
        let joined: HashSet<String> = ["!c".to_owned()].into();
        let ids: Vec<String> = offered(&suggested, &summaries, &joined, &HashSet::new())
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(ids, ["!b", "!a"]);
        let invited: HashSet<String> = ["!f".to_owned()].into();
        let ids: Vec<String> = offered(&suggested, &summaries, &joined, &invited)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert!(ids.contains(&"!f".to_owned()), "invite makes joinable");
    }

    #[test]
    fn button_label_counts_checked_rooms() {
        assert_eq!(action_label(1), "Join Selected Room");
        assert_eq!(action_label(3), "Join 3 Rooms");
    }
}
