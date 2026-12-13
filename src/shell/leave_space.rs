//! In the Leave Space dialog the user picks which joined rooms of the space to leave with it.
//! Any space admin can list a room, so rooms start unchecked.

use std::rc::Rc;

use adw::prelude::*;

use crate::support::check_list::CheckList;

pub(super) fn with_rooms_label(count: usize) -> String {
    if count == 0 {
        return gettextrs::gettext("Leave Space");
    }
    let n = u32::try_from(count).unwrap_or(u32::MAX);
    gettextrs::ngettext("Leave Space and {n} Room", "Leave Space and {n} Rooms", n)
        .replace("{n}", &count.to_string())
}

/// `None` when no other space holds the room.
pub(super) fn elsewhere_line(other_spaces: &[String]) -> Option<String> {
    (!other_spaces.is_empty()).then(|| {
        gettextrs::gettext("Also in {spaces}").replace("{spaces}", &other_spaces.join(", "))
    })
}

pub(super) fn confirm(
    parent: &impl IsA<gtk::Widget>,
    space: matrix_sdk::Room,
    question: String,
    consequence: String,
    left: Rc<dyn Fn()>,
) {
    let parent = parent.upcast_ref::<gtk::Widget>().clone();
    let looked = space.clone();
    let session = crate::matrix::current_session_generation();
    crate::support::widgets::on_tokio_ok(
        &parent,
        async move { crate::matrix::joined_children_elsewhere(&looked).await },
        move |parent, rooms| {
            if !crate::matrix::session_is(session) || !crate::support::widgets::shown(parent) {
                return;
            }
            let dialog = crate::support::widgets::alert(
                Some(&question),
                Some(&consequence),
                &[
                    ("cancel", &gettextrs::gettext("Cancel")),
                    ("leave", &gettextrs::gettext("Leave Space")),
                ],
            );
            dialog.set_response_appearance("leave", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            let choices = CheckList::new(weak!(dialog, move |count| {
                dialog.set_response_label("leave", &with_rooms_label(count));
            }));
            if !rooms.is_empty() {
                dialog.set_extra_child(Some(&room_list(&rooms, &choices)));
                dialog.set_response_label("leave", &with_rooms_label(choices.count()));
            }
            let weak = parent.downgrade();
            dialog.connect_response(None, move |_, answer| {
                if answer == "leave" {
                    super::leave::leave_now(
                        space.clone(),
                        choices.chosen(),
                        weak.clone(),
                        left.clone(),
                    );
                }
            });
            dialog.present(Some(parent));
        },
    );
}

fn room_list(
    rooms: &[(matrix_sdk::Room, Vec<String>)],
    choices: &CheckList<matrix_sdk::Room>,
) -> gtk::Widget {
    for (room, others) in rooms {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&crate::matrix::room_label(room)))
            .build();
        if let Some(line) = elsewhere_line(others) {
            row.set_subtitle(&glib::markup_escape_text(&line));
        }
        choices.add(&row, room.clone(), false);
    }
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(320)
        .child(&choices.list)
        .build()
        .upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_counts_rooms() {
        assert_eq!(with_rooms_label(0), "Leave Space");
        assert_eq!(with_rooms_label(1), "Leave Space and 1 Room");
        assert_eq!(with_rooms_label(4), "Leave Space and 4 Rooms");
    }

    #[test]
    fn other_space_room_says_where() {
        let others = vec!["Weekly".to_owned()];
        assert_eq!(elsewhere_line(&others).as_deref(), Some("Also in Weekly"));
        assert_eq!(elsewhere_line(&[]), None);
    }
}
