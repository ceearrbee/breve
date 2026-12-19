//! The grouped layout is one list with a heading row, then its rooms, for each group. Only a direct
//! child of a scrolled window binds every row, while inside a box a `GtkListView` binds about 200.

use std::cell::Cell;
use std::rc::Rc;

use gtk::gio;

use super::*;
use crate::support::widgets::SetClass;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    Invites,
    ServerNotices,
    PossibleSpam,
    Direct,
    Favourites,
    Rooms,
    LowPriority,
}

impl Group {
    pub(super) const ALL: [Self; 7] = [
        Self::Invites,
        Self::ServerNotices,
        Self::PossibleSpam,
        Self::Direct,
        Self::Favourites,
        Self::Rooms,
        Self::LowPriority,
    ];

    fn title(self) -> String {
        match self {
            Self::Invites => gettextrs::gettext("Invites"),
            Self::ServerNotices => gettextrs::gettext("Server Notices"),
            Self::PossibleSpam => gettextrs::gettext("Possible Spam"),
            Self::Direct => gettextrs::gettext("Direct Messages"),
            Self::Favourites => gettextrs::gettext("Favorites"),
            Self::Rooms => gettextrs::gettext("Rooms"),
            Self::LowPriority => gettextrs::gettext("Low Priority"),
        }
    }

    fn accent(self) -> bool {
        matches!(self, Self::Invites | Self::ServerNotices | Self::Favourites)
    }

    // An invite waits for an answer. Its group doesn't collapse and has no count.
    fn collapses(self) -> bool {
        self != Self::Invites
    }

    // Possible Spam starts closed. The user opens it on purpose.
    fn starts_open(self) -> bool {
        !matches!(self, Self::LowPriority | Self::PossibleSpam)
    }

    fn rooms(self, roster: &Roster) -> &gtk::FilterListModel {
        match self {
            Self::Invites => &roster.plain_invites,
            Self::ServerNotices => &roster.server_notices,
            Self::PossibleSpam => &roster.suspect_invites,
            Self::Direct => &roster.direct,
            Self::Favourites => &roster.favourites,
            Self::Rooms => &roster.rooms,
            Self::LowPriority => &roster.low_priority,
        }
    }
}

mod heading_imp {
    use glib::Properties;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use std::cell::{Cell, RefCell};

    #[derive(Debug, Default, Properties)]
    #[properties(wrapper_type = super::GroupHeading)]
    pub struct GroupHeading {
        #[property(get, set)]
        pub title: RefCell<String>,
        #[property(get, set)]
        pub accent: Cell<bool>,
        #[property(get, set)]
        pub collapses: Cell<bool>,
        /// Rooms of the group after the search and filters.
        #[property(get, set)]
        pub count: Cell<u32>,
        /// Unread messages in the group's rooms, also while collapsed.
        #[property(get, set)]
        pub unread: Cell<u32>,
        #[property(get, set)]
        pub expanded: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GroupHeading {
        const NAME: &'static str = "BreveGroupHeading";
        type Type = super::GroupHeading;
    }

