//! Thread list of a room: live thread roots from the `matrix` layer. A row opens its thread.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;
use matrix_sdk::ruma::OwnedEventId;

use crate::matrix::{ThreadCountUpdate, ThreadCounts};

enum Update {
    Shape(Option<Vec<matrix_sdk_ui::eyeball_im::VectorDiff<crate::matrix::ThreadInfo>>>),
    Count(Option<ThreadCountUpdate>),
}
use crate::models::{apply_thread_diffs, RoomObject, ThreadObject};

mod imp {
    use std::cell::{OnceCell, RefCell};
    use std::collections::HashMap;

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/thread_list.ui")]
    pub struct ThreadListView {
        #[template_child]
        pub threads_list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub threads_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub threads_retry: TemplateChild<gtk::Button>,
        pub(crate) phase: std::cell::Cell<crate::support::list_state::Phase>,
        pub(crate) generation: crate::support::generation::Generation,
        pub(crate) task: RefCell<Option<glib::JoinHandle<()>>>,
        pub(crate) store: OnceCell<gio::ListStore>,
        pub(crate) room: RefCell<Option<RoomObject>>,
        #[expect(clippy::type_complexity)]
        pub(crate) on_open_thread: RefCell<Option<std::rc::Rc<dyn Fn(OwnedEventId)>>>,
        // Unread counts by thread root. A `Reset` or `Insert` creates a row with a zero count, so
        // the counts live here and are applied again.
        pub(crate) counts: RefCell<HashMap<String, ThreadCounts>>,
    }

    impl std::fmt::Debug for ThreadListView {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("ThreadListView").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ThreadListView {
        const NAME: &'static str = "ThreadListView";
        type Type = super::ThreadListView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ThreadListView {
        #[expect(clippy::expect_used, reason = "build invariant")]
        fn constructed(&self) {
            self.parent_constructed();
            let store = gio::ListStore::new::<ThreadObject>();
            self.threads_list
                .set_model(Some(&gtk::NoSelection::new(Some(store.clone()))));
            self.threads_list
                .set_factory(Some(&row_factory(&self.obj())));
            self.threads_list.set_single_click_activate(true);
            // Focus sits on the list item, so the list handles Menu and Shift+F10 for its
            // focused row.
            crate::support::keys::on_menu_key(&*self.threads_list, |list| {
                list.focus_child()
                    .and_then(|item| item.first_child())
                    .and_downcast::<ThreadListRow>()
                    .is_some_and(|row| {
                        crate::shell::thread_targets::pop_from_keyboard(row.upcast_ref())
                    })
            });

            let obj = self.obj();
            self.threads_list.connect_activate(
                weak!(obj, move |list, position| obj.row_activated(list, position))
            );

            store.connect_items_changed(weak!(obj, move |_, _, _, _| obj.update_page()));
            self.threads_retry.connect_clicked(weak!(obj, move |_| {
                // The borrow ends first, as `open` replaces the room.
                let room = obj.imp().room.borrow().clone();
                if let Some(room) = room {
                    obj.open(&room);
                }
            }));

            self.store.set(store).expect("store is set once");
            obj.update_page();
        }
    }

