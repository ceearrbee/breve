//! Files tab of the Files and Widgets dialog ([`present`]) is a searchable gallery of the room's
//! files with a detail panel. The Links chip lists URLs instead ([`links`]).

mod browser;
mod days;
mod detail;
mod factory;
mod item;
mod links;
mod media;
mod row_menu;

pub(crate) use browser::{present, present_widgets};
pub(crate) use row_menu::pop_menu;

pub(crate) use media::save_name;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use crate::matrix::{FileKind, FileSort, RoomFile};
use detail::Action;
pub(crate) use item::FileObject;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Chip {
    // `None` is "All".
    Files(Option<FileKind>),
    Links,
}

impl Chip {
    fn label(self) -> String {
        match self {
            Self::Files(None) => gettextrs::gettext("All"),
            Self::Files(Some(kind)) => kind.label(),
            Self::Links => gettextrs::gettext("Links"),
        }
    }
}

const CHIPS: [Chip; 7] = [
    Chip::Files(None),
    Chip::Files(Some(FileKind::Image)),
    Chip::Files(Some(FileKind::Gif)),
    Chip::Files(Some(FileKind::Video)),
    Chip::Files(Some(FileKind::Audio)),
    Chip::Files(Some(FileKind::Document)),
    Chip::Links,
];

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::rc::Rc;

    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/room_files.ui")]
    pub struct RoomFilesView {
        #[template_child]
        pub grid_toggle: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub search_entry: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub sort_dropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub sender_dropdown: TemplateChild<gtk::DropDown>,
        #[template_child]
        pub kind_filters: TemplateChild<gtk::Box>,
        #[template_child]
        pub split: TemplateChild<adw::OverlaySplitView>,
        #[template_child]
        pub content_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub view_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub files_grid: TemplateChild<gtk::GridView>,
        #[template_child]
        pub files_list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub links_list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub empty_page: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub retry_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub filter_row: TemplateChild<gtk::Box>,
        #[template_child]
        pub detail_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub detail_close: TemplateChild<gtk::Button>,
        #[template_child]
        pub coverage_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub load_older_button: TemplateChild<gtk::Button>,
        pub scan_from: RefCell<Option<String>>,
        // Newest scan generation. Answers from older scans, such as a previous room, are dropped.
        pub(crate) scan_load: crate::support::generation::Generation,
        // Caption edits whose file the scans haven't covered yet.
        pub(crate) edits: RefCell<crate::matrix::CaptionEdits>,
        // Total events, across scans, that this device can't decrypt.
        pub(crate) unreadable: Cell<usize>,
        pub(crate) detail_event: RefCell<Option<String>>,
        pub(crate) detail_link: RefCell<Option<String>>,
        pub(super) links: OnceCell<super::links::LinkList>,
        pub(crate) showing_links: Cell<bool>,

        pub(crate) room: RefCell<Option<matrix_sdk::Room>>,
        // Unfiltered list that the filtered view rebuilds from, so narrowing a search loses
        // nothing.
        pub(crate) all_files: RefCell<Vec<RoomFile>>,
        pub(crate) store: OnceCell<gio::ListStore>,
        // Rows that survive a filter change keep their focus.
        pub(crate) filtered: OnceCell<gtk::FilterListModel>,
        pub(crate) filter: OnceCell<gtk::CustomFilter>,
        pub(crate) criteria: RefCell<(Option<FileKind>, Option<String>, String)>,
        pub(crate) kind: Cell<Option<FileKind>>,
        pub(crate) sort: Cell<FileSort>,
        pub(crate) sections: OnceCell<gtk::SortListModel>,
        // User IDs of the sender dropdown entries after "Anyone".
        pub(crate) sender_ids: RefCell<Vec<String>>,
        // Preview frame of the detail panel. Play swaps it for a player.
        pub(crate) detail_preview: RefCell<Option<gtk::Box>>,
        pub(crate) details: OnceCell<Rc<crate::dialogs::attachment_details::AttachmentDetails>>,
        #[expect(clippy::type_complexity)]
        pub(crate) on_action: RefCell<Option<Rc<dyn Fn(Action, super::FileTarget)>>>,
    }

    impl std::fmt::Debug for RoomFilesView {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("RoomFilesView").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RoomFilesView {
        const NAME: &'static str = "RoomFilesView";
        type Type = super::RoomFilesView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RoomFilesView {
        #[expect(clippy::expect_used, reason = "build invariant")]
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            // Gallery and list share one store. Switching doesn't collect or filter again.
            let store = gio::ListStore::new::<FileObject>();
            let view = obj.downgrade();
            let filter = gtk::CustomFilter::new(move |item| {
                let (Some(view), Some(file)) = (view.upgrade(), item.downcast_ref::<FileObject>())
                else {
                    return true;
                };
                let criteria = view.imp().criteria.borrow();
                super::matches_criteria(&criteria, file.file())
            });
            let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
            self.files_grid
                .set_model(Some(&gtk::NoSelection::new(Some(filtered.clone()))));
            let sections = gtk::SortListModel::new(Some(filtered.clone()), None::<gtk::Sorter>);
            self.files_list
                .set_model(Some(&gtk::NoSelection::new(Some(sections.clone()))));
            self.files_list
                .set_header_factory(Some(&days::day_header_factory()));
            self.files_grid.set_factory(Some(&factory::grid(&obj)));
            self.files_list.set_factory(Some(&factory::list(&obj)));
            self.store.set(store).expect("store is set once");
            self.filtered
                .set(filtered)
                .expect("the filter model is set once");
            self.filter.set(filter).expect("the filter is set once");
            self.sections.set(sections).expect("sections are set once");
            self.links
                .set(super::links::LinkList::new(&obj))
                .expect("the links are set once");

            obj.setup_sort();
            obj.setup_kind_filters();
            obj.setup_signals();
        }
    }

    impl WidgetImpl for RoomFilesView {}
    impl BinImpl for RoomFilesView {}
}

