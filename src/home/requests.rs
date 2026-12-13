//! Invites and answerable join requests on the catch-up page, where each row answers in place.
use gtk::prelude::*;
use matrix_sdk::Client;

use crate::models::RoomObject;
use crate::roster::invite::InviteRow;
use crate::support::widgets::list_item;

pub(crate) const INVITE_CAP: u32 = 4;

/// A factory `bind` that writes to the model corrupts the list item manager.
pub(crate) fn invite_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        list_item(item).set_child(Some(&InviteRow::default()));
    });
    factory.connect_bind(|_, item| {
        let item = list_item(item);
        if let (Some(row), Some(room)) = (
            item.child().and_downcast::<InviteRow>(),
            item.item().and_downcast::<RoomObject>(),
        ) {
            row.bind(&room);
            // The list item takes the focus and carries the accessible text.
            item.set_accessible_label(&crate::roster::invite::invite_words(&room.display_name()));
        }
    });
    factory.connect_unbind(|_, item| {
        if let Some(row) = list_item(item).child().and_downcast::<InviteRow>() {
            row.unbind();
        }
    });
    factory
}

pub(crate) fn invite_model(invites: &gtk::FilterListModel) -> gtk::NoSelection {
    let sorted = gtk::SortListModel::new(
        Some(invites.clone()),
        Some(crate::models::sorter_for(crate::models::SortMode::Activity)),
    );
    let capped = gtk::SliceListModel::new(Some(sorted), 0, INVITE_CAP);
    gtk::NoSelection::new(Some(capped))
}

/// Reads knocks from the store and doesn't ask the homeserver.
pub(crate) fn load_knocks(list: &gtk::ListBox, client: &Client, counted: impl Fn(usize) + 'static) {
    let client = client.clone();
    glib::spawn_future_local(weak!(list, async move {
        let answerable = {
            let client = client.clone();
            crate::support::runtime::spawn_tokio(async move {
                crate::matrix::answerable_knocks(&client).await
            })
            .await
            .unwrap_or_default()
        };
        list.remove_all();
        let count = answerable.len();
        // Knocks can come from anyone, so they load a page at a time.
        crate::support::paged::append_paged(
            &list,
            std::rc::Rc::new(answerable),
            &gettextrs::gettext("Show More People"),
            std::rc::Rc::new(move |knock: &crate::matrix::Knock| {
                crate::requests::knock_row(&client, knock).upcast()
            }),
        );
        list.set_visible(count > 0);
        counted(count);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_model_caps_at_limit() {
        skip_without_gtk!();
        let store = gtk::gio::ListStore::new::<RoomObject>();
        for n in 0..6 {
            let room = glib::Object::new::<RoomObject>();
            room.set_room_id(format!("!{n}:hs"));
            store.append(&room);
        }
        let invites = gtk::FilterListModel::new(Some(store), None::<gtk::Filter>);
        assert_eq!(invite_model(&invites).n_items(), INVITE_CAP);
    }
}
