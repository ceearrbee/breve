//! Mark All as Read and Mark Space as Read: the question, the work and the toasts.

use super::*;

fn confirm_body(count: usize) -> String {
    crate::support::i18n::ngettext(
        "Breve marks {n} conversation with unread messages as read. It sends your read receipt where you share receipts.",
        "Breve marks {n} conversations with unread messages as read. It sends your read receipts where you share receipts.",
        count,
    )
}

fn result_notice(total: usize, failed: usize) -> String {
    if failed > 0 {
        return super::spaces::rooms_not_changed(failed);
    }
    crate::support::i18n::ngettext(
        "{n} conversation marked as read.",
        "{n} conversations marked as read.",
        total,
    )
}

/// Mark All as Read in the main menu. Asks first, then marks every joined room with unread
/// messages.
pub(crate) fn mark_all_read(client: matrix_sdk::Client) {
    let ids = crate::matrix::bulk::unread_room_ids(&client);
    if ids.is_empty() {
        crate::support::widgets::toast_in_active_window(&gettextrs::gettext(
            "No unread conversations.",
        ));
        return;
    }
    let dialog = crate::support::widgets::alert(
        Some(&gettextrs::gettext("Mark All as Read?")),
        Some(&confirm_body(ids.len())),
        &[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("mark", &gettextrs::gettext("Mark as Read")),
        ],
    );
    dialog.set_response_appearance("mark", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.connect_response(Some("mark"), move |_, _| {
        mark_rooms_read_each(client.clone(), ids.clone());
    });
    let parent = gtk::gio::Application::default()
        .and_downcast::<gtk::Application>()
        .and_then(|app| app.active_window());
    dialog.present(parent.as_ref());
}

// Uses each room's read receipt type: public where the account shares receipts, private
// where the room keeps them private.
fn mark_rooms_read_each(client: matrix_sdk::Client, ids: Vec<String>) {
    let total = ids.len();
    let (public, private) = crate::settings::split_by_receipts(ids);
    let session = crate::matrix::current_session_generation();
    glib::spawn_future_local(async move {
        let failed = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::bulk::mark_rooms_read(&client, &public, true).await
                + crate::matrix::bulk::mark_rooms_read(&client, &private, false).await
        })
        .await
        .unwrap_or(total);
        if total > 0 && crate::matrix::session_is(session) {
            crate::support::widgets::toast_in_active_window(&result_notice(total, failed));
        }
    });
}

pub(super) fn mark_space_read(space: &RoomObject) {
    let Some(sdk_room) = space.room() else {
        return;
    };
    let session = crate::matrix::current_session_generation();
    glib::spawn_future_local(async move {
        // The rooms of the sub-spaces too, less the direct messages.
        let held = sdk_room.clone();
        // A panic was already reported, so no "No unread" toast follows it.
        let Ok(ids) = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::space_bulk_room_ids(&held).await
        })
        .await
        else {
            return;
        };
        let ids: Vec<String> = ids.into_iter().collect();
        if !crate::matrix::session_is(session) {
            return;
        }
        // Only the rooms with unread messages. The toast counts what changed.
        let client = sdk_room.client();
        let ids = only_unread(ids, &crate::matrix::bulk::unread_room_ids(&client));
        if ids.is_empty() {
            crate::support::widgets::toast_in_active_window(&gettextrs::gettext(
                "No unread conversations.",
            ));
            return;
        }
        mark_rooms_read_each(client, ids);
    });
}

fn only_unread(ids: Vec<String>, unread: &[String]) -> Vec<String> {
    ids.into_iter().filter(|id| unread.contains(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::{confirm_body, only_unread, result_notice};

    #[test]
    fn space_marks_only_unread_rooms() {
        let ids = vec![
            "!a:example.org".to_owned(),
            "!b:example.org".to_owned(),
            "!c:example.org".to_owned(),
        ];
        let unread = vec!["!b:example.org".to_owned(), "!z:example.org".to_owned()];
        assert_eq!(only_unread(ids, &unread), vec!["!b:example.org".to_owned()]);
    }

    #[test]
    fn question_names_count_of_rooms() {
        assert!(confirm_body(1).contains("1 conversation with"));
        assert!(confirm_body(12).contains("12 conversations"));
    }

    #[test]
    fn toast_reports_success_or_failures() {
        assert_eq!(result_notice(1, 0), "1 conversation marked as read.");
        assert_eq!(result_notice(5, 0), "5 conversations marked as read.");
        assert!(
            result_notice(5, 2).contains("2 rooms"),
            "failure count shown"
        );
    }
}
