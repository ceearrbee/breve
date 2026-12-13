// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The window: the list of strings at the start, the page of one string at the end.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gio, glib};

use crate::list::{
    bound, cycle, index_of, row_widget, shows, step_position, Marks, Row, Show, SHOWS,
};
use crate::page::{self, Page};
use crate::state::State;

pub(crate) struct KeptSurface {
    title: String,
    texts: Vec<String>,
    entries: std::collections::BTreeSet<usize>,
}

thread_local! {
    // Open windows keep their `Ui` alive here; each handler holds only a weak reference.
    static OPEN: RefCell<Vec<Rc<Ui>>> = const { RefCell::new(Vec::new()) };
}

pub struct Ui {
    pub state: Rc<State>,
    pub window: adw::ApplicationWindow,
    pub toasts: adw::ToastOverlay,
    pub status: Rc<crate::status::Bar>,
    list_stack: gtk::Stack,
    pub(crate) autosave: RefCell<Option<glib::SourceId>>,
    strings: gtk::StringList,
    filter: gtk::CustomFilter,
    filtered: gtk::FilterListModel,
    selection: gtk::SingleSelection,
    list: gtk::ListView,
    search: gtk::SearchEntry,
    show: gtk::DropDown,
    apply_button: gtk::Button,
    title: adw::WindowTitle,
    split: adw::NavigationSplitView,
    banner: adw::Banner,
    /// The Breve surface the list is limited to: its title, its texts and the entries that show
    /// them, which a reload finds again.
    pub(crate) surface: RefCell<Option<KeptSurface>>,
    surface_banner: adw::Banner,
    content: adw::NavigationPage,
    rows: RefCell<HashMap<usize, Row>>,
    page: RefCell<Option<Rc<Page>>>,
    current: Cell<Option<usize>>,
    /// While the review is written again, the list works and no text changes.
    refreshing: Cell<bool>,
    applying: Cell<bool>,
}

