use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio};

use crate::domain::directory::{Context, PublicRoom};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Heading(String),
    /// `from_typed_room` marks a row found from a room ID or alias typed into the search field.
    Room {
        room: PublicRoom,
        from_typed_room: bool,
    },
}

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::DirectoryRoom)]
    pub struct DirectoryRoom {
        pub(crate) item: RefCell<Option<Item>>,
        pub(crate) context: Cell<Context>,
        /// Increases on each change of the item or the context. A bound row redraws.
        #[property(get, set)]
        pub(crate) version: Cell<u64>,
        #[property(get, set, nullable)]
        pub(crate) avatar: RefCell<Option<gdk::Paintable>>,
        /// Set once the avatar was requested. A later bind doesn't request it again.
        pub(crate) asked: Cell<bool>,
    }

    impl std::fmt::Debug for DirectoryRoom {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("DirectoryRoom").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DirectoryRoom {
        const NAME: &'static str = "BreveDirectoryRoom";
        type Type = super::DirectoryRoom;
    }

    #[glib::derived_properties]
    impl ObjectImpl for DirectoryRoom {}
}

glib::wrapper! {
    pub struct DirectoryRoom(ObjectSubclass<imp::DirectoryRoom>);
}

impl DirectoryRoom {
    pub(crate) fn new(item: Item, context: Context) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().item.replace(Some(item));
        obj.imp().context.set(context);
        obj
    }

    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(crate) fn item(&self) -> Item {
        self.imp()
            .item
            .borrow()
            .clone()
            .expect("the item is set at construction")
    }

    pub(crate) fn room(&self) -> Option<PublicRoom> {
        match self.item() {
            Item::Room { room, .. } => Some(room),
            Item::Heading(_) => None,
        }
    }

    pub(crate) fn room_id(&self) -> Option<String> {
        match &*self.imp().item.borrow() {
            Some(Item::Room { room, .. }) => Some(room.room_id.to_string()),
            _ => None,
        }
    }

    pub(crate) fn is_lookup_result(&self) -> bool {
        matches!(
            self.item(),
            Item::Room {
                from_typed_room: true,
                ..
            }
        )
    }

    /// Bumps `version` on a change, which a bound row follows.
    pub(crate) fn update(&self, item: Item, context: Context) {
        let changed = self.imp().item.borrow().as_ref() != Some(&item) || self.context() != context;
        if !changed {
            return;
        }
        self.imp().item.replace(Some(item));
        self.imp().context.set(context);
        self.set_version(self.version() + 1);
    }

    pub(crate) fn context(&self) -> Context {
        self.imp().context.get()
    }

    /// Requests the avatar once, when [`choice_for`] says it is needed.
    ///
    /// [`choice_for`]: crate::domain::directory::avatar_choice::choice_for
    pub(crate) fn load_avatar(&self, client: &matrix_sdk::Client) {
        use crate::domain::directory::avatar_choice::{choice_for, AvatarChoice};
        let Some(room) = self.room() else {
            return;
        };
        if self.imp().asked.get() {
            return;
        }
        let policy = crate::matrix::media_preview::current().map(|config| config.media);
        if choice_for(policy, room.join_rule, room.avatar_url.is_some()) == AvatarChoice::Letter {
            return;
        }
        let Some(mxc) = room.avatar_url else {
            return;
        };
        self.imp().asked.set(true);
        let client = client.clone();
        glib::spawn_future_local(weak!(self as row, async move {
            let bytes = crate::support::runtime::spawn_tokio(async move {
                crate::models::mxc_thumbnail(&client, &mxc).await
            })
            .await
            .unwrap_or_default();
            let Some(bytes) = bytes else {
                return;
            };
            if let Some(paintable) = crate::models::decode_avatar(bytes).await {
                row.set_avatar(Some(paintable));
            }
        }));
    }
}

/// An object in `held` for the same room is kept and takes the new item. A bound row keeps
/// its avatar and a selected row stays selected.
pub(crate) fn reuse(held: &gio::ListStore, items: Vec<(Item, Context)>) -> Vec<DirectoryRoom> {
    let mut kept: std::collections::HashMap<String, DirectoryRoom> = held
        .iter::<DirectoryRoom>()
        .filter_map(Result::ok)
        .filter_map(|object| Some((object.room_id()?, object)))
        .collect();
    items
        .into_iter()
        .map(|(item, context)| {
            let same = match &item {
                Item::Room { room, .. } => kept.remove(room.room_id.as_str()),
                Item::Heading(_) => None,
            };
            match same {
                Some(object) => {
                    object.update(item, context);
                    object
                }
                None => DirectoryRoom::new(item, context),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{reuse, DirectoryRoom, Item};
    use crate::domain::directory::{Context, PublicRoom};

    fn room(id: &str) -> Item {
        Item::Room {
            room: PublicRoom::bare(id.try_into().expect("an ID")),
            from_typed_room: false,
        }
    }

    #[test]
    fn same_room_updates_context() {
        let store = gtk::gio::ListStore::new::<DirectoryRoom>();
        let first = DirectoryRoom::new(room("!a:example.org"), Context::default());
        store.append(&first);
        let joined = Context {
            joined: true,
            ..Context::default()
        };
        let next = reuse(
            &store,
            vec![
                (room("!a:example.org"), joined),
                (room("!b:example.org"), Context::default()),
            ],
        );
        assert_eq!(next.len(), 2);
        assert_eq!(next[0], first);
        assert!(next[0].context().joined);
        assert!(next[1].room().is_some());
    }

    #[test]
    fn changed_room_bumps_version() {
        let store = gtk::gio::ListStore::new::<DirectoryRoom>();
        let first = DirectoryRoom::new(room("!a:example.org"), Context::default());
        store.append(&first);
        let mut changed = PublicRoom::bare("!a:example.org".try_into().expect("an ID"));
        changed.members = 9;
        let next = reuse(
            &store,
            vec![
                (Item::Heading("Rooms".to_owned()), Context::default()),
                (
                    Item::Room {
                        room: changed,
                        from_typed_room: true,
                    },
                    Context::default(),
                ),
            ],
        );
        assert!(next[0].room().is_none());
        assert_eq!(next[1], first, "kept object");
        assert!(next[1].is_lookup_result());
        assert_eq!(next[1].room().map(|r| r.members), Some(9));
        assert_eq!(first.version(), 1);
    }

    #[test]
    fn reuse_bumps_version_only_on_change() {
        let store = gtk::gio::ListStore::new::<DirectoryRoom>();
        let first = DirectoryRoom::new(room("!a:example.org"), Context::default());
        store.append(&first);
        reuse(&store, vec![(room("!a:example.org"), Context::default())]);
        assert_eq!(first.version(), 0);
        let flagged = Context {
            flagged: true,
            ..Context::default()
        };
        reuse(&store, vec![(room("!a:example.org"), flagged)]);
        assert_eq!(first.version(), 1, "ban tag redraws");
    }
}