    #[glib::derived_properties]
    impl ObjectImpl for GroupHeading {}
}

glib::wrapper! {
    pub struct GroupHeading(ObjectSubclass<heading_imp::GroupHeading>);
}

impl GroupHeading {
    fn new(group: Group) -> Self {
        glib::Object::builder()
            .property("title", group.title())
            .property("accent", group.accent())
            .property("collapses", group.collapses())
            .property("expanded", group.starts_open())
            .build()
    }
}

/// One model with a heading, then the group's rooms while it is open. A room expands to show
/// its threads. A group with no rooms shows no heading.
pub(super) fn grouped_model(roster: &Roster) -> gtk::TreeListModel {
    let groups = gio::ListStore::new::<gio::ListModel>();
    for group in Group::ALL {
        groups.append(&group_part(group, group.rooms(roster)));
    }
    let flat = gtk::FlattenListModel::new(Some(groups));
    let stores = roster.thread_stores();
    gtk::TreeListModel::new(flat, false, false, move |item| {
        let room = item
            .downcast_ref::<RoomObject>()
            .filter(|room| !room.is_invite())?;
        Some(
            stores
                .borrow_mut()
                .entry(room.room_id())
                .or_insert_with(gio::ListStore::new::<ThreadObject>)
                .clone()
                .upcast::<gio::ListModel>(),
        )
    })
}

fn group_part(group: Group, rooms: &gtk::FilterListModel) -> gtk::FlattenListModel {
    let heading = GroupHeading::new(group);
    let slot = gio::ListStore::new::<GroupHeading>();
    let total = glib::clone!(
        #[weak]
        heading,
        #[weak]
        rooms,
        move || {
            let unread = crate::models::unread_total_of(&rooms);
            if heading.unread() != unread {
                heading.set_unread(unread);
            }
        }
    );
    total();
    // A catch-up sync changes rooms one at a time, and the total reads every room.
    let total = crate::support::debounce::coalesce(0, total);
    let show = glib::clone!(
        #[strong]
        heading,
        #[strong]
        slot,
        move |rooms: &gtk::FilterListModel| {
            let count = rooms.n_items();
            heading.set_count(count);
            total();
            match (count > 0, slot.n_items() > 0) {
                (true, false) => slot.append(&heading),
                (false, true) => slot.remove_all(),
                _ => {}
            }
        }
    );
    show(rooms);
    rooms.connect_items_changed(move |rooms, _, _, _| show(rooms));

    let body = gtk::FilterListModel::new(
        heading.expanded().then(|| rooms.clone()),
        None::<gtk::Filter>,
    );
    // Held weakly, as the rooms hold the heading through `show` and the parts hold the body.
    heading.connect_expanded_notify(glib::clone!(
        #[weak]
        body,
        #[weak]
        rooms,
        move |heading| body_follows(heading, &body, &rooms)
    ));

    let parts = gio::ListStore::new::<gio::ListModel>();
    parts.append(&slot);
    parts.append(&body);
    gtk::FlattenListModel::new(Some(parts))
}

fn body_follows(heading: &GroupHeading, body: &gtk::FilterListModel, rooms: &gtk::FilterListModel) {
    body.set_model(heading.expanded().then_some(rooms));
}

pub(super) fn toggle(item: &glib::Object) -> bool {
    let Some(heading) = item.downcast_ref::<GroupHeading>() else {
        return false;
    };
    if heading.collapses() {
        heading.set_expanded(!heading.expanded());
    }
    true
}

mod row_imp {
    use std::cell::{OnceCell, RefCell};

    use super::*;