impl Ui {
    pub fn build(app: &adw::Application, state: Rc<State>) -> Rc<Self> {
        let strings = gtk::StringList::new(&[]);
        let filter = gtk::CustomFilter::new(|_| true);
        let filtered = gtk::FilterListModel::new(Some(strings.clone()), Some(filter.clone()));
        let selection = gtk::SingleSelection::new(Some(filtered.clone()));
        selection.set_autoselect(false);
        selection.set_selected(gtk::INVALID_LIST_POSITION);
        let factory = gtk::SignalListItemFactory::new();
        let list = gtk::ListView::new(Some(selection.clone()), Some(factory.clone()));
        list.add_css_class("navigation-sidebar");
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Find a text, a file or a note")
            .hexpand(true)
            .build();
        let show = gtk::DropDown::from_strings(&SHOWS.map(|(_, label)| label));
        show.set_tooltip_text(Some("Show"));
        let apply_button = gtk::Button::builder()
            .label("Apply")
            .tooltip_text("Apply all edits into the source and commit them (Ctrl+Enter)")
            .sensitive(false)
            .build();
        // With an action name, GTK sets the button's sensitivity from the action and undoes
        // `refresh_counts`. Ctrl+Enter keeps the action so it can say there's nothing to apply.
        apply_button.connect_clicked(|button| {
            let _ = button.activate_action("win.apply", None);
        });
        let title = adw::WindowTitle::new("Strings", "");
        let content = adw::NavigationPage::new(&empty_page(), "String");
        let list_stack = gtk::Stack::new();
        let sidebar = sidebar(&title, &search, &show, &list, &apply_button, &list_stack);
        let split = adw::NavigationSplitView::builder()
            .sidebar(&sidebar)
            .content(&content)
            .min_sidebar_width(340.0)
            .max_sidebar_width(480.0)
            .build();
        let banner =
            adw::Banner::new("Reading the strings of the source again. You can edit in a moment.");
        let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
        frame.append(&banner);
        let surface_banner = adw::Banner::builder().button_label("Show All").build();
        surface_banner.set_action_name(Some("win.all-strings"));
        frame.append(&surface_banner);
        split.set_vexpand(true);
        frame.append(&split);
        let status = crate::status::Bar::new();
        frame.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        frame.append(&status.widget);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&frame));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Breve Strings")
            .default_width(1180)
            .default_height(760)
            .content(&toasts)
            .build();
        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            760.0,
            adw::LengthUnit::Sp,
        ));
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(breakpoint);
        let ui = Rc::new(Self {
            state,
            window,
            toasts,
            status,
            list_stack,
            autosave: RefCell::default(),
            strings,
            filter,
            filtered,
            selection,
            list,
            search,
            show,
            apply_button,
            title,
            split,
            banner,
            surface: RefCell::default(),
            surface_banner,
            content,
            rows: RefCell::default(),
            page: RefCell::default(),
            current: Cell::new(None),
            refreshing: Cell::new(false),
            applying: Cell::new(false),
        });
        ui.wire(&factory);
        ui.fill();
        OPEN.with(|open| open.borrow_mut().push(ui.clone()));
        // `destroy` fires only after the last reference goes and the `Ui` holds the window; use
        // `unrealize`, which the close emits first.
        let weak = Rc::downgrade(&ui);
        ui.window.connect_unrealize(move |_| {
            // Stop the Preview Breve with the editor, even with the picks off.
            crate::preview::stop_now();
            if let Some(ui) = weak.upgrade() {
                OPEN.with(|open| open.borrow_mut().retain(|held| !Rc::ptr_eq(held, &ui)));
            }
        });
        crate::watch::follow_review(&ui);
        ui
    }

    fn wire(self: &Rc<Self>, factory: &gtk::SignalListItemFactory) {
        let weak = Rc::downgrade(self);
        factory.connect_setup(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            let row = row_widget();
            let click = gtk::GestureClick::new();
            let weak = weak.clone();
            let item_weak = item.downgrade();
            click.connect_released(move |_, _, _, _| {
                if let (Some(ui), Some(item)) = (weak.upgrade(), item_weak.upgrade()) {
                    if let Some(index) = item.item().as_ref().and_then(index_of) {
                        if let Some(position) = ui.position(index) {
                            ui.selection.set_selected(position);
                        }
                        ui.open(index);
                        ui.focus_field();
                    }
                }
            });
            row.add_controller(click);
            item.set_child(Some(&row));
        });
        let weak = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let (Some(ui), Some((index, row))) = (weak.upgrade(), bound(item)) else {
                return;
            };
            ui.dress(index, &row);
            ui.rows.borrow_mut().insert(index, row);
        });
        let weak = Rc::downgrade(self);
        factory.connect_unbind(move |_, item| {
            // A refill can bind an entry's new row before unbinding the old one; remove only the
            // same row from the map.
            if let (Some(ui), Some((index, row))) = (weak.upgrade(), bound(item)) {
                let mut rows = ui.rows.borrow_mut();
                if rows.get(&index).is_some_and(|held| held.title == row.title) {
                    rows.remove(&index);
                }
            }
        });
        let weak: Weak<Self> = Rc::downgrade(self);
        self.filter.set_filter_func(move |item| {
            let Some(ui) = weak.upgrade() else {
                return true;
            };
            index_of(item).is_some_and(|index| ui.shows(index))
        });
        let refilter = {
            let weak = Rc::downgrade(self);
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.filter.changed(gtk::FilterChange::Different);
                }
            }
        };
        let again = refilter.clone();
        self.search.connect_search_changed(move |_| again());
        self.search
            .connect_stop_search(|search| search.set_text(""));
        let weak = Rc::downgrade(self);
        self.search.connect_activate(move |_| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            // Enter can arrive before the search delay ends.
            ui.filter.changed(gtk::FilterChange::Different);
            if ui.filtered.n_items() > 0 {
                if let Some(index) = ui.filtered.item(0).as_ref().and_then(index_of) {
                    ui.reveal(index);
                    ui.focus_field();
                }
            }
        });
        self.show.connect_selected_notify(move |_| refilter());
        let weak = Rc::downgrade(self);
        self.list.connect_activate(move |list, position| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.selection.set_selected(position);
            if let Some(index) = list
                .model()
                .and_then(|m| m.item(position))
                .as_ref()
                .and_then(index_of)
            {
                ui.open(index);
                ui.focus_field();
            }
        });
        let weak = Rc::downgrade(self);
        self.selection
            .connect_selected_item_notify(move |selection| {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                if let Some(index) = selection.selected_item().as_ref().and_then(index_of) {
                    ui.open(index);
                }
            });
        let weak = Rc::downgrade(self);
        self.filtered.connect_items_changed(move |_, _, _, _| {
            if let Some(ui) = weak.upgrade() {
                ui.refresh_counts();
            }
        });
        crate::keys::actions(self);
        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |window| {
            let Some(ui) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let saved = ui.state.draft.borrow_mut().save();
            match saved {
                Ok(()) => glib::Propagation::Proceed,
                // The edits exist only in the editor; the window stays until
                // the user chooses to lose them.
                Err(error) => {
                    unsaved_close(window, &error);
                    glib::Propagation::Stop
                }
            }
        });
    }

    pub fn fill(&self) {
        let names: Vec<String> = (0..self.state.len()).map(|i| i.to_string()).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.strings.splice(0, self.strings.n_items(), &names);
        self.refresh_counts();
    }

    fn shows(&self, index: usize) -> bool {
        if let Some(kept) = &*self.surface.borrow() {
            if !kept.entries.contains(&index) {
                return false;
            }
        }
        let draft = self.state.draft.borrow();
        let marks = Marks {
            edited: draft.edited(index),
            unsaved: draft.unsaved(index),
            error: self.state.has_error(index),
            warning: self.state.has_warning(index),
            reviewed: self.state.is_reviewed(index),
        };
        let show = Show::of(self.show.selected());
        shows(
            &draft.entries[index],
            draft.texts(index),
            marks,
            show,
            &self.search.text(),
        )
    }

    fn dress(&self, index: usize, row: &Row) {
        let draft = self.state.draft.borrow();
        let entry = &draft.entries[index];
        let text = draft
            .texts(index)
            .first()
            .filter(|t| !t.is_empty())
            .unwrap_or(&entry.id);
        row.title.set_text(text.lines().next().unwrap_or_default());
        let place = match entry.references.as_slice() {
            [] => String::new(),
            [one] => format!("{}:{}", one.file, one.line),
            [one, rest @ ..] => format!("{}:{} and {} more", one.file, one.line, rest.len()),
        };
        row.place.set_text(&place);
        let (icon, class, tip) = if self.state.has_error(index) {
            ("process-stop-symbolic", "error", "This string has an error")
        } else if self.state.has_warning(index) {
            (
                "dialog-warning-symbolic",
                "warning",
                "This string has a warning",
            )
        } else if draft.unsaved(index) {
            ("media-record-symbolic", "dim-label", "Not saved yet")
        } else if self.state.is_reviewed(index) {
            ("object-select-symbolic", "success", "Reviewed")
        } else if draft.edited(index) {
            ("document-edit-symbolic", "accent", "Edited")
        } else {
            ("", "", "")
        };
        row.icon
            .set_icon_name(Some(icon).filter(|name| !name.is_empty()));
        for class in ["error", "warning", "accent", "dim-label", "success"] {
            row.icon.remove_css_class(class);
        }
        if !class.is_empty() {
            row.icon.add_css_class(class);
        }
        row.icon
            .set_tooltip_text(Some(tip).filter(|tip| !tip.is_empty()));
    }

    pub fn refresh_counts(&self) {
        let counts = self.state.counts();
        let shown = self.filtered.n_items() as usize;
        let mut parts = vec![if shown == counts.strings {
            format!("{} strings", counts.strings)
        } else {
            format!("{shown} of {} strings", counts.strings)
        }];
        parts.push(format!("{} reviewed", counts.reviewed));
        if counts.edited > 0 {
            parts.push(format!("{} edited", counts.edited));
        }
        if counts.unsaved > 0 {
            parts.push(format!("{} not saved", counts.unsaved));
        }
        if counts.errors > 0 {
            parts.push(format!("{} with errors", counts.errors));
        }
        if counts.warnings > 0 {
            parts.push(format!("{} with warnings", counts.warnings));
        }
        self.list_stack
            .set_visible_child_name(if shown == 0 { "none" } else { "list" });
        self.title.set_subtitle(&parts.join(" · "));
        if let Some(kept) = &*self.surface.borrow() {
            let reviewed = kept
                .entries
                .iter()
                .filter(|&&i| self.state.is_reviewed(i))
                .count();
            self.surface_banner.set_title(&format!(
                "{} strings of {} · {reviewed} reviewed",
                kept.entries.len(),
                kept.title
            ));
        }
        self.sync_apply_buttons(counts.edited);
    }

    fn sync_apply_buttons(&self, edited: usize) {
        let sensitive = edited > 0 && !self.applying.get() && !self.refreshing.get();
        let label = if edited > 0 {
            format!("Apply ({edited})")
        } else {
            "Apply".to_owned()
        };
        let page = self.page.borrow();
        let buttons =
            std::iter::once(&self.apply_button).chain(page.as_ref().map(|page| &page.apply_button));
        for button in buttons {
            button.set_label(&label);
            button.set_sensitive(sensitive);
            if edited > 0 {
                button.add_css_class("suggested-action");
            } else {
                button.remove_css_class("suggested-action");
            }
        }
    }

    /// Limits the list to a surface's `(title, texts)` strings, or shows every string again with
    /// `None`. Returns the string count.
    pub fn keep_to(&self, surface: Option<(String, Vec<String>)>) -> usize {
        let kept = surface.map(|(title, texts)| {
            let entries = crate::surfaces::entries_of(&self.state.draft.borrow().entries, &texts);
            KeptSurface {
                title,
                texts,
                entries,
            }
        });
        let count = kept.as_ref().map_or(0, |kept| kept.entries.len());
        self.surface_banner.set_revealed(kept.is_some());
        self.surface.replace(kept);
        self.filter.changed(gtk::FilterChange::Different);
        self.refresh_counts();
        count
    }

    /// [`Ui::changed`] for many entries, with one count and one write of the site edits.
    pub fn changed_many(&self, indexes: &[usize]) {
        for &index in indexes {
            self.state.recheck(index);
            if let Some(row) = self.rows.borrow().get(&index) {
                self.dress(index, row);
            }
        }
        self.state.publish_site_edits(None);
        self.refresh_counts();
        if let Some(page) = self.page.borrow().as_ref() {
            page.refresh_checks(&self.state);
        }
    }

    pub fn changed(&self, index: usize) {
        self.state.recheck(index);
        self.state.publish_site_edits(Some(index));
        if let Some(row) = self.rows.borrow().get(&index) {
            self.dress(index, row);
        }
        self.refresh_counts();
        if let Some(page) = self.page.borrow().as_ref() {
            page.refresh_checks(&self.state);
        }
    }

    pub fn save_soon(self: &Rc<Self>) {
        if let Some(source) = self.autosave.take() {
            source.remove();
        }
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
            if let Some(ui) = weak.upgrade() {
                ui.autosave.take();
                ui.save_quietly();
            }
        });
        self.autosave.replace(Some(source));
    }

    /// Saves silently on success. A failure stays in the bar.
    pub fn save_quietly(&self) -> bool {
        if let Some(source) = self.autosave.take() {
            source.remove();
        }
        if self.state.draft.borrow().unsaved_count() == 0 {
            return true;
        }
        let result = self.state.draft.borrow_mut().save();
        for (index, row) in self.rows.borrow().iter() {
            self.dress(*index, row);
        }
        self.refresh_counts();
        match result {
            Ok(()) => true,
            Err(error) => {
                self.fail(&format!("Not saved: {error}"));
                false
            }
        }
    }

    pub fn save(&self) {
        let had = self.state.draft.borrow().unsaved_count();
        if self.save_quietly() && had > 0 {
            self.status.note("Saved po/review.po", false);
        }
    }

    pub fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
        self.status.note(text, false);
    }

    pub fn fail(&self, text: &str) {
        self.status.note(text, true);
    }

    fn open(self: &Rc<Self>, index: usize) {
        // An arrow key in the list opens a string too; focus stays put. A caller that wants the
        // field calls `focus_field`.
        if self.current.get() == Some(index) {
            self.split.set_show_content(true);
            return;
        }
        self.current.set(Some(index));
        let page = page::build(self, index);
        self.content.set_child(Some(&page.widget));
        self.content.set_title(&page.title);
        *self.page.borrow_mut() = Some(page);
        self.sync_apply_buttons(self.state.counts().edited);
        self.split.set_show_content(true);
    }

    /// Shows `widget` only while the list is collapsed beside the page (a narrow window), where the
    /// list's Apply button is hidden.
    pub fn show_while_collapsed(&self, widget: &impl IsA<gtk::Widget>) {
        self.split
            .bind_property("collapsed", widget.as_ref(), "visible")
            .sync_create()
            .build();
    }

    pub fn focus_field(&self) {
        if let Some(page) = self.page.borrow().as_ref() {
            page.focus();
        }
    }

    /// Selects entry `index`, even if the search or the Show choice hid it.
    pub fn reveal(self: &Rc<Self>, index: usize) {
        if self.position(index).is_none() {
            self.search.set_text("");
            self.show.set_selected(0);
            self.filter.changed(gtk::FilterChange::LessStrict);
            self.status.note(
                "The search and the Show choice were cleared to show the string",
                false,
            );
        }
        if let Some(position) = self.position(index) {
            self.selection.set_selected(position);
            self.list
                .scroll_to(position, gtk::ListScrollFlags::FOCUS, None);
        }
        self.open(index);
        self.window.present();
    }

    #[cfg(test)]
    pub fn click_row(&self, position: u32) -> bool {
        let item = self.list.first_child().and_then(|child| {
            std::iter::successors(Some(child), |w| w.next_sibling()).nth(position as usize)
        });
        let Some(item) = item else {
            return false;
        };
        if let Some(row) = item.first_child() {
            for ctrl in row.observe_controllers().into_iter().flatten() {
                if let Ok(click) = ctrl.downcast::<gtk::GestureClick>() {
                    click.emit_by_name::<()>("released", &[&1i32, &0.0f64, &0.0f64]);
                    return true;
                }
            }
        }
        item.activate_action("listitem.select", Some(&(false, false).to_variant()))
            .is_ok()
    }

    #[cfg(test)]
    pub fn shown_title(&self) -> String {
        self.content.title().to_string()
    }

    #[cfg(test)]
    pub fn activate_row(&self, position: u32) {
        self.list.emit_by_name::<()>("activate", &[&position]);
    }

    #[cfg(test)]
    pub fn search(&self, text: &str) {
        self.search.set_text(text);
        self.search.emit_activate();
    }

    #[cfg(test)]
    pub fn apply_label(&self) -> String {
        self.apply_button
            .label()
            .map(|s| s.to_string())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub fn apply_sensitive(&self) -> bool {
        self.apply_button.is_sensitive()
    }

    #[cfg(test)]
    pub fn page_apply_label(&self) -> Option<String> {
        self.page
            .borrow()
            .as_ref()
            .and_then(|page| page.apply_button.label())
            .map(|s| s.to_string())
    }

    #[cfg(test)]
    pub fn page_apply_sensitive(&self) -> Option<bool> {
        self.page
            .borrow()
            .as_ref()
            .map(|page| page.apply_button.is_sensitive())
    }

    pub fn find(&self) {
        self.search.grab_focus();
    }

    pub fn step(self: &Rc<Self>, delta: i32) {
        let count = self.filtered.n_items();
        let selected = self.selection.selected();
        if let Some(position) = step_position(selected, count, delta) {
            self.selection.set_selected(position);
            self.list
                .scroll_to(position, gtk::ListScrollFlags::NONE, None);
            if let Some(index) = self.filtered.item(position).as_ref().and_then(index_of) {
                self.open(index);
                self.focus_field();
            }
        }
    }

    /// Opens the next string with a problem, or the previous one with a negative `delta`.
    pub fn problem(self: &Rc<Self>, delta: i32) {
        let len = self.state.len();
        let found = cycle(len, self.current.get(), delta)
            .find(|&i| self.state.has_error(i) || self.state.has_warning(i));
        match found {
            Some(index) => {
                self.reveal(index);
                self.focus_field();
            }
            None => self.status.note("No string has a problem", false),
        }
    }

    pub fn refilter(&self) {
        self.filter.changed(gtk::FilterChange::Different);
    }

    pub fn current(&self) -> Option<usize> {
        self.current.get()
    }

    /// First shown string after the open one that passes `test`, in list order, wrapping around.
    pub fn next_shown(&self, test: impl Fn(usize) -> bool) -> Option<usize> {
        let count = self.filtered.n_items() as usize;
        let at = self
            .current
            .get()
            .and_then(|i| self.position(i))
            .map(|p| p as usize);
        cycle(count, at, 1)
            .filter_map(|p| self.filtered.item(p as u32).as_ref().and_then(index_of))
            .find(|&i| Some(i) != self.current.get() && test(i))
    }

    /// Rebuilds the open string's page after a change from outside its fields.
    pub fn reopen(self: &Rc<Self>) {
        if let Some(index) = self.current.take() {
            self.open(index);
        }
    }

    fn position(&self, index: usize) -> Option<u32> {
        (0..self.filtered.n_items())
            .find(|&p| self.filtered.item(p).as_ref().and_then(index_of) == Some(index))
    }

    /// Rebuilds the list and page, as after an apply. If the review holds no edits, regenerates it
    /// from the source with `just strings`, since its places go stale with each commit.
    pub fn refresh(self: &Rc<Self>) {
        if self.state.counts().edited > 0 {
            return;
        }
        self.set_refreshing(true);
        let task = self
            .status
            .start_task("Reloading the strings from the source");
        let ui = self.clone();
        glib::spawn_future_local(async move {
            let done = crate::run::run(&ui.state.root, &["just", "strings"]).await;
            ui.status.log(&done.output);
            ui.status.end_task(task);
            if !done.ok {
                ui.fail("The list didn't reload. Press Output for the reason.");
            } else if let Err(error) = ui.state.reload() {
                ui.fail(&error);
            } else {
                ui.status.note("The list is up to date", false);
            }
            ui.set_refreshing(false);
            ui.reload();
        });
    }

    /// Whether the editor or its apply is writing the review. A file change then doesn't come from
    /// another program.
    pub fn refreshing(&self) -> bool {
        self.refreshing.get() || self.applying.get()
    }

    /// Blocks the actions that write or read the review (a second apply, a preview, a reload).
    pub fn set_applying(&self, on: bool) {
        self.applying.set(on);
        self.hold_actions(on);
    }

    // Freezes the edits while the review is rewritten. The list and pages keep working; a
    // refresh then never looks like a frozen window.
    fn set_refreshing(&self, on: bool) {
        self.refreshing.set(on);
        self.banner.set_revealed(on);
        self.hold_actions(on);
    }

    fn hold_actions(&self, on: bool) {
        for name in ["save", "apply", "preview", "reload", "replace", "review"] {
            if let Some(action) = self
                .window
                .lookup_action(name)
                .and_downcast::<gio::SimpleAction>()
            {
                action.set_enabled(!on);
            }
        }
        self.sync_apply_buttons(self.state.counts().edited);
    }

    pub fn reload(self: &Rc<Self>) {
        let current = self.current.take();
        let surface = self.surface.take();
        self.keep_to(surface.map(|kept| (kept.title, kept.texts)));
        self.fill();
        if !self.search.text().is_empty() {
            self.filter.changed(gtk::FilterChange::Different);
        }
        if let Some(index) = current.filter(|&i| i < self.state.len()) {
            self.reveal(index);
        } else {
            // The open string is gone, as after a merge; its page holds an
            // index past the catalog, which a keystroke would read.
            self.page.borrow_mut().take();
            self.content.set_child(Some(&empty_page()));
            self.content.set_title("String");
        }
    }
}

