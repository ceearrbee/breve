//! Add Existing Rooms and Add Existing Space. Pick joined rooms or spaces that aren't in the
//! space yet. Each one is added with `m.space.child` and `m.space.parent`.

use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;

use crate::matrix::SpaceCandidate as Candidate;
use crate::support::check_list::CheckList;

/// Returns candidates sorted by name, excluding the space itself, its current children and DMs.
pub(crate) fn candidates(
    rooms: Vec<Candidate>,
    space_id: &str,
    existing_child_ids: &HashSet<String>,
    spaces: bool,
) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = rooms
        .into_iter()
        .filter(|room| room.id != space_id && !existing_child_ids.contains(&room.id))
        .filter(|room| !room.is_direct && room.is_space == spaces)
        .collect();
    out.sort_by_cached_key(|room| crate::support::casefold::key(&room.name));
    out
}

pub(crate) fn action_label(count: usize, spaces: bool) -> String {
    let label = match (spaces, count) {
        (_, 0) => gettextrs::gettext("Add"),
        (false, 1) => gettextrs::gettext("Add 1 Room"),
        (false, _) => gettextrs::gettext("Add {count} Rooms"),
        (true, 1) => gettextrs::gettext("Add 1 Space"),
        (true, _) => gettextrs::gettext("Add {count} Spaces"),
    };
    label.replace("{count}", &count.to_string())
}

pub(crate) fn existing_child_ids(
    parent: &impl IsA<gtk::Widget>,
    space: &matrix_sdk::Room,
    spaces: bool,
    existing_child_ids: &HashSet<String>,
    done: impl Fn() + 'static,
) {
    let name = crate::matrix::room_label(space);
    let title = if spaces {
        gettextrs::gettext("Add Spaces to {space}")
    } else {
        gettextrs::gettext("Add Rooms to {space}")
    }
    .replace("{space}", &name);
    let form = crate::support::dialog::Form::new(&title, "", &action_label(0, spaces));
    form.dialog.set_content_height(520);
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search"))
        .margin_bottom(6)
        .build();
    page.add(&group);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
    body.append(&search);
    body.append(&page);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&body));
    form.set_body(&toasts);

    let action = form.action.downgrade();
    let rows = CheckList::new(move |count| {
        if let Some(action) = action.upgrade() {
            action.set_label(&action_label(count, spaces));
            action.set_sensitive(count > 0);
        }
    });
    group.add(&rows.list);
    let client = space.client();
    let (space_id, existing_child_ids) = (space.room_id().to_string(), existing_child_ids.clone());
    let space_room = space.clone();
    crate::support::widgets::on_tokio(
        &form.dialog,
        async move {
            let mut all = crate::matrix::space_candidates(&client).await;
            if spaces {
                let above = crate::matrix::space_ancestor_ids(&space_room).await;
                all.retain(|room| !above.contains(&room.id));
            }
            all
        },
        glib::clone!(
            #[strong]
            rows,
            #[weak]
            group,
            move |_, all| {
                let Ok(all) = all else {
                    group.add(&crate::support::widgets::note_row(&gettextrs::gettext(
                        "Breve couldn't load the rooms and spaces.",
                    )));
                    return;
                };
                let list = candidates(all, &space_id, &existing_child_ids, spaces);
                if list.is_empty() {
                    group.add(&crate::support::widgets::note_row(&gettextrs::gettext(
                        "No other rooms or spaces to add",
                    )));
                }
                for candidate in list {
                    let row = adw::ActionRow::builder()
                        .title(glib::markup_escape_text(&candidate.name))
                        .build();
                    rows.add(&row, candidate, false);
                }
            }
        ),
    );
    search.connect_search_changed(glib::clone!(
        #[strong]
        rows,
        move |entry| {
            let needle = entry.text();
            rows.filter(|candidate| crate::support::casefold::contains(&candidate.name, &needle));
        }
    ));
    connect_add(&form, &toasts, &rows, space, done);
    form.dialog.present(Some(parent));
}