    impl WidgetImpl for ThreadListView {}
    impl BinImpl for ThreadListView {}
}

glib::wrapper! {
    pub struct ThreadListView(ObjectSubclass<imp::ThreadListView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ThreadListView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ThreadListView {
    pub(crate) fn open(&self, room: &RoomObject) {
        self.imp().room.replace(Some(room.clone()));
        self.imp().counts.borrow_mut().clear();
        let Some(sdk_room) = room.room() else {
            return;
        };
        tracing::info!(
            room = crate::logging::scoped(sdk_room.room_id()),
            "opening thread list"
        );
        // Upgrade on each turn, as a strong reference across the loop keeps a closed view alive.
        let weak_dialog = self.downgrade();
        let generation = self.imp().generation.bump();
        self.set_phase(crate::support::list_state::Phase::Loading);
        self.hold_task(glib::spawn_future_local(async move {
            let handles =
                crate::support::runtime::spawn_tokio(crate::matrix::open_thread_list(sdk_room))
                    .await;
            let Ok(handles) = handles else {
                if let Some(dialog) = weak_dialog.upgrade() {
                    if dialog.imp().generation.is_current(generation) {
                        dialog.set_phase(crate::support::list_state::Phase::Failed);
                    }
                }
                return;
            };
            let settled = if handles.first_page_failed {
                crate::support::list_state::Phase::Failed
            } else {
                crate::support::list_state::Phase::Loaded
            };
            let mut diffs = handles.diffs;
            let mut counts = handles.counts;
            loop {
                // Both `recv` calls are safe to cancel. The end of either one ends the loop.
                let update = tokio::select! {
                    batch = diffs.recv() => Update::Shape(batch),
                    count = counts.recv() => Update::Count(count),
                };
                let Some(dialog) = weak_dialog.upgrade() else {
                    break;
                };
                if !dialog.imp().generation.is_current(generation) {
                    break;
                }
                match update {
                    Update::Shape(Some(batch)) => {
                        let Some(store) = dialog.imp().store.get() else {
                            break;
                        };
                        apply_thread_diffs(store, batch);
                        dialog.apply_remembered_counts();
                        if dialog.imp().phase.get() == crate::support::list_state::Phase::Loading {
                            dialog.set_phase(settled);
                        }
                    }
                    Update::Count(Some(count)) => dialog.apply_count(&count),
                    Update::Shape(None) | Update::Count(None) => break,
                }
            }
        }));
    }

    fn hold_task(&self, task: glib::JoinHandle<()>) {
        if let Some(older) = self.imp().task.replace(Some(task)) {
            older.abort();
        }
    }

    pub(crate) fn close(&self) {
        if let Some(task) = self.imp().task.take() {
            task.abort();
        }
    }

    fn update_page(&self) {
        let imp = self.imp();
        let visible = imp.store.get().map_or(0, gio::ListStore::n_items);
        crate::support::list_state::show(&imp.threads_stack, imp.phase.get(), visible, false);
    }

    fn set_phase(&self, phase: crate::support::list_state::Phase) {
        self.imp().phase.set(phase);
        self.update_page();
    }

    fn apply_count(&self, update: &ThreadCountUpdate) {
        self.imp()
            .counts
            .borrow_mut()
            .insert(update.root_event_id.clone(), update.counts);
        if let Some(thread) = self.thread_by_root(&update.root_event_id) {
            thread.set_counts(update.counts);
        }
    }

    fn apply_remembered_counts(&self) {
        let counts = self.imp().counts.borrow();
        if counts.is_empty() {
            return;
        }
        let Some(store) = self.imp().store.get() else {
            return;
        };
        for position in 0..store.n_items() {
            let Some(thread) = store.item(position).and_downcast::<ThreadObject>() else {
                continue;
            };
            if let Some(known) = counts.get(&thread.root_event_id()) {
                thread.set_counts(*known);
            }
        }
    }

    fn thread_by_root(&self, root: &str) -> Option<ThreadObject> {
        let store = self.imp().store.get()?;
        crate::support::list_model::items::<ThreadObject>(store)
            .find(|thread| thread.root_event_id() == root)
    }

    pub(crate) fn set_open_thread_handler(&self, handler: impl Fn(OwnedEventId) + 'static) {
        self.imp()
            .on_open_thread
            .replace(Some(std::rc::Rc::new(handler)));
    }

    fn row_activated(&self, list: &gtk::ListView, position: u32) {
        let Some(thread) = list
            .model()
            .and_then(|model| model.item(position))
            .and_downcast::<ThreadObject>()
        else {
            return;
        };
        let Ok(root_id) = OwnedEventId::try_from(thread.root_event_id().as_str()) else {
            return;
        };
        self.open_in_the_panel(root_id);
    }

    fn open_in_the_panel(&self, root_id: OwnedEventId) {
        let handler = self.imp().on_open_thread.borrow().clone();
        if let Some(handler) = handler {
            handler(root_id);
        }
    }

    fn take_target(
        &self,
        row: &ThreadListRow,
        target: crate::shell::thread_targets::ThreadOpenTarget,
    ) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let Ok(root_id) = OwnedEventId::try_from(row.bound_root().as_str()) else {
            return;
        };
        let Some(app) = crate::shell::thread_targets::app_of(self) else {
            return;
        };
        crate::shell::thread_targets::take(&app, &room, root_id, target, |root| {
            self.open_in_the_panel(root);
        });
    }
}

fn row_factory(view: &ThreadListView) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();

    factory.connect_setup(weak!(view, move |_, item| {
        let row = ThreadListRow::default();
        crate::shell::thread_targets::attach(
            &row,
            glib::clone!(
                #[weak]
                view,
                #[weak]
                row,
                move |target| view.take_target(&row, target)
            ),
        );
        list_item(item).set_child(Some(&row));
    }));
    factory.connect_bind(|_, item| {
        let item = list_item(item);
        if let (Some(row), Some(thread)) = (
            item.child().and_downcast::<ThreadListRow>(),
            item.item().and_downcast::<ThreadObject>(),
        ) {
            row.bind(&thread, item);
        }
    });
    factory.connect_unbind(|_, item| {
        if let Some(row) = list_item(item).child().and_downcast::<ThreadListRow>() {
            row.unbind();
        }
    });

    factory
}

mod row {
    use std::cell::RefCell;