fn sidebar(
    title: &adw::WindowTitle,
    search: &gtk::SearchEntry,
    show: &gtk::DropDown,
    list: &gtk::ListView,
    apply: &gtk::Button,
    stack: &gtk::Stack,
) -> adw::NavigationPage {
    let header = adw::HeaderBar::builder().title_widget(title).build();
    header.pack_end(&crate::keys::main_menu());
    header.pack_end(apply);
    let tools = gtk::Box::builder()
        .spacing(6)
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(6)
        .build();
    tools.append(search);
    tools.append(show);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.add_top_bar(&tools);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(list)
        .build();
    stack.add_named(&scroller, Some("list"));
    let none = adw::StatusPage::builder()
        .icon_name("edit-find-symbolic")
        .title("No Strings Match")
        .description("Change the search or the Show choice")
        .build();
    none.add_css_class("compact");
    stack.add_named(&none, Some("none"));
    view.set_content(Some(stack));
    adw::NavigationPage::new(&view, "Strings")
}

fn empty_page() -> gtk::Widget {
    let status = adw::StatusPage::builder()
        .icon_name("text-x-generic-symbolic")
        .title("Select a String")
        .description(
            "Or press Preview, then Ctrl+Shift+click a text in the Breve that it starts. \
             The Flatpak and an installed Breve send no text.",
        )
        .build();
    let header = adw::HeaderBar::new();
    header.pack_end(&crate::page::preview_button());
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&status));
    view.upcast()
}

fn unsaved_close(window: &adw::ApplicationWindow, error: &str) {
    let dialog = adw::AlertDialog::new(Some("The edits are not saved"), Some(error));
    dialog.add_responses(&[("keep", "Keep Open"), ("discard", "Close Without Saving")]);
    dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("keep"));
    dialog.set_close_response("keep");
    let closing = window.clone();
    dialog.connect_response(Some("discard"), move |_, _| closing.destroy());
    dialog.present(Some(window));
}

#[cfg(test)]
mod tests;
