//! Quick switcher (Ctrl+K) that jumps to a room, invitation or space.
//! A typed room alias or user ID gets its own row that opens it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

#[derive(Clone, Debug)]
pub(crate) struct SwitcherEntry {
    pub room_id: String,
    pub name: String,
    /// Parent space name, or "Space" or "Invitation" for those entries.
    pub subtitle: String,
    /// `None` shows the initials.
    pub avatar: Option<gtk::gdk::Paintable>,
    /// A direct message gets a round avatar, a room a rounded square.
    pub direct: bool,
}

mod imp {
    use adw::subclass::prelude::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/quick_switcher.ui")]
    pub struct QuickSwitcher {
        #[template_child]
        pub search: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub search_all: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub search_all_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub open_id_row: TemplateChild<adw::ActionRow>,
    }

    impl std::fmt::Debug for QuickSwitcher {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("QuickSwitcher").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for QuickSwitcher {
        const NAME: &'static str = "QuickSwitcher";
        type Type = super::QuickSwitcher;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for QuickSwitcher {}
    impl WidgetImpl for QuickSwitcher {}
    impl AdwDialogImpl for QuickSwitcher {}
}

glib::wrapper! {
    pub struct QuickSwitcher(ObjectSubclass<imp::QuickSwitcher>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

// Rank per room ID for the current query. A room with no rank is hidden.
type Ranks = Rc<RefCell<HashMap<String, usize>>>;

fn entry_of(item: &glib::Object) -> Option<std::cell::Ref<'_, SwitcherEntry>> {
    item.downcast_ref::<glib::BoxedAnyObject>()
        .and_then(|boxed| boxed.try_borrow::<SwitcherEntry>().ok())
}

// `None` for an item the query filters out.
fn rank_of(ranks: &HashMap<String, usize>, item: &glib::Object) -> Option<usize> {
    entry_of(item).and_then(|entry| ranks.get(&entry.room_id).copied())
}

/// `entries` are ordered most recently opened first. `on_open` receives the selected room ID.
pub(crate) fn present(
    parent: &impl IsA<gtk::Widget>,
    entries: Vec<SwitcherEntry>,
    on_open: Rc<dyn Fn(String)>,
) -> QuickSwitcher {
    let dialog: QuickSwitcher = glib::Object::new();
    crate::support::dialog::close_on_ctrl_w(&dialog);
    let search = dialog.imp().search.get();
    let list = dialog.imp().list.get();

    let ranks: Ranks = Rc::new(RefCell::new(positions(&entries, "")));
    let store = gio::ListStore::new::<glib::BoxedAnyObject>();
    let objects: Vec<glib::BoxedAnyObject> = entries
        .iter()
        .cloned()
        .map(glib::BoxedAnyObject::new)
        .collect();
    store.extend_from_slice(&objects);
    let (filter, sorter, shown) = ranked_model(&store, &ranks);
    bind_rows(&list, &shown);
    // Set after the bind: binding empties the list and can remove the placeholder.
    list.set_placeholder(Some(&placeholder(entries.is_empty())));
    select_first(&list);

    list.connect_row_activated(glib::clone!(
        #[weak]
        dialog,
        #[strong]
        shown,
        move |_, row| {
            let item = u32::try_from(row.index())
                .ok()
                .and_then(|index| shown.item(index));
            let id = item
                .as_ref()
                .and_then(entry_of)
                .map(|entry| entry.room_id.clone());
            if let Some(id) = id {
                on_open(id);
                dialog.close();
            }
        }
    ));

    // A fuzzy filter that keeps a row selected, so Enter always has a target.
    let search_all = dialog.imp().search_all.get();
    let search_all_row = dialog.imp().search_all_row.get();
    let open_id_row = dialog.imp().open_id_row.get();
    search.connect_search_changed(weak!(list, move |entry| {
        ranks.replace(positions(&entries, &entry.text()));
        filter.changed(gtk::FilterChange::Different);
        sorter.changed(gtk::SorterChange::Different);
        select_first(&list);
        let words = entry.text();
        search_all.set_visible(!words.trim().is_empty());
        search_all_row.set_subtitle(&glib::markup_escape_text(words.trim()));
        show_open_row(&open_id_row, typed_id(&words).as_ref());
    },));
    connect_search_all_row(&dialog, &search);
    connect_open_id_row(&dialog, &search);

    search.connect_activate(weak!(list, move |entry| {
        // A fully typed alias or user ID is the one to open.
        if typed_id(&entry.text()).is_some() {
            if let Some(dialog) = list.ancestor(QuickSwitcher::static_type()) {
                if let Some(dialog) = dialog.downcast_ref::<QuickSwitcher>() {
                    adw::prelude::ActionRowExt::activate(&*dialog.imp().open_id_row);
                }
            }
            return;
        }
        let row = list.selected_row().or_else(|| list.row_at_index(0));
        if let Some(row) = row {
            row.activate();
        } else if let Some(dialog) = list.ancestor(QuickSwitcher::static_type()) {
            // With no matching room, Enter searches messages.
            if let Some(dialog) = dialog.downcast_ref::<QuickSwitcher>() {
                adw::prelude::ActionRowExt::activate(&*dialog.imp().search_all_row);
            }
        }
    }));

    let key = gtk::EventControllerKey::new();
    key.connect_key_pressed(glib::clone!(
        #[weak]
        list,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _, _| {
            if keyval == gtk::gdk::Key::Down {
                if let Some(row) = list.selected_row().or_else(|| list.row_at_index(0)) {
                    list.select_row(Some(&row));
                    row.grab_focus();
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        }
    ));
    search.add_controller(key);

    dialog.present(Some(parent));
    search.grab_focus();
    dialog
}

fn connect_search_all_row(dialog: &QuickSwitcher, search: &gtk::SearchEntry) {
    dialog.imp().search_all_row.connect_activated(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        search,
        move |_| {
            let words = search.text().trim().to_owned();
            if words.is_empty() {
                return;
            }
            dialog.close();
            if let Some(app) = gtk::gio::Application::default() {
                app.activate_action("search-for", Some(&words.to_variant()));
            }
        }
    ));
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TypedId {
    Room(String),
    User(String),
}

/// Parses `text` as `#alias:server` or `@user:server`. Room IDs are skipped, as nobody types
/// one.
pub(crate) fn typed_id(text: &str) -> Option<TypedId> {
    use matrix_sdk::ruma::{RoomAliasId, UserId};
    let text = text.trim();
    if RoomAliasId::parse(text).is_ok() {
        Some(TypedId::Room(text.to_owned()))
    } else if UserId::parse(text).is_ok() {
        Some(TypedId::User(text.to_owned()))
    } else {
        None
    }
}

impl TypedId {
    // `matrix.to` link for the app's link router, which opens a joined room, asks before joining,
    // and opens or starts a DM with a user.
    fn link(&self) -> String {
        let (Self::Room(address) | Self::User(address)) = self;
        format!("https://matrix.to/#/{address}")
    }

    fn title(&self) -> String {
        let (Self::Room(address) | Self::User(address)) = self;
        gettextrs::gettext("Open {address}").replace("{address}", address)
    }

    fn subtitle(&self) -> String {
        match self {
            Self::Room(_) => gettextrs::gettext("Open this room, or join it"),
            Self::User(_) => gettextrs::gettext("Open the direct message, or start one"),
        }
    }
}

fn show_open_row(row: &adw::ActionRow, address: Option<&TypedId>) {
    row.set_visible(address.is_some());
    if let Some(address) = address {
        row.set_title(&glib::markup_escape_text(&address.title()));
        row.set_subtitle(&glib::markup_escape_text(&address.subtitle()));
    }
}

fn connect_open_id_row(dialog: &QuickSwitcher, search: &gtk::SearchEntry) {
    dialog.imp().open_id_row.connect_activated(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        search,
        move |_| {
            let Some(address) = typed_id(&search.text()) else {
                return;
            };
            dialog.close();
            crate::application::open_matrix_uri(&address.link());
        }
    ));
}

// The filter and sorter re-read `ranks` after every change.
fn ranked_model(
    store: &gio::ListStore,
    ranks: &Ranks,
) -> (gtk::CustomFilter, gtk::CustomSorter, gtk::SortListModel) {
    let kept = Rc::clone(ranks);
    let filter = gtk::CustomFilter::new(move |item| rank_of(&kept.borrow(), item).is_some());
    let order = Rc::clone(ranks);
    let sorter = gtk::CustomSorter::new(move |a, b| {
        let ranks = order.borrow();
        rank_of(&ranks, a).cmp(&rank_of(&ranks, b)).into()
    });
    let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
    let ordered = gtk::SortListModel::new(Some(filtered), Some(sorter.clone()));
    (filter, sorter, ordered)
}

// One row per room for the switcher's lifetime. A new query moves rows instead of rebuilding.
fn bind_rows(list: &gtk::ListBox, model: &gtk::SortListModel) {
    let made: Rc<RefCell<HashMap<String, adw::ActionRow>>> = Rc::default();
    list.bind_model(Some(model), move |item| {
        let Some(entry) = entry_of(item).map(|entry| entry.clone()) else {
            return gtk::ListBoxRow::new().upcast();
        };
        let known = made.borrow().get(&entry.room_id).cloned();
        if let Some(row) = known {
            return row.upcast();
        }
        let row = entry_row(&entry);
        made.borrow_mut().insert(entry.room_id, row.clone());
        row.upcast()
    });
}

fn entry_row(entry: &SwitcherEntry) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&entry.name))
        .activatable(true)
        .build();
    if !entry.subtitle.is_empty() {
        row.set_subtitle(&glib::markup_escape_text(&entry.subtitle));
    }
    let avatar = adw::Avatar::new(32, Some(&entry.name), true);
    avatar.set_custom_image(entry.avatar.as_ref());
    if !entry.direct {
        avatar.add_css_class("room-avatar");
    }
    row.add_prefix(&avatar);
    row
}

fn select_first(list: &gtk::ListBox) {
    if let Some(first) = list.row_at_index(0) {
        list.select_row(Some(&first));
    }
}

fn empty_text(no_conversations: bool) -> String {
    if no_conversations {
        gettextrs::gettext("You have no conversations yet.")
    } else {
        gettextrs::gettext("No conversations match your search.")
    }
}

fn placeholder(no_conversations: bool) -> gtk::Label {
    gtk::Label::builder()
        .label(empty_text(no_conversations))
        .wrap(true)
        .justify(gtk::Justification::Center)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .css_classes(["dimmed"])
        .build()
}

const MAX_ROWS: usize = 50;

// An empty query keeps the given order.
fn ranked<'a>(entries: &'a [SwitcherEntry], query: &str) -> Vec<&'a SwitcherEntry> {
    let by_id: HashMap<&str, &SwitcherEntry> = entries
        .iter()
        .map(|entry| (entry.room_id.as_str(), entry))
        .collect();
    let pairs = entries
        .iter()
        .map(|e| (e.room_id.as_str(), e.name.as_str()));
    crate::navigation::rank(query, pairs)
        .into_iter()
        .filter_map(|room_id| by_id.get(room_id).copied())
        .take(MAX_ROWS)
        .collect()
}