fn went_in(sent: &[String], refused: &[String]) -> Vec<String> {
    sent.iter()
        .filter(|id| !refused.contains(id))
        .cloned()
        .collect()
}

// Adds each checked room, then lists the rooms the space refused. Added rooms get unchecked and a
// second click retries only the refused ones.
fn connect_add(
    form: &crate::support::dialog::Form,
    toasts: &adw::ToastOverlay,
    rows: &CheckList<Candidate>,
    space: &matrix_sdk::Room,
    done: impl Fn() + 'static,
) {
    let dialog = form.dialog.downgrade();
    let (rows, toasts) = (rows.clone(), toasts.downgrade());
    let space = space.clone();
    let done = Rc::new(done);
    form.action.connect_clicked(move |button| {
        let chosen = rows.chosen();
        button.set_sensitive(false);
        rows.set_busy(true);
        let (space, done, rows) = (space.clone(), done.clone(), rows.clone());
        let (dialog, toasts, button) = (dialog.clone(), toasts.clone(), button.downgrade());
        let ids: Vec<String> = chosen.iter().map(|c| c.id.clone()).collect();
        let ids_sent = ids.clone();
        let Some(anchor) = toasts.upgrade() else {
            return;
        };
        crate::support::widgets::on_tokio(
            &anchor,
            async move { crate::matrix::add_rooms_to_space(&space, &ids).await },
            move |toasts, refused| {
                // Which rooms went in is unknown, so each stays chosen.
                let refused = refused.as_ref().unwrap_or(&ids_sent);
                rows.set_busy(false);
                done();
                if refused.is_empty() {
                    if let Some(dialog) = dialog.upgrade() {
                        dialog.close();
                    }
                    return;
                }
                let went = went_in(&ids_sent, refused);
                rows.finish(|c| went.contains(&c.id));
                if let Some(button) = button.upgrade() {
                    button.set_sensitive(rows.count() > 0);
                }
                let names: Vec<String> = chosen
                    .iter()
                    .filter(|c| refused.contains(&c.id))
                    .map(|c| c.name.clone())
                    .collect();
                toasts.add_toast(crate::support::widgets::plain_toast(
                    &gettextrs::gettext("Couldn't add to the space: {rooms}")
                        .replace("{rooms}", &names.join(", ")),
                ));
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, name: &str, is_space: bool, is_direct: bool) -> Candidate {
        Candidate {
            id: id.to_owned(),
            name: name.to_owned(),
            is_space,
            is_direct,
        }
    }

    fn all() -> Vec<Candidate> {
        vec![
            room("!space", "Games", true, false),
            room("!b", "board Nights", false, false),
            room("!a", "Art", false, false),
            room("!dm", "Kim", false, true),
            room("!in", "Already In", false, false),
            room("!sub", "Tabletop", true, false),
        ]
    }

    #[test]
    fn rooms_exclude_spaces_and_dms() {
        let existing_child_ids: HashSet<String> = ["!in".to_owned()].into();
        let ids: Vec<String> = candidates(all(), "!space", &existing_child_ids, false)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, ["!a", "!b"], "by name, case aside");
    }

    #[test]
    fn went_in_drops_refused_rooms() {
        let sent = ["!a".to_owned(), "!b".to_owned()];
        assert_eq!(went_in(&sent, &["!b".to_owned()]), ["!a"]);
        assert!(went_in(&sent, &sent).is_empty());
    }

    #[test]
    fn spaces_list_only_other_spaces() {
        let ids: Vec<String> = candidates(all(), "!space", &HashSet::new(), true)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, ["!sub"], "never the space itself");
    }

    #[test]
    fn button_label_counts_checked_rows() {
        assert_eq!(action_label(0, false), "Add");
        assert_eq!(action_label(1, false), "Add 1 Room");
        assert_eq!(action_label(3, false), "Add 3 Rooms");
        assert_eq!(action_label(2, true), "Add 2 Spaces");
    }
}