glib::wrapper! {
    pub struct RoomFilesView(ObjectSubclass<imp::RoomFilesView>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for RoomFilesView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RoomFilesView {
    fn setup_sort(&self) {
        let imp = self.imp();
        let links = imp.showing_links.get();
        let labels: Vec<String> = self
            .sorts()
            .iter()
            .map(|sort| links::sort_label(*sort, links))
            .collect();
        let strings: Vec<&str> = labels.iter().map(String::as_str).collect();
        let keep = self.sorts().iter().position(|sort| *sort == imp.sort.get());
        imp.sort_dropdown
            .set_model(Some(&gtk::StringList::new(&strings)));
        imp.sort_dropdown
            .set_selected(keep.and_then(|at| u32::try_from(at).ok()).unwrap_or(0));
    }

    fn sorts(&self) -> &'static [FileSort] {
        if self.imp().showing_links.get() {
            &crate::matrix::LINK_SORTS
        } else {
            &FileSort::ALL
        }
    }

    fn setup_kind_filters(&self) {
        let imp = self.imp();
        let mut first: Option<gtk::ToggleButton> = None;
        for chip in CHIPS {
            let button = gtk::ToggleButton::with_label(&chip.label());
            if let Some(first) = &first {
                button.set_group(Some(first));
            } else {
                button.set_active(true);
                first = Some(button.clone());
            }
            button.connect_toggled(weak!(self as view, move |button| {
                if button.is_active() {
                    view.choose(chip);
                }
            }));
            imp.kind_filters.append(&button);
        }
    }

    fn setup_signals(&self) {
        let imp = self.imp();

        imp.search_entry
            .connect_search_changed(weak!(self as view, move |_| view.refilter()));

        imp.sort_dropdown
            .connect_selected_notify(weak!(self as view, move |dropdown| {
                let at = usize::try_from(dropdown.selected()).unwrap_or(0);
                let sort = view.sorts().get(at).copied().unwrap_or_default();
                view.imp().sort.set(sort);
                view.refilter();
            }));

        imp.sender_dropdown
            .connect_selected_notify(weak!(self as view, move |_| view.refilter()));

        imp.grid_toggle
            .connect_toggled(weak!(self as view, move |button| {
                if !view.imp().showing_links.get() {
                    view.imp()
                        .view_stack
                        .set_visible_child_name(if button.is_active() { "grid" } else { "list" });
                }
            }));

        imp.load_older_button
            .connect_clicked(weak!(self as view, move |_| view.load_older()));
        imp.retry_button
            .connect_clicked(weak!(self as view, move |_| {
                view.imp().content_stack.set_visible_child_name("loading");
                view.scan();
            }));

        imp.detail_close
            .connect_clicked(weak!(self as view, move |_| view
                .imp()
                .split
                .set_show_sidebar(false)));

        imp.files_grid
            .connect_activate(weak!(self as view, move |grid, position| view
                .select(grid.model().as_ref(), position)));
        imp.files_list
            .connect_activate(weak!(self as view, move |list, position| view
                .select(list.model().as_ref(), position)));
        self.follow_media_settings();
    }

    fn follow_media_settings(&self) {
        let weak = self.downgrade();
        crate::application::listen(self, crate::application::Signal::MediaPreview, move || {
            if let Some(view) = weak.upgrade() {
                view.media_settings_changed();
            }
        });
    }

    fn media_settings_changed(&self) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let Some(store) = self.imp().store.get() else {
            return;
        };
        for file in store.iter::<FileObject>().flatten() {
            file.follow_policy(&room);
        }
    }

    fn select(&self, model: Option<&gtk::SelectionModel>, position: u32) {
        let Some(item) = model
            .and_then(|model| model.item(position))
            .and_downcast::<FileObject>()
        else {
            return;
        };
        self.imp()
            .detail_event
            .replace(item.file().event_id.clone());
        self.imp().detail_link.replace(None);
        detail::show(self, &item);
        self.imp().split.set_show_sidebar(true);
    }

    fn open(&self, room: matrix_sdk::Room) {
        let imp = self.imp();
        imp.room.replace(Some(room));
        imp.content_stack.set_visible_child_name("loading");
        imp.scan_from.replace(None);
        imp.edits.take();
        imp.unreadable.set(0);
        imp.all_files.replace(Vec::new());
        if let Some(links) = imp.links.get() {
            links.clear();
        }
        self.scan();
    }

    fn load_older(&self) {
        self.imp().load_older_button.set_sensitive(false);
        self.scan();
    }

    fn scan(&self) {
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let from = self.imp().scan_from.borrow().clone();
        let stamp = self.imp().scan_load.bump();
        crate::support::widgets::on_tokio(
            self,
            crate::matrix::collect_files(room, from, crate::matrix::MAX_FILE_SCAN_MESSAGES),
            move |view, collected| {
                if !view.imp().scan_load.is_current(stamp) {
                    return;
                }
                view.imp().load_older_button.set_sensitive(true);
                match collected {
                    Ok(Ok(files)) => view.apply(files),
                    Ok(Err(error)) => {
                        tracing::warn!(%error, "failed to collect room files");
                        view.scan_failed();
                    }
                    Err(_) => view.scan_failed(),
                }
            },
        );
    }

    // Files and links of earlier scans stay with a toast. With none, the page offers Try Again.
    fn scan_failed(&self) {
        let imp = self.imp();
        let has_links = imp.links.get().is_some_and(|links| !links.is_empty());
        if !imp.all_files.borrow().is_empty() || has_links {
            crate::support::widgets::toast_near(
                self,
                &gettextrs::gettext("Breve couldn't load the older history"),
            );
            return;
        }
        imp.content_stack.set_visible_child_name("error");
    }

    fn apply(&self, mut files: crate::matrix::RoomFiles) {
        let imp = self.imp();
        let complete = files.complete();
        // An incomplete scan covers only recent history. Offer loading older files.
        imp.load_older_button.set_visible(!complete);
        imp.unreadable
            .set(imp.unreadable.get().saturating_add(files.unreadable));
        let note = coverage_note(complete, imp.unreadable.get());
        imp.coverage_label.set_visible(note.is_some());
        imp.coverage_label
            .set_text(note.as_deref().unwrap_or_default());
        imp.scan_from.replace(files.next);
        {
            let mut edits = imp.edits.borrow_mut();
            for file in &mut files.files {
                edits.apply(file);
            }
            edits.absorb(std::mem::take(&mut files.edits));
        }
        imp.all_files.borrow_mut().extend(files.files);
        if let Some(links) = imp.links.get() {
            links.index.borrow_mut().add(files.links);
        }
        self.refresh_senders();
        self.refilter();
    }

    fn refresh_senders(&self) {
        let imp = self.imp();
        let mut found = days::senders(&imp.all_files.borrow());
        for (id, name) in imp
            .links
            .get()
            .map(links::LinkList::senders)
            .unwrap_or_default()
        {
            if !found.iter().any(|(seen, _)| *seen == id) {
                found.push((id, name));
            }
        }
        let ids: Vec<String> = found.iter().map(|(id, _)| id.clone()).collect();
        if *imp.sender_ids.borrow() == ids {
            return;
        }
        let chosen = self.chosen_sender();
        let names = found.into_iter().map(|(_, name)| name);
        imp.sender_ids.replace(ids.clone());
        crate::support::widgets::fill_senders(&imp.sender_dropdown, &ids, names, chosen);
        imp.sender_dropdown
            .set_visible(imp.sender_ids.borrow().len() > 1);
    }

    // `None` is anyone.
    fn chosen_sender(&self) -> Option<String> {
        let imp = self.imp();
        crate::support::widgets::chosen_sender(&imp.sender_dropdown, &imp.sender_ids.borrow())
    }

    // Touches the store only if the files or their order changed, keeping surviving rows.
    fn refilter(&self) {
        let imp = self.imp();
        let (Some(store), Some(filter), Some(filtered)) =
            (imp.store.get(), imp.filter.get(), imp.filtered.get())
        else {
            return;
        };
        let query = imp.search_entry.text().to_string();
        if imp.showing_links.get() {
            self.refilter_links(query);
            return;
        }
        imp.criteria
            .replace((imp.kind.get(), self.chosen_sender(), query.clone()));
        let mut all = imp.all_files.borrow().clone();
        crate::matrix::sort_files(&mut all, imp.sort.get());
        if let Some(sections) = imp.sections.get() {
            sections.set_section_sorter(days::day_sorter(imp.sort.get()).as_ref());
        }
        if !store_matches_files(store, &all) {
            let objects = reuse_objects(store, all);
            store.splice(0, store.n_items(), &objects);
        }
        filter.changed(gtk::FilterChange::Different);

        let objects: Vec<FileObject> =
            crate::support::list_model::items::<FileObject>(filtered).collect();
        // The detail panel must not describe a file the new filter removed.
        let detail = imp.detail_event.borrow().clone();
        let still_listed = detail.is_some_and(|event| {
            objects
                .iter()
                .any(|object| object.file().event_id.as_deref() == Some(event.as_str()))
        });
        if !still_listed {
            imp.split.set_show_sidebar(false);
        }
        if objects.is_empty() {
            self.show_empty(&query);
        } else {
            imp.content_stack.set_visible_child_name("files");
        }
    }

    fn show_empty(&self, query: &str) {
        let imp = self.imp();
        imp.empty_page.set_icon_name(Some("folder-symbolic"));
        if imp.all_files.borrow().is_empty() {
            imp.empty_page
                .set_title(&gettextrs::gettext("No files yet"));
            imp.empty_page.set_description(Some(&gettextrs::gettext(
                "Photos, videos, audio, and documents shared in this room appear here.",
            )));
        } else {
            imp.empty_page
                .set_title(&gettextrs::gettext("No matching files"));
            imp.empty_page
                .set_description(Some(&if query.trim().is_empty() {
                    gettextrs::gettext("No files of this type shared yet.")
                } else {
                    gettextrs::gettext("Try a different search, or another kind of file.")
                }));
        }
        imp.content_stack.set_visible_child_name("empty");
    }

    // Below 720 sp the details collapse over the files. Below 500 sp the filters stack.
    fn narrow_breakpoints(&self) -> [adw::Breakpoint; 2] {
        let below = |width: f64| {
            adw::Breakpoint::new(adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                width,
                adw::LengthUnit::Sp,
            ))
        };
        let collapse = below(720.0);
        collapse.add_setter(&*self.imp().split, "collapsed", Some(&true.to_value()));
        let stack = below(500.0);
        stack.add_setter(
            &*self.imp().filter_row,
            "orientation",
            Some(&gtk::Orientation::Vertical.to_value()),
        );
        [collapse, stack]
    }

    fn invoke(&self, action: Action, event_id: &str, item: &FileObject) {
        self.run_action(
            action,
            FileTarget {
                event_id: event_id.to_owned(),
                sender: item.file().sender.clone(),
                body: item.quote_body(),
            },
        );
    }

    fn run_action(&self, action: Action, target: FileTarget) {
        let handler = self.imp().on_action.borrow().clone();
        if let Some(handler) = handler {
            handler(action, target);
        }
    }
}

