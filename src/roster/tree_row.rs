//! The row in the thread tree is a `gtk::TreeExpander` around a `RoomRow`, a compact thread
//! row, or a root row of the tree layout.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use super::*;

mod imp {
    use super::*;

    #[derive(Debug)]
    pub struct Parts {
        pub expander: gtk::TreeExpander,
        pub room_row: RoomRow,
        pub thread_box: gtk::Box,
        pub thread_preview: gtk::Label,
        pub thread_count: gtk::Label,
        pub space_box: gtk::Box,
        pub space_title: gtk::Label,
        pub space_badge: gtk::Label,
    }

    #[derive(Debug, Default)]
    pub struct RoomTreeRow {
        pub parts: OnceCell<Parts>,
        // The four handlers below are disconnected on unbind.
        /// `notify::thread-count` on the bound room, for the expander.
        pub count_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub bound_room: RefCell<Option<RoomObject>>,
        /// `notify::expanded` on the bound `TreeListRow`, stored with it for the collapsed set.
        pub expand_handler: RefCell<Option<(gtk::TreeListRow, glib::SignalHandlerId)>>,
        /// `notify::unread-count` on the bound space node, for the badge.
        pub node_handler:
            RefCell<Option<(super::super::tree::SpaceNodeObject, glib::SignalHandlerId)>>,
        /// A change to the bound thread, for its preview, count and accessible text.
        pub thread_handler: RefCell<Option<(ThreadObject, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RoomTreeRow {
        const NAME: &'static str = "BreveRoomTreeRow";
        type Type = super::RoomTreeRow;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for RoomTreeRow {
        #[expect(clippy::expect_used, reason = "build invariant")]
        fn constructed(&self) {
            self.parent_constructed();
            let expander = gtk::TreeExpander::new();
            expander.set_indent_for_depth(true);
            let room_row = RoomRow::default();
            expander.set_child(Some(&room_row));

            // Compact thread child row: "↳ preview   (N)".
            let thread_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            thread_box.set_margin_start(4);
            // A visual mark. The list item says "Thread" in text.
            let arrow = gtk::Label::builder()
                .label("↳")
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            arrow.add_css_class("dimmed");
            let preview = gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            preview.add_css_class("caption");
            let count = gtk::Label::new(None);
            count.add_css_class("dimmed");
            count.add_css_class("caption");
            count.add_css_class("numeric");
            thread_box.append(&arrow);
            thread_box.append(&preview);
            thread_box.append(&count);

            // Tree-layout header row: "Space name    (N)".
            let space_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            space_box.set_margin_top(2);
            space_box.set_margin_bottom(2);
            let space_title = gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            space_title.add_css_class("heading");
            let space_badge = gtk::Label::new(None);
            space_badge.set_visible(false);
            space_badge.set_css_classes(&["numeric", "space-badge"]);
            space_box.append(&space_title);
            space_box.append(&space_badge);

            self.obj().set_child(Some(&expander));
            let parts = Parts {
                expander,
                room_row,
                thread_box,
                thread_preview: preview,
                thread_count: count,
                space_box,
                space_title,
                space_badge,
            };
            self.parts.set(parts).expect("constructed runs once");
        }
    }

    impl RoomTreeRow {
        #[expect(clippy::expect_used, reason = "build invariant")]
        pub(super) fn parts(&self) -> &Parts {
            self.parts
                .get()
                .expect("the parts are built in constructed")
        }
    }

    impl WidgetImpl for RoomTreeRow {}
    impl BinImpl for RoomTreeRow {}
}

glib::wrapper! {
    pub struct RoomTreeRow(ObjectSubclass<imp::RoomTreeRow>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for RoomTreeRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RoomTreeRow {
    /// Binds a room (expandable) or a thread child (leaf). `item` takes focus and carries the
    /// row's accessible text.
    pub(crate) fn bind(&self, item: &gtk::ListItem, list_row: &gtk::TreeListRow) {
        let imp = self.imp();
        let parts = imp.parts();
        let expander = &parts.expander;
        expander.set_list_row(Some(list_row));
        self.unbind();

        let entry = list_row.item();
        if let Some(room) = entry.and_downcast::<RoomObject>() {
            let room_row = &parts.room_row;
            expander.set_child(Some(room_row));
            room_row.set_list_item(Some(item));
            room_row.bind(&room);
            // Now on screen, so retry the avatar if it didn't load.
            room.ensure_avatar();
            self.gate(&room);
            let handler =
                room.connect_thread_count_notify(weak!(self as this, move |room| this.gate(room)));
            imp.count_handler.replace(Some(handler));
            imp.bound_room.replace(Some(room));
        } else if let Some(thread) = list_row.item().and_downcast::<ThreadObject>() {
            expander.set_child(Some(&parts.thread_box));
            expander.set_hide_expander(true);
            expander.set_indent_for_icon(false);
            self.fill_thread(item, &thread);
            let item = item.downgrade();
            let handler = thread.connect_notify_local(
                None,
                weak!(self as this, move |thread, _| {
                    if let Some(item) = item.upgrade() {
                        this.fill_thread(&item, thread);
                    }
                }),
            );
            imp.thread_handler.replace(Some((thread, handler)));
        }
    }

    fn fill_thread(&self, item: &gtk::ListItem, thread: &ThreadObject) {
        let parts = self.imp().parts();
        let preview = thread.latest_preview();
        let preview = if preview.is_empty() {
            thread.root_preview()
        } else {
            preview
        };
        parts.thread_preview.set_label(&preview);
        parts
            .thread_count
            .set_label(&thread.reply_count().to_string());
        item.set_accessible_label(&thread_announcement(&preview, thread.reply_count()));
    }

    /// A root row also records its collapse state in `collapsed`, which
    /// [`super::RosterView::rebuild_tree`] applies.
    pub(crate) fn bind_tree(
        &self,
        item: &gtk::ListItem,
        list_row: &gtk::TreeListRow,
        collapsed: &Rc<RefCell<HashSet<String>>>,
    ) {
        self.bind(item, list_row);
        let imp = self.imp();
        let Some(node) = list_row
            .item()
            .and_downcast::<super::tree::SpaceNodeObject>()
        else {
            return;
        };
        let parts = imp.parts();
        let expander = &parts.expander;
        expander.set_child(Some(&parts.space_box));
        expander.set_hide_expander(false);
        expander.set_indent_for_icon(true);
        parts.space_title.set_label(&node.title());
        let badge = parts.space_badge.clone();
        let item = item.downgrade();
        let show = move |node: &super::tree::SpaceNodeObject| {
            show_count(&badge, node.unread_count());
            if let Some(item) = item.upgrade() {
                item.set_accessible_label(&crate::domain::announce::sentences([
                    node.title(),
                    unread_words(node.unread_count()),
                ]));
            }
        };
        show(&node);
        let handler = node.connect_unread_count_notify(show);
        imp.node_handler.replace(Some((node.clone(), handler)));

        // `rebuild_tree` sets the expansion. Never mutate a list model from a
        // factory bind callback. This only records the user's changes.
        let key = node.node_id();
        let handler = list_row.connect_expanded_notify(glib::clone!(
            #[strong]
            collapsed,
            move |row| {
                if row.is_expanded() {
                    collapsed.borrow_mut().remove(&key);
                } else {
                    collapsed.borrow_mut().insert(key.clone());
                }
            }
        ));
        imp.expand_handler
            .replace(Some((list_row.clone(), handler)));
    }

    // Tree layout shows the expander column. The unified list has none and uses the row toggle.
    fn gate(&self, room: &RoomObject) {
        let imp = self.imp();
        let parts = imp.parts();
        let expander = &parts.expander;
        let has = room.thread_count() > 0;
        let tree = reserves_expander(crate::settings::roster_layout());
        expander.set_hide_expander(!(tree && has));
        expander.set_indent_for_icon(tree);
        let list_row = expander.list_row();
        parts
            .room_row
            .offer_threads(list_row.as_ref().filter(|_| !tree && has));
    }

    pub(crate) fn unbind(&self) {
        let imp = self.imp();
        if let Some((row, handler)) = imp.expand_handler.take() {
            row.disconnect(handler);
        }
        if let Some((node, handler)) = imp.node_handler.take() {
            node.disconnect(handler);
        }
        if let Some((thread, handler)) = imp.thread_handler.take() {
            thread.disconnect(handler);
        }
        if let (Some(handler), Some(room)) =
            (imp.count_handler.take(), imp.bound_room.borrow().clone())
        {
            room.disconnect(handler);
        }
        if imp.bound_room.borrow().is_some() {
            imp.parts().room_row.unbind();
        }
        imp.bound_room.replace(None);
    }
}

pub(super) fn show_count(badge: &gtk::Label, count: u32) {
    let text = crate::domain::unread::badge(count);
    badge.set_visible(text.is_some());
    if let Some(text) = text {
        badge.set_label(&text);
    }
}

pub(super) fn unread_words(count: u32) -> String {
    if count == 0 {
        return String::new();
    }
    crate::support::i18n::ngettext("{n} unread message", "{n} unread messages", count)
}

const PREVIEW_CHARS: usize = 160;

fn thread_announcement(preview: &str, replies: u32) -> String {
    crate::domain::announce::sentences([
        gettextrs::gettext("Thread"),
        crate::support::chars::prefix(preview, PREVIEW_CHARS).to_owned(),
        crate::support::i18n::ngettext("{n} reply", "{n} replies", replies),
    ])
}

fn reserves_expander(layout: crate::settings::RosterLayout) -> bool {
    layout == crate::settings::RosterLayout::Tree
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_row_announces_reply_count() {
        assert_eq!(
            thread_announcement("Ana: see you", 3),
            "Thread. Ana: see you. 3 replies."
        );
        assert_eq!(unread_words(0), "");
        assert_eq!(unread_words(1), "1 unread message");
    }

    #[test]
    fn long_thread_announcement_is_cut() {
        let long = "a".repeat(64 * 1024);
        assert!(thread_announcement(&long, 1).chars().count() < PREVIEW_CHARS + 40);
    }

    #[test]
    fn only_tree_reserves_expander() {
        use crate::settings::RosterLayout;
        assert!(reserves_expander(RosterLayout::Tree));
        assert!(!reserves_expander(RosterLayout::Unified));
        assert!(!reserves_expander(RosterLayout::Sections));
    }

    #[test]
    fn thread_toggle_expands_its_room() {
        skip_without_gtk!();
        let store = gtk::gio::ListStore::new::<RoomObject>();
        store.append(&glib::Object::new::<RoomObject>());
        let model = gtk::TreeListModel::new(store, false, false, |_| {
            Some(gtk::gio::ListStore::new::<RoomObject>().upcast())
        });
        let list_row = model.row(0).expect("a row");
        let row = RoomRow::default();
        row.offer_threads(Some(&list_row));
        let toggle = row.imp().thread_toggle.get();
        assert!(toggle.is_visible());
        toggle.emit_clicked();
        assert!(list_row.is_expanded());
        assert_eq!(toggle.icon_name().as_deref(), Some("pan-down-symbolic"));
        row.offer_threads(None);
        assert!(!toggle.is_visible());
    }

    // A room change replaces its tree row, and GTK gives the new row no expansion.
    #[test]
    fn open_threads_survive_room_change() {
        skip_without_gtk!();
        let store = gtk::gio::ListStore::new::<RoomObject>();
        let room: RoomObject = glib::Object::new();
        room.set_room_id("!threads:example.org");
        store.append(&room);
        let model = gtk::TreeListModel::new(store.clone(), false, false, |_| {
            Some(gtk::gio::ListStore::new::<RoomObject>().upcast())
        });
        let row = RoomRow::default();
        row.bind(&room);
        // The expander holds its row. The model keeps a weak one.
        let first = model.row(0).expect("a row");
        row.offer_threads(Some(&first));
        row.imp().thread_toggle.get().emit_clicked();
        assert!(first.is_expanded());

        store.items_changed(0, 1, 1);
        let fresh = model.row(0).expect("a row");
        assert!(
            !fresh.is_expanded(),
            "GTK gives a replaced row no expansion"
        );
        row.offer_threads(Some(&fresh));
        let context = glib::MainContext::default();
        while context.iteration(false) {}
        assert!(fresh.is_expanded());
        assert_eq!(
            row.imp().thread_toggle.get().icon_name().as_deref(),
            Some("pan-down-symbolic"),
            "arrow follows own reopen"
        );

        row.imp().thread_toggle.get().emit_clicked();
        store.items_changed(0, 1, 1);
        let closed = model.row(0).expect("a row");
        row.offer_threads(Some(&closed));
        while context.iteration(false) {}
        assert!(!closed.is_expanded());
    }

    #[test]
    fn thread_arrow_is_wide_enough() {
        skip_without_gtk!();
        crate::test_support::load_app_style();
        let row = RoomRow::default();
        let toggle = row.imp().thread_toggle.get();
        toggle.set_visible(true);
        let (min, _, _, _) = toggle.measure(gtk::Orientation::Horizontal, -1);
        assert!(min >= 32, "arrow {min} px wide");
    }
}
