//! Rows about the user in a request: the user ID (copies on click) and each shared room.

use adw::prelude::*;
use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::Client;

use super::context::fact_row;
use crate::domain::mutual_rooms::mutual_label;
use crate::matrix::MutualRooms;
use crate::support::widgets::loading_row;

pub(super) fn user_id_row(title: &str, user_id: &UserId) -> adw::ActionRow {
    let row = fact_row(title, user_id.as_str());
    row.set_subtitle_selectable(true);
    crate::support::widgets::add_copy_suffix(&row);
    row
}

/// A line with the count, then a row per room. The query costs a request, so it runs on the first
/// expand.
pub(super) fn add_mutual_rooms(row: &adw::ExpanderRow, client: &Client, user_id: &OwnedUserId) {
    let loading = loading_row();
    row.add_row(&loading);
    let query = (client.clone(), user_id.clone());
    let client = client.clone();
    crate::support::widgets::on_tokio(
        row,
        async move { crate::matrix::mutual_rooms(&query.0, &query.1).await },
        move |row, result| {
            row.remove(&loading);
            let result = result.unwrap_or(MutualRooms::Unknown);
            row.add_row(&fact_row(
                &gettextrs::gettext("Rooms in common"),
                &mutual_label(&result),
            ));
            let MutualRooms::Rooms(rooms) = result else {
                return;
            };
            // A bot or an admin can share thousands of rooms, so this shows a page at a time.
            crate::support::paged::append_paged(
                row,
                std::rc::Rc::new(rooms),
                &gettextrs::gettext("Show More Rooms"),
                std::rc::Rc::new(move |room: &crate::matrix::MutualRoom| {
                    crate::shell::mutual_rooms::room_row(&client, room, |_| {}).upcast()
                }),
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::user_id_row;
    use adw::prelude::*;

    #[test]
    fn user_id_of_request_copies() {
        skip_without_gtk!();
        let id = matrix_sdk::ruma::user_id!("@priya:example.org");
        let row = user_id_row("User ID", id);
        assert_eq!(row.subtitle().as_deref(), Some("@priya:example.org"));
        assert!(row.is_subtitle_selectable());
        let copy = crate::support::widgets::descendant::<gtk::Button>(row.upcast_ref())
            .expect("a copy button");
        assert_eq!(copy.tooltip_text().as_deref(), Some("Copy"));
    }
}