/// Which event, who shared it, and a one-line text to quote: a file's description or a link's URL.
#[derive(Debug, Clone)]
pub(crate) struct FileTarget {
    pub(crate) event_id: String,
    pub(crate) sender: String,
    pub(crate) body: String,
}

pub(crate) use detail::Action as FileAction;

fn matches_criteria(
    criteria: &(Option<FileKind>, Option<String>, String),
    file: &RoomFile,
) -> bool {
    let (kind, sender, query) = criteria;
    kind.is_none_or(|kind| kind == file.kind)
        && sender.as_ref().is_none_or(|id| file.sender_id == *id)
        && crate::matrix::file_matches_query(file, query)
}

// Reuses objects the store already holds, keeping their thumbnails. A new object fetches again.
fn reuse_objects(store: &gio::ListStore, files: Vec<RoomFile>) -> Vec<FileObject> {
    let key = |file: &RoomFile| (file.event_id.clone(), file.file_name.clone());
    let mut held: std::collections::HashMap<_, FileObject> = store
        .iter::<FileObject>()
        .filter_map(Result::ok)
        .map(|object| (key(object.file()), object))
        .collect();
    files
        .into_iter()
        .map(|file| {
            held.remove(&key(&file))
                .unwrap_or_else(|| FileObject::new(file))
        })
        .collect()
}

fn store_matches_files(store: &gio::ListStore, files: &[RoomFile]) -> bool {
    let same = |object: Option<FileObject>, file: &RoomFile| {
        object.is_some_and(|object| {
            let held = object.file();
            held.event_id == file.event_id && held.file_name == file.file_name
        })
    };
    usize::try_from(store.n_items()).is_ok_and(|n| n == files.len())
        && files.iter().enumerate().all(|(i, file)| {
            same(
                store
                    .item(u32::try_from(i).unwrap_or(u32::MAX))
                    .and_downcast(),
                file,
            )
        })
}

#[cfg(test)]
mod tests;

/// `None` if there is nothing to say.
pub(crate) fn coverage_note(complete: bool, unreadable: usize) -> Option<String> {
    let mut lines = Vec::new();
    if !complete {
        lines.push(gettextrs::gettext("Showing files from recent history."));
    }
    if unreadable > 0 {
        let count = u32::try_from(unreadable).unwrap_or(u32::MAX);
        lines.push(
            gettextrs::ngettext(
                "This device can't read {count} message, so a file in it isn't shown.",
                "This device can't read {count} messages, so the files in them aren't shown.",
                count,
            )
            .replace("{count}", &unreadable.to_string()),
        );
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}
