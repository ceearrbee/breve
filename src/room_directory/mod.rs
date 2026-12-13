//! Join a Room shows a homeserver's public rooms and the details of the selected room.
//! A room's history stays covered until the user asks. Callers use [`RoomDirectoryDialog::open`].

use crate::support::session_scope::LocalScopedKey;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use matrix_sdk::Client;

use crate::domain::directory::{Context, PublicRoom};
use crate::matrix::invite_risk::Snapshot;

mod actions;
mod controls;
mod details;
mod keys;
mod list;
mod networks;
mod sections;
#[cfg(test)]
mod tests;
pub(crate) mod window;

thread_local! {
    static LAST_FILLED: crate::support::session_scope::LocalScoped<Option<String>> =
        const { crate::support::session_scope::LocalScoped::new(|| None) };
}

const KEY: &str = "join-room";

const DEBOUNCE_MS: u64 = 350;

/// What Breve knows about rooms besides what the directory says.
#[derive(Debug, Clone, Default)]
pub(crate) struct Known {
    pub joined: HashSet<String>,
    /// A tombstone in the store, or a preview.
    pub replaced: HashSet<String>,
    /// Rooms that a ban list names by an alternative alias, which only the room state lists.
    pub flagged: HashSet<String>,
    /// From one scan of the store.
    pub snapshot: Option<Arc<Snapshot>>,
}

impl Known {
    fn aliases(room: &PublicRoom) -> Vec<String> {
        room.alias.iter().map(ToString::to_string).collect()
    }

    /// Rules of a ban list that name `room` by its ID, its alias or one of the `other_aliases`
    /// its state names.
    pub(crate) fn hits(
        &self,
        room: &PublicRoom,
        other_aliases: &[String],
    ) -> Vec<crate::domain::invite_risk::ListHit> {
        let mut aliases = Self::aliases(room);
        aliases.extend(other_aliases.iter().cloned());
        self.snapshot.as_ref().map_or_else(Vec::new, |snapshot| {
            snapshot.room_hits(room.room_id.as_str(), &aliases)
        })
    }