    use super::*;

    mod imp {
        use super::*;

        #[derive(Debug, Default, gtk::CompositeTemplate)]
        #[template(resource = "/io/github/ceearrbee/Breve/thread_list_row.ui")]
        pub struct ThreadListRow {
            #[template_child]
            pub root_label: TemplateChild<gtk::Label>,
            #[template_child]
            pub latest_label: TemplateChild<gtk::Label>,
            #[template_child]
            pub updated_label: TemplateChild<gtk::Label>,
            #[template_child]
            pub count_label: TemplateChild<gtk::Label>,
            #[template_child]
            pub unread_label: TemplateChild<gtk::Label>,
            pub bindings: glib::BindingGroup,
            pub bound_root: RefCell<String>,
            pub count_watch: RefCell<Option<(ThreadObject, glib::SignalHandlerId)>>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for ThreadListRow {
            const NAME: &'static str = "ThreadListRow";
            type Type = super::ThreadListRow;
            type ParentType = gtk::Box;

            fn class_init(klass: &mut Self::Class) {
                klass.bind_template();
            }

            fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
                obj.init_template();
            }
        }

        impl ObjectImpl for ThreadListRow {
            fn constructed(&self) {
                self.parent_constructed();
                self.obj().declare_bindings();
            }
        }
        impl WidgetImpl for ThreadListRow {}
        impl BoxImpl for ThreadListRow {}
    }

    glib::wrapper! {
        pub struct ThreadListRow(ObjectSubclass<imp::ThreadListRow>)
            @extends gtk::Widget, gtk::Box,
            @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
    }

    impl Default for ThreadListRow {
        fn default() -> Self {
            glib::Object::new()
        }
    }

    impl ThreadListRow {
        fn declare_bindings(&self) {
            let imp = self.imp();
            let group = &imp.bindings;
            for (property, target, target_property) in [
                ("root-preview", &*imp.root_label, "label"),
                ("latest-preview", &*imp.latest_label, "label"),
                ("updated", &*imp.updated_label, "label"),
            ] {
                group
                    .bind(property, target, target_property)
                    .sync_create()
                    .build();
            }
            group
                .bind("latest-preview", &*imp.latest_label, "visible")
                .transform_to(|_, preview: String| Some((!preview.is_empty()).to_value()))
                .sync_create()
                .build();
            group
                .bind("reply-count", &*imp.count_label, "label")
                .transform_to(|_, count: u32| Some(super::reply_count_label(count).to_value()))
                .sync_create()
                .build();
        }