// Rank 0 is the best match.
fn positions(entries: &[SwitcherEntry], query: &str) -> HashMap<String, usize> {
    ranked(entries, query)
        .into_iter()
        .enumerate()
        .map(|(rank, entry)| (entry.room_id.clone(), rank))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::SwitcherEntry;

    #[test]
    fn template_loads_query_narrows() {
        use adw::prelude::*;
        use adw::subclass::prelude::*;

        skip_without_gtk!();
        let window = adw::Window::new();
        let entries = vec![
            entry("!a:example.org", "Alpha"),
            entry("!b:example.org", "Beta"),
        ];
        super::present(&window, entries, std::rc::Rc::new(|_| {}));
        let dialog = window
            .visible_dialog()
            .and_downcast::<super::QuickSwitcher>()
            .expect("the switcher shows");
        let list = dialog.imp().list.get();
        assert!(list.row_at_index(1).is_some());
        dialog.imp().search.set_text("Beta");
        // The search entry delays its search-changed signal, so emit it directly.
        dialog
            .imp()
            .search
            .emit_by_name::<()>("search-changed", &[]);
        assert!(list.row_at_index(1).is_none(), "one match");
        dialog.imp().search.set_text("zzzz");
        dialog
            .imp()
            .search
            .emit_by_name::<()>("search-changed", &[]);
        assert!(list.row_at_index(0).is_none());
        let placeholder = list
            .last_child()
            .and_downcast::<gtk::Label>()
            .expect("the list has a placeholder");
        assert_eq!(placeholder.label(), super::empty_text(false));
        window.destroy();
    }

    #[test]
    fn empty_list_says_why() {
        assert_ne!(super::empty_text(true), super::empty_text(false));
    }

    fn entry(room_id: &str, name: &str) -> SwitcherEntry {
        SwitcherEntry {
            room_id: room_id.to_owned(),
            name: name.to_owned(),
            subtitle: String::new(),
            avatar: None,
            direct: false,
        }
    }

    #[test]
    fn long_list_shows_best_rows() {
        let entries: Vec<SwitcherEntry> = (0..500)
            .map(|n| entry(&format!("!r{n}:example.org"), &format!("Room {n}")))
            .collect();
        let all = super::ranked(&entries, "");
        assert_eq!(all.len(), super::MAX_ROWS);
        assert_eq!(all[0].room_id, "!r0:example.org", "order kept");
        let hit = super::ranked(&entries, "Room 499");
        assert_eq!(hit[0].room_id, "!r499:example.org");
    }

    #[test]
    fn positions_rank_matches_only() {
        let entries = [
            entry("!b:example.org", "Bravo"),
            entry("!a:example.org", "Alpha"),
        ];
        let all = super::positions(&entries, "");
        assert_eq!(all.get("!b:example.org"), Some(&0));
        assert_eq!(all.get("!a:example.org"), Some(&1));
        let hit = super::positions(&entries, "alp");
        assert_eq!(hit.get("!a:example.org"), Some(&0));
        assert!(!hit.contains_key("!b:example.org"));
        assert!(super::positions(&entries, "zzzz").is_empty());
        assert!(super::positions(&[], "").is_empty());
    }

    #[test]
    fn filter_reuses_matching_row() {
        use adw::prelude::*;
        use adw::subclass::prelude::*;

        skip_without_gtk!();
        let window = adw::Window::new();
        let entries = vec![
            entry("!b:example.org", "Bravo"),
            entry("!a:example.org", "Alpha"),
        ];
        super::present(&window, entries, std::rc::Rc::new(|_| {}));
        let dialog = window
            .visible_dialog()
            .and_downcast::<super::QuickSwitcher>()
            .expect("the switcher shows");
        let list = dialog.imp().list.get();
        let alpha = list.row_at_index(1).expect("the second row");
        let search = |text: &str| {
            dialog.imp().search.set_text(text);
            dialog
                .imp()
                .search
                .emit_by_name::<()>("search-changed", &[]);
        };
        search("alp");
        assert_eq!(list.row_at_index(0).as_ref(), Some(&alpha));
        assert!(list.row_at_index(1).is_none());
        assert_eq!(list.selected_row().as_ref(), Some(&alpha));
        search("");
        assert_eq!(list.row_at_index(1).as_ref(), Some(&alpha));
        window.destroy();
    }

    #[test]
    fn room_row_has_room_avatar() {
        use adw::prelude::*;

        skip_without_gtk!();
        let room = super::entry_row(&entry("!a:example.org", "Alpha"));
        let mut person = entry("!d:example.org", "Alice");
        person.direct = true;
        let person = super::entry_row(&person);
        let avatar = |row: &adw::ActionRow| {
            let mut found = None;
            let mut stack: Vec<gtk::Widget> = vec![row.clone().upcast()];
            while let Some(widget) = stack.pop() {
                if let Ok(avatar) = widget.clone().downcast::<adw::Avatar>() {
                    found = Some(avatar);
                    break;
                }
                let mut child = widget.first_child();
                while let Some(next) = child {
                    child = next.next_sibling();
                    stack.push(next);
                }
            }
            found.expect("the row has an avatar")
        };
        assert!(avatar(&room).has_css_class("room-avatar"));
        assert!(!avatar(&person).has_css_class("room-avatar"));
        assert_eq!(avatar(&room).text().as_deref(), Some("Alpha"));
    }

    #[test]
    fn full_alias_or_id_recognized() {
        use super::{typed_id, TypedId};
        assert_eq!(
            typed_id(" #lobby:example.org "),
            Some(TypedId::Room("#lobby:example.org".to_owned()))
        );
        assert_eq!(
            typed_id("@alice:example.org"),
            Some(TypedId::User("@alice:example.org".to_owned()))
        );
        for text in ["", "lobby", "#lobby", "@dana", "!id:example.org", "a b:c"] {
            assert_eq!(typed_id(text), None, "{text:?}");
        }
    }

    #[test]
    fn typed_link_routes_to_target() {
        use super::typed_id;
        use crate::domain::matrix_uri::{parse, Target};
        let room = typed_id("#lobby:example.org").expect("an alias");
        assert!(
            matches!(parse(&room.link()), Some(Target::Alias(a)) if a.as_str() == "#lobby:example.org")
        );
        let user = typed_id("@alice:example.org").expect("a user ID");
        assert!(
            matches!(parse(&user.link()), Some(Target::User(u)) if u.as_str() == "@alice:example.org")
        );
    }

    #[test]
    fn typed_words_show_search_row() {
        use adw::prelude::*;
        use adw::subclass::prelude::*;
        skip_without_gtk!();
        let parent = gtk::Window::new();
        let dialog = super::present(
            &parent,
            vec![entry("!a:example.org", "Alpha")],
            std::rc::Rc::new(|_| {}),
        );
        let imp = dialog.imp();
        assert!(
            !imp.search_all.property::<bool>("visible"),
            "hidden without words"
        );
        imp.search.set_text("budget");
        imp.search.emit_by_name::<()>("search-changed", &[]);
        assert!(imp.search_all.property::<bool>("visible"));
        assert_eq!(imp.search_all_row.subtitle().as_deref(), Some("budget"));
        dialog.close();
    }
}