    #[derive(Debug, Default)]
    pub struct GroupRow {
        pub heading: OnceCell<(gtk::Expander, gtk::Box, gtk::Label, gtk::Label, gtk::Label)>,
        pub plain: OnceCell<gtk::Label>,
        pub invite: OnceCell<InviteRow>,
        pub room: OnceCell<RoomTreeRow>,
        pub bindings: RefCell<Vec<glib::Binding>>,
        pub heading_watch: RefCell<Option<(super::GroupHeading, glib::SignalHandlerId)>>,
        pub kind: std::cell::Cell<super::RowKind>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GroupRow {
        const NAME: &'static str = "BreveGroupRow";
        type Type = super::GroupRow;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for GroupRow {}

    impl WidgetImpl for GroupRow {
        fn realize(&self) {
            self.parent_realize();
            self.obj().style_list_row();
        }
    }
    impl BinImpl for GroupRow {}
}

glib::wrapper! {
    /// A heading, an invite or a room with its threads. Each kind of child is built the
    /// first time the row shows one.
    pub struct GroupRow(ObjectSubclass<row_imp::GroupRow>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for GroupRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowKind {
    #[default]
    Room,
    Heading,
    PlainHeading,
    Invite,
}

// Defined in `src/style/list.css`.
const ROW_CLASSES: [&str; 3] = ["group-heading", "plain", "group-invite"];

impl RowKind {
    fn row_classes(self) -> &'static [&'static str] {
        match self {
            Self::Room => &[],
            Self::Heading => &["group-heading"],
            Self::PlainHeading => &["group-heading", "plain"],
            Self::Invite => &["group-invite"],
        }
    }
}

impl GroupRow {
    fn bind(&self, item: &gtk::ListItem, list_row: &gtk::TreeListRow, avatars: bool) {
        self.unbind();
        let entry = list_row.item();
        if let Some(heading) = entry.and_downcast_ref::<GroupHeading>() {
            self.show_heading(heading, avatars);
            self.bind_heading_label(item, heading);
            self.restyle(avatars);
            item.set_activatable(heading.collapses());
            item.set_selectable(false);
            self.set_kind(if heading.collapses() {
                RowKind::Heading
            } else {
                RowKind::PlainHeading
            });
            return;
        }
        item.set_selectable(true);
        if let Some(room) = entry
            .and_downcast_ref::<RoomObject>()
            .filter(|r| r.is_invite())
        {
            // An invite is answered through its own buttons, and a click opens nothing.
            item.set_activatable(false);
            self.set_kind(RowKind::Invite);
            let invite = self.imp().invite.get_or_init(InviteRow::default);
            self.set_child(Some(invite));
            invite.bind(room);
            self.restyle(avatars);
            item.set_accessible_label(&super::invite::invite_words(&room.display_name()));
            return;
        }
        item.set_activatable(true);
        self.set_kind(RowKind::Room);
        let room = self.imp().room.get_or_init(RoomTreeRow::default);
        self.set_child(Some(room));
        room.bind(item, list_row);
    }

    // Sets the accessible text of the focusable list item of `heading` and keeps it
    // current. The badge and the count are numbers only.
    fn bind_heading_label(&self, item: &gtk::ListItem, heading: &GroupHeading) {
        let item = item.downgrade();
        let update = move |heading: &GroupHeading| {
            if let Some(item) = item.upgrade() {
                item.set_accessible_label(&heading_announcement(
                    &heading.title(),
                    heading.collapses().then(|| heading.count()),
                    heading.unread(),
                    heading.expanded(),
                ));
            }
        };
        update(heading);
        let handler = heading.connect_notify_local(None, move |heading, _| update(heading));
        self.imp()
            .heading_watch
            .replace(Some((heading.clone(), handler)));
    }

    fn set_kind(&self, kind: RowKind) {
        self.imp().kind.set(kind);
        self.style_list_row();
    }

    // Adds the class of the row kind for `src/style/list.css`. Only on a realized row:
    // during its first bind the list row is not in the list yet and holds a floating
    // reference, which a Rust handle sinks and then frees.
    fn style_list_row(&self) {
        if !self.is_realized() {
            return;
        }
        let Some(row) = self.parent() else {
            return;
        };
        let classes = self.imp().kind.get().row_classes();
        for class in ROW_CLASSES {
            row.set_class(class, classes.contains(&class));
        }
    }

    fn show_heading(&self, heading: &GroupHeading, avatars: bool) {
        if !heading.collapses() {
            let plain = self.imp().plain.get_or_init(|| {
                let label = gtk::Label::builder().xalign(0.0).build();
                label.add_css_class("roster-section");
                label
            });
            plain.set_label(&heading.title());
            plain.set_class("breve-ink", heading.accent());
            plain.set_visible(!avatars);
            self.set_child(Some(plain));
            crate::onboarding::tips::maybe_show_on_map(
                crate::onboarding::state::TipId::InviteArrived,
                self.upcast_ref(),
            );
            return;
        }
        let (expander, words, title, count, unread) = self.imp().heading.get_or_init(build_heading);
        self.set_child(Some(expander));
        // The avatars-only stage removes the text (see `collapse::restyle`).
        words.set_visible(!avatars);
        title.set_label(&heading.title());
        title.set_class("breve-ink", heading.accent());
        let bindings = vec![
            heading
                .bind_property("count", count, "label")
                .transform_to(|_, count: u32| Some(count.to_string()))
                .sync_create()
                .build(),
            heading
                .bind_property("expanded", expander, "expanded")
                .sync_create()
                .build(),
            heading
                .bind_property("unread", unread, "label")
                .transform_to(|_, count: u32| crate::domain::unread::badge(count))
                .sync_create()
                .build(),
            heading
                .bind_property("unread", unread, "visible")
                .transform_to(|_, count: u32| Some(count > 0))
                .sync_create()
                .build(),
            heading
                .bind_property("unread", unread, "tooltip-text")
                .transform_to(|_, count: u32| Some(unread_tooltip(count)))
                .sync_create()
                .build(),
        ];
        self.imp().bindings.replace(bindings);
    }

    /// At the avatars stage a heading shows no text. Its name becomes a tooltip, and an
    /// invite shows only its avatar.
    pub(super) fn restyle(&self, avatars: bool) {
        let imp = self.imp();
        let heading = imp
            .heading_watch
            .borrow()
            .as_ref()
            .map(|(heading, _)| heading.title());
        self.set_tooltip_text(heading.filter(|_| avatars).as_deref());
        if imp.kind.get() == RowKind::Invite {
            if let Some(invite) = imp.invite.get() {
                invite.collapse_to_avatar(avatars);
            }
        }
    }

    fn unbind(&self) {
        if let Some((heading, handler)) = self.imp().heading_watch.take() {
            heading.disconnect(handler);
        }
        self.set_tooltip_text(None);
        for binding in self.imp().bindings.take() {
            binding.unbind();
        }
        if let Some(invite) = self.imp().invite.get() {
            invite.unbind();
        }
        if let Some(room) = self.imp().room.get() {
            room.unbind();
        }
    }
}

// Expander with no child, showing the arrow, the title and the count. The row takes the click
// and the expander takes none.
fn build_heading() -> (gtk::Expander, gtk::Box, gtk::Label, gtk::Label, gtk::Label) {
    let title = gtk::Label::builder().xalign(0.0).hexpand(true).build();
    title.add_css_class("roster-section");
    let count = gtk::Label::new(None);
    count.add_css_class("dimmed");
    count.add_css_class("numeric");
    let unread = gtk::Label::new(None);
    unread.set_css_classes(&["numeric", "space-badge"]);
    unread.set_valign(gtk::Align::Center);
    unread.set_visible(false);
    let heading = gtk::Box::builder().spacing(6).hexpand(true).build();
    heading.add_css_class("roster-heading");
    heading.append(&title);
    heading.append(&unread);
    heading.append(&count);
    let expander = gtk::Expander::builder()
        .label_widget(&heading)
        .can_target(false)
        .focusable(false)
        .build();
    (expander, heading, title, count, unread)
}

fn unread_tooltip(count: u32) -> String {
    crate::support::i18n::ngettext(
        "{n} unread message in this section",
        "{n} unread messages in this section",
        count,
    )
}

// Accessible text of a heading row. `count` is `None` for a group that does not collapse.
fn heading_announcement(title: &str, count: Option<u32>, unread: u32, expanded: bool) -> String {
    let Some(count) = count else {
        return crate::domain::announce::sentences([title.to_owned()]);
    };
    crate::domain::announce::sentences([
        title.to_owned(),
        crate::support::i18n::ngettext("{n} conversation", "{n} conversations", count),
        super::tree_row::unread_words(unread),
        if expanded {
            gettextrs::gettext("Open")
        } else {
            gettextrs::gettext("Closed")
        },
    ])
}

/// `avatars` is set while the buddy list shows avatars only, the stage with no text.
pub(super) fn grouped_factory(avatars: &Rc<Cell<bool>>) -> gtk::SignalListItemFactory {
    let avatars = avatars.clone();
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        list_item(item).set_child(Some(&GroupRow::default()));
    });
    factory.connect_bind(move |_, item| {
        let item = list_item(item);
        if let (Some(row), Some(list_row)) = (
            item.child().and_downcast::<GroupRow>(),
            item.item().and_downcast::<gtk::TreeListRow>(),
        ) {
            row.bind(item, &list_row, avatars.get());
        }
    });
    factory.connect_unbind(|_, item| {
        if let Some(row) = list_item(item).child().and_downcast::<GroupRow>() {
            row.unbind();
        }
    });
    factory
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;