        /// The counts arrive after the row, so a watch keeps the badge and `item`'s name current.
        pub(crate) fn bind(&self, thread: &ThreadObject, item: &gtk::ListItem) {
            let imp = self.imp();
            imp.bound_root.replace(thread.root_event_id());
            imp.bindings.set_source(Some(thread));
            self.show_counts(thread, item);
            let handler = thread.connect_notify_local(
                None,
                glib::clone!(
                    #[weak(rename_to = row)]
                    self,
                    #[weak]
                    item,
                    move |thread, _| row.show_counts(thread, &item)
                ),
            );
            if let Some((old, handler)) = imp.count_watch.replace(Some((thread.clone(), handler))) {
                old.disconnect(handler);
            }
        }

        // A mention shows a mark as well as a color.
        fn show_counts(&self, thread: &ThreadObject, item: &gtk::ListItem) {
            let imp = self.imp();
            let (unread, mentions) = (thread.unread_count(), thread.mention_count());
            imp.unread_label
                .set_label(&super::unread_badge_text(unread, mentions));
            imp.unread_label.set_visible(unread > 0 || mentions > 0);
            imp.unread_label.set_class("mention", mentions > 0);
            item.set_accessible_label(&super::row_name(
                &thread.root_preview(),
                thread.reply_count(),
                unread,
                mentions,
            ));
        }

        pub(crate) fn unbind(&self) {
            self.imp().bindings.set_source(None::<&glib::Object>);
            if let Some((thread, handler)) = self.imp().count_watch.take() {
                thread.disconnect(handler);
            }
            self.imp().bound_root.take();
            // A popover must not stay on a recycled row.
            crate::shell::thread_targets::detach(self);
        }