    pub(crate) fn context(&self, room: &PublicRoom) -> Context {
        let id = room.room_id.as_str();
        Context {
            joined: self.joined.contains(id),
            flagged: self.flagged.contains(id) || !self.hits(room, &[]).is_empty(),
            replaced: self.replaced.contains(id),
        }
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/room_directory.ui")]
    pub struct RoomDirectoryDialog {
        #[template_child]
        pub toasts: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub split: TemplateChild<adw::NavigationSplitView>,
        #[template_child]
        pub field: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub server_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub filters_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub filters_dot: TemplateChild<gtk::Label>,
        #[template_child]
        pub sort_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub sort_dot: TemplateChild<gtk::Label>,
        #[template_child]
        pub kind: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub count_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub scroller: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub failed_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub retry_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub nomatch_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub clear_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub details_page: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub details_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub details_scroller: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub details_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub wide_breakpoint: TemplateChild<adw::Breakpoint>,
        pub(crate) wide: Cell<bool>,
        pub(crate) client: RefCell<Option<Client>>,
        pub(crate) store: OnceCell<gio::ListStore>,
        pub(crate) selection: OnceCell<gtk::SingleSelection>,
        pub(crate) state: RefCell<list::ListState>,
        pub(crate) known: RefCell<Known>,
        // An answer to an older request shows nothing.
        pub(crate) generation: crate::support::generation::Generation,
        // A late answer for another room shows nothing.
        pub(crate) details_generation: crate::support::generation::Generation,
        pub(crate) selected: RefCell<Option<details::Selected>>,
        pub(crate) sections_asked: Cell<bool>,
        pub(crate) again: OnceCell<std::rc::Rc<dyn Fn()>>,
        // Enter pressed for an alias or ID that is still loading. Holds the field text at the
        // press. The answer runs the main button only if the field still holds it.
        pub(crate) pending_enter: RefCell<Option<String>>,
        // A join waiting for the ban list scan: the details generation of its selection, and which
        // join.
        pub(crate) pending_join: Cell<Option<(u64, actions::Waiting)>>,
        // The ban list scan stopped on a panic. The next join runs it again.
        pub(crate) scan_stopped: Cell<bool>,
        // Text set in code on the field. Its search-changed signal sends no request for it.
        pub(crate) quiet_text: RefCell<Option<String>>,
        pub(crate) menu_actions: OnceCell<gio::SimpleActionGroup>,
        pub(crate) networks: RefCell<Vec<crate::matrix::DirectoryNetwork>>,
    }

    impl std::fmt::Debug for RoomDirectoryDialog {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("RoomDirectoryDialog")
                .finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RoomDirectoryDialog {
        const NAME: &'static str = "RoomDirectoryDialog";
        type Type = super::RoomDirectoryDialog;
        type ParentType = adw::Window;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RoomDirectoryDialog {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_window();
            obj.setup_list();
            obj.setup_controls();
            obj.setup_keys();
        }
    }

    impl WidgetImpl for RoomDirectoryDialog {}
    impl WindowImpl for RoomDirectoryDialog {}
    impl AdwWindowImpl for RoomDirectoryDialog {}
}

glib::wrapper! {
    pub struct RoomDirectoryDialog(ObjectSubclass<imp::RoomDirectoryDialog>)
        @extends adw::Window, gtk::Window, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native,
            gtk::Root, gtk::ShortcutManager;
}

impl Default for RoomDirectoryDialog {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RoomDirectoryDialog {
    /// A second open raises the window that is open.
    pub(crate) fn open(parent: &impl IsA<gtk::Window>, client: Client) -> Self {
        use crate::support::one_window;
        if let Some(open) = one_window::raise::<Self>(KEY) {
            return open;
        }
        let window = Self::default();
        window.present_with(parent, client);
        one_window::remember(KEY, &window);
        window
    }

    fn present_with(&self, parent: &impl IsA<gtk::Window>, client: Client) {
        self.imp().known.replace(known_of(&client));
        self.imp().client.replace(Some(client));
        self.fill_servers(0);
        self.load_networks();
        self.scan_ban_lists();
        self.set_transient_for(Some(parent));
        crate::support::platform::join_application(self, Some(parent.upcast_ref()));
        GtkWindowExt::set_focus(self, Some(&*self.imp().field));
        GtkWindowExt::present(self);
        self.run_field();
        self.fill_from_clipboard();
    }

    // A room link, alias or ID on the clipboard fills the empty field.
    fn fill_from_clipboard(&self) {
        let clipboard = gtk::prelude::WidgetExt::clipboard(self);
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let Ok(Some(text)) = clipboard.read_text_future().await else {
                return;
            };
            let Some(dialog) = weak.upgrade() else {
                return;
            };
            let Some(address) = crate::domain::directory::query_kind::from_clipboard(&text) else {
                return;
            };
            // The same copy fills the field once. After that it is stale.
            let fresh = LAST_FILLED.with_borrow(|last| last.as_deref() != Some(&*address));
            let field = &dialog.imp().field;
            if fresh && field.text().is_empty() {
                LAST_FILLED.with_borrow_mut(|last| *last = Some(address.clone()));
                field.set_text(&address);
                field.set_position(-1);
            }
        });
    }

    pub(crate) fn client(&self) -> Option<Client> {
        self.imp().client.borrow().clone()
    }

    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(crate) fn store(&self) -> &gio::ListStore {
        self.imp()
            .store
            .get()
            .expect("the store is made at construction")
    }

    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(crate) fn selection(&self) -> &gtk::SingleSelection {
        self.imp()
            .selection
            .get()
            .expect("the selection is made at construction")
    }

    pub(crate) fn next_generation(&self) -> u64 {
        self.imp().generation.bump()
    }

    pub(crate) fn is_current(&self, generation: u64) -> bool {
        self.imp().generation.is_current(generation)
    }

    /// Runs once, without a request, and then marks the rows.
    pub(crate) fn scan_ban_lists(&self) {
        let Some(client) = self.client() else {
            return;
        };
        let lists = crate::moderation::bot::list::list_rooms(&client);
        crate::support::widgets::on_tokio(
            self,
            async move { crate::matrix::invite_risk::snapshot(&client, &lists).await },
            |dialog, snapshot| {
                // A failed scan drops the waiting join. The next join scans again, as a list
                // can name the room.
                let Ok(snapshot) = snapshot else {
                    dialog.imp().pending_join.set(None);
                    dialog.imp().scan_stopped.set(true);
                    return;
                };
                dialog.imp().known.borrow_mut().snapshot = Some(Arc::new(snapshot));
                dialog.refill();
                dialog.refresh_selected_context();
                dialog.resume_after_scan();
            },
        );
    }

    pub(crate) fn toast(&self, text: &str) {
        self.imp()
            .toasts
            .add_toast(crate::support::widgets::plain_toast(text));
    }

    pub(crate) fn announce(&self, text: &str) {
        crate::support::announce::announce(
            &*self.imp().count_label,
            text,
            gtk::AccessibleAnnouncementPriority::Medium,
        );
    }
}

fn known_of(client: &Client) -> Known {
    let mut known = Known::default();
    for room in client.rooms() {
        let id = room.room_id().to_string();
        if room.state() == matrix_sdk::RoomState::Joined {
            known.joined.insert(id.clone());
        }
        if room.is_tombstoned() {
            known.replaced.insert(id);
        }
    }
    known
}

#[cfg(test)]
mod known_tests {
    use super::Known;
    use crate::domain::directory::PublicRoom;

    #[test]
    fn context_reads_what_breve_knows() {
        let room = PublicRoom::bare("!a:example.org".try_into().expect("an ID"));
        let mut known = Known::default();
        assert_eq!(
            known.context(&room),
            crate::domain::directory::Context::default()
        );
        known.joined.insert("!a:example.org".to_owned());
        known.replaced.insert("!a:example.org".to_owned());
        let context = known.context(&room);
        assert!(context.joined && context.replaced && !context.flagged);
        assert!(known.hits(&room, &[]).is_empty(), "no scan, no hit");
    }
}