    use super::{grouped_model, toggle, GroupHeading};
    use crate::models::{RoomObject, Roster};

    fn room(id: &str, direct: bool, invite: bool) -> RoomObject {
        let room: RoomObject = glib::Object::new();
        room.set_room_id(id);
        room.set_is_direct(direct);
        room.set_is_invite(invite);
        room
    }

    // Each row as text: `# title count` for a heading, the room ID for a room.
    fn rows(model: &gtk::TreeListModel) -> Vec<String> {
        crate::support::list_model::items::<gtk::TreeListRow>(model)
            .filter_map(|row| row.item())
            .map(|item| match item.downcast::<GroupHeading>() {
                Ok(heading) => format!("# {} {}", heading.title(), heading.count()),
                Err(item) => item.downcast::<RoomObject>().expect("a room").room_id(),
            })
            .collect()
    }

    #[test]
    fn group_is_heading_then_rooms() {
        skip_without_gtk!();
        let roster = Roster::new();
        roster.insert_synthetic(&room("!dm:example.org", true, false));
        roster.insert_synthetic(&room("!room:example.org", false, false));
        let model = grouped_model(&roster);
        assert_eq!(
            rows(&model),
            [
                "# Direct Messages 1",
                "!dm:example.org",
                "# Rooms 1",
                "!room:example.org"
            ]
        );

        roster.insert_synthetic(&room("!invite:example.org", false, true));
        assert_eq!(rows(&model)[..2], ["# Invites 1", "!invite:example.org"]);
    }