        pub(crate) fn bound_root(&self) -> String {
            self.imp().bound_root.borrow().clone()
        }
    }
}

use crate::support::widgets::list_item;
use crate::support::widgets::SetClass;
use row::ThreadListRow;

fn reply_count_label(count: u32) -> String {
    gettextrs::ngettext("{n} reply", "{n} replies", count).replace("{n}", &count.to_string())
}

fn unread_badge_text(unread: u32, mentions: u32) -> String {
    if mentions > 0 {
        return format!("@{}", crate::models::unread_badge(mentions.max(unread)));
    }
    crate::models::unread_badge(unread)
}

const ROW_NAME_CHARS: usize = 160;

fn row_name(root: &str, replies: u32, unread: u32, mentions: u32) -> String {
    let mut parts = vec![
        crate::support::chars::prefix(root.trim(), ROW_NAME_CHARS).to_owned(),
        reply_count_label(replies),
    ];
    if unread > 0 {
        parts.push(gettextrs::gettext("{n} unread").replace("{n}", &unread.to_string()));
    }
    if mentions > 0 {
        parts.push(
            gettextrs::ngettext("{n} mention", "{n} mentions", mentions)
                .replace("{n}", &mentions.to_string()),
        );
    }
    parts.retain(|part| !part.is_empty());
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting_loop() -> (tokio::sync::mpsc::UnboundedSender<()>, glib::JoinHandle<()>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let task = glib::spawn_future_local(async move { while rx.recv().await.is_some() {} });
        crate::test_support::pump();
        (tx, task)
    }

    #[test]
    fn open_forgets_earlier_counts() {
        skip_without_gtk!();
        let view = ThreadListView::default();
        view.imp()
            .counts
            .borrow_mut()
            .insert("$root:example.org".to_owned(), ThreadCounts::default());
        let room: RoomObject = glib::Object::new();
        view.open(&room);
        assert!(view.imp().counts.borrow().is_empty());
    }

    #[test]
    fn close_stops_loop_and_channels() {
        skip_without_gtk!();
        let view = ThreadListView::default();
        let (tx, task) = waiting_loop();
        view.hold_task(task);
        assert!(!tx.is_closed());
        view.close();
        crate::test_support::pump();
        assert!(tx.is_closed());
    }

    #[test]
    fn new_open_stops_older_loop() {
        skip_without_gtk!();
        let view = ThreadListView::default();
        let (older, task) = waiting_loop();
        view.hold_task(task);
        let (newer, task) = waiting_loop();
        view.hold_task(task);
        crate::test_support::pump();
        assert!(older.is_closed());
        assert!(!newer.is_closed());
    }

    #[test]
    fn reply_count_label_formats() {
        assert_eq!(reply_count_label(3), "3 replies");
        assert_eq!(reply_count_label(1), "1 reply");
    }

    #[test]
    fn mention_badge_has_mark() {
        assert_eq!(unread_badge_text(0, 0), "");
        assert_eq!(unread_badge_text(4, 0), "4");
        assert!(unread_badge_text(4, 1).starts_with('@'));
        assert!(unread_badge_text(0, 2).starts_with('@'));
    }

    #[test]
    fn row_name_root_replies_unread() {
        assert_eq!(row_name("Lunch?", 3, 0, 0), "Lunch?, 3 replies");
        assert_eq!(
            row_name("Lunch?", 3, 2, 1),
            "Lunch?, 3 replies, 2 unread, 1 mention"
        );
        let long = "x".repeat(1000);
        assert!(row_name(&long, 1, 0, 0).chars().count() < 200);
    }

    #[test]
    fn thread_list_builds_template_model() {
        skip_without_gtk!();
        let view = ThreadListView::default();
        assert!(view.imp().store.get().is_some());
        assert!(view.imp().threads_list.model().is_some());
    }

    #[test]
    fn empty_list_names_reason() {
        skip_without_gtk!();
        let view = ThreadListView::default();
        let stack = view.imp().threads_stack.get();
        assert_eq!(stack.visible_child_name().as_deref(), Some("loading"));
        view.set_phase(crate::support::list_state::Phase::Failed);
        assert_eq!(stack.visible_child_name().as_deref(), Some("failed"));
        view.set_phase(crate::support::list_state::Phase::Loaded);
        assert_eq!(stack.visible_child_name().as_deref(), Some("empty"));
    }

    #[test]
    fn row_tracks_bound_thread() {
        skip_without_gtk!();
        let thread: ThreadObject = glib::Object::builder()
            .property("root-event-id", "$root:example.org")
            .property("root-preview", "Kickoff")
            .build();
        let row = ThreadListRow::default();
        let item: gtk::ListItem = glib::Object::new();
        assert_eq!(row.bound_root(), "");
        row.bind(&thread, &item);
        assert_eq!(row.bound_root(), "$root:example.org");
        assert!(item.accessible_label().starts_with("Kickoff"));

        thread.set_counts(crate::matrix::ThreadCounts {
            unread: 2,
            mentions: 1,
            notifications: 0,
        });
        let label = item.accessible_label();
        assert!(
            label.contains("2 unread") && label.contains("1 mention"),
            "{label}"
        );
        assert!(row.imp().unread_label.label().starts_with('@'));

        row.unbind();
        assert_eq!(row.bound_root(), "");
        thread.set_counts(crate::matrix::ThreadCounts {
            unread: 5,
            mentions: 0,
            notifications: 0,
        });
        assert!(!item.accessible_label().contains("5 unread"));
    }

    #[test]
    fn menu_targets_leave_no_popover() {
        use crate::shell::thread_targets::ThreadOpenTarget;

        skip_without_gtk!();
        let row = ThreadListRow::default();
        let taken = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        crate::shell::thread_targets::attach(&row, {
            let taken = std::rc::Rc::clone(&taken);
            move |target| taken.borrow_mut().push(target)
        });

        for target in ThreadOpenTarget::ALL {
            row.activate_action(&format!("thread.{}", target_action(target)), None)
                .expect("the row installed the action group");
        }
        assert_eq!(*taken.borrow(), ThreadOpenTarget::ALL.to_vec());

        let popover = gtk::Popover::new();
        popover.set_parent(&row);
        assert!(popover.parent().is_some());
        row.unbind();
        assert!(popover.parent().is_none());
    }

    fn target_action(target: crate::shell::thread_targets::ThreadOpenTarget) -> &'static str {
        use crate::shell::thread_targets::ThreadOpenTarget;
        match target {
            ThreadOpenTarget::Window => "window",
            ThreadOpenTarget::MainChat => "main-chat",
            ThreadOpenTarget::Panel => "panel",
        }
    }
}