    #[test]
    fn suspect_invite_collapses_to_spam() {
        skip_without_gtk!();
        let roster = Roster::new();
        roster.insert_synthetic(&room("!invite:example.org", false, true));
        roster.insert_synthetic(&room("!spam-grouped:example.org", false, true));
        let model = grouped_model(&roster);
        crate::models::invite_risk::mark("!spam-grouped:example.org", true);
        assert_eq!(
            rows(&model),
            ["# Invites 1", "!invite:example.org", "# Possible Spam 1"]
        );
        crate::models::invite_risk::mark("!spam-grouped:example.org", false);
        assert_eq!(rows(&model)[0], "# Invites 2");
    }

    #[test]
    fn heading_collapses_its_group() {
        skip_without_gtk!();
        let roster = Roster::new();
        roster.insert_synthetic(&room("!dm:example.org", true, false));
        roster.insert_synthetic(&room("!invite:example.org", false, true));
        let model = grouped_model(&roster);
        let heading = |title: &str| {
            crate::support::list_model::items::<gtk::TreeListRow>(&model)
                .filter_map(|row| row.item().and_downcast::<GroupHeading>())
                .find(|heading| heading.title() == title)
                .expect("the heading")
        };

        assert!(toggle(heading("Direct Messages").upcast_ref()));
        assert_eq!(
            rows(&model),
            ["# Invites 1", "!invite:example.org", "# Direct Messages 1"]
        );
        toggle(heading("Invites").upcast_ref());
        assert_eq!(rows(&model).len(), 3, "the invites stay open");
        toggle(heading("Direct Messages").upcast_ref());
        assert_eq!(rows(&model).len(), 4);
        assert!(!toggle(room("!x:example.org", false, false).upcast_ref()));
    }

    #[test]
    fn burst_sums_unread_once_idle() {
        skip_without_gtk!();
        let roster = Roster::new();
        roster.insert_synthetic(&room("!a:example.org", false, false));
        let model = grouped_model(&roster);
        let rooms = crate::support::list_model::items::<gtk::TreeListRow>(&model)
            .filter_map(|row| row.item().and_downcast::<GroupHeading>())
            .find(|heading| heading.title() == "Rooms")
            .expect("the heading");
        for id in ["!b:example.org", "!c:example.org"] {
            let busy = room(id, false, false);
            busy.set_unread_count(2);
            roster.insert_synthetic(&busy);
        }
        assert_eq!(rooms.unread(), 0);
        crate::test_support::pump();
        assert_eq!(rooms.unread(), 4);
    }

    #[test]
    fn group_heading_sums_unread_counts() {
        skip_without_gtk!();
        let roster = Roster::new();
        let busy = room("!a:example.org", false, false);
        busy.set_unread_count(5);
        let muted = room("!b:example.org", false, false);
        muted.set_unread_count(9);
        muted.set_mention_count(1);
        muted.set_is_muted(true);
        roster.insert_synthetic(&busy);
        roster.insert_synthetic(&muted);
        let model = grouped_model(&roster);
        let rooms = crate::support::list_model::items::<gtk::TreeListRow>(&model)
            .filter_map(|row| row.item().and_downcast::<GroupHeading>())
            .find(|heading| heading.title() == "Rooms")
            .expect("the heading");
        assert_eq!(rooms.unread(), 6);
        assert!(toggle(rooms.upcast_ref()));
        assert_eq!(rooms.unread(), 6, "folded group keeps count");
    }

    #[test]
    fn heading_states_numbers_in_words() {
        assert_eq!(
            super::heading_announcement("Rooms", Some(4), 2, true),
            "Rooms. 4 conversations. 2 unread messages. Open."
        );
        assert_eq!(
            super::heading_announcement("Rooms", Some(1), 0, false),
            "Rooms. 1 conversation. Closed."
        );
        assert_eq!(
            super::heading_announcement("Invites", None, 0, true),
            "Invites."
        );
    }
}
