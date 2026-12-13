//! User filter: matches a member by part of the name or user ID, or a whole ID of someone who left.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;

type Listeners = Rc<RefCell<Vec<Rc<dyn Fn()>>>>;

pub(super) struct UserField {
    pub(super) root: gtk::Box,
    pub(super) entry: gtk::SearchEntry,
    popover: gtk::Popover,
    list: gtk::ListBox,
    sender_choices: Rc<RefCell<Vec<(String, String)>>>,
    offered: Rc<RefCell<Vec<String>>>,
    picked: Rc<RefCell<Option<(String, String)>>>,
    // Set while the field writes its own text. The pick then doesn't change.
    writing: Rc<Cell<bool>>,
    changed: Listeners,
}

impl UserField {
    pub(super) fn new() -> Rc<Self> {
        let entry = gtk::SearchEntry::builder()
            .placeholder_text(gettextrs::gettext("Anyone"))
            .build();
        crate::support::widgets::name_control(&entry, &gettextrs::gettext("Sender"));
        entry.set_tooltip_text(Some(&gettextrs::gettext("Type part of a name or user ID")));
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar"])
            .build();
        let popover = gtk::Popover::builder()
            .child(&list)
            .autohide(false)
            .has_arrow(false)
            .position(gtk::PositionType::Bottom)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.append(&entry);
        popover.set_parent(&root);
        let held = popover.downgrade();
        crate::support::widgets::on_destroy(&root, move || {
            if let Some(popover) = held.upgrade() {
                popover.unparent();
            }
        });
        let field = Rc::new(Self {
            root,
            entry,
            popover,
            list,
            sender_choices: Rc::default(),
            offered: Rc::default(),
            picked: Rc::default(),
            writing: Rc::default(),
            changed: Rc::default(),
        });
        field.connect_entry();
        field
    }

    fn connect_entry(self: &Rc<Self>) {
        // `changed` fires on each letter. The delayed `search-changed` would lag the picks.
        self.entry.connect_changed(weak!(self as field, move |_| {
            field.on_text();
        }));
        self.entry.connect_activate(weak!(self as field, move |_| {
            field.pick_first();
        }));
        let popover = self.popover.downgrade();
        self.entry.connect_stop_search(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        self.list
            .connect_row_activated(weak!(self as field, move |_, row| {
                let at = usize::try_from(row.index()).unwrap_or(usize::MAX);
                let id = field.offered.borrow().get(at).cloned();
                if let Some(id) = id {
                    field.pick(&id);
                }
            }));
        let keys = gtk::EventControllerKey::new();
        let list = self.list.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Down {
                return glib::Propagation::Proceed;
            }
            match list.upgrade().and_then(|list| list.row_at_index(0)) {
                Some(row) => {
                    row.grab_focus();
                    glib::Propagation::Stop
                }
                None => glib::Propagation::Proceed,
            }
        });
        self.entry.add_controller(keys);
        // After focus leaves the field and its list, the picks are hidden.
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(weak!(self as field, move |_| {
            let popover = field.popover.clone();
            glib::idle_add_local_once(move || {
                if !popover.has_focus() && popover.focus_child().is_none() {
                    popover.popdown();
                }
            });
        }));
        self.root.add_controller(focus);
    }

    // A pick that no longer matches the text is dropped, and the list follows the text.
    fn on_text(&self) {
        if self.writing.get() {
            return;
        }
        let text = self.entry.text().to_string();
        let lost = self
            .picked
            .borrow()
            .as_ref()
            .is_some_and(|(_, name)| *name != text);
        if lost {
            self.picked.replace(None);
            self.notify();
        }
        if self.picked.borrow().is_some() {
            return;
        }
        let found = rank_members(&self.sender_choices.borrow(), &text);
        self.list.remove_all();
        for id in &found {
            let name = self.name_of(id).unwrap_or_else(|| id.clone());
            self.list.append(&offer_row(&name, id));
        }
        let shows = !found.is_empty();
        self.offered.replace(found);
        if shows && self.entry.is_mapped() {
            self.popover.popup();
        } else {
            self.popover.popdown();
        }
    }

    fn name_of(&self, id: &str) -> Option<String> {
        self.sender_choices
            .borrow()
            .iter()
            .find(|(user, _)| user == id)
            .map(|(_, name)| name.clone())
    }

    /// A typed ID wins over a member whose ID merely contains those letters.
    pub(super) fn pick_first(&self) {
        if let Some(id) = typed_user_id(&self.entry.text()) {
            self.pick(&id);
            return;
        }
        let first = self.offered.borrow().first().cloned();
        if let Some(id) = first {
            self.pick(&id);
        }
    }

    fn pick(&self, id: &str) {
        let name = self.name_of(id).unwrap_or_else(|| id.to_owned());
        self.picked.replace(Some((id.to_owned(), name.clone())));
        self.writing.set(true);
        self.entry.set_text(&name);
        self.entry.set_position(-1);
        self.writing.set(false);
        self.offered.replace(Vec::new());
        self.popover.popdown();
        self.notify();
    }

    fn notify(&self) {
        let changed = self.changed.borrow().clone();
        for changed in changed {
            changed();
        }
    }

    #[cfg(test)]
    pub(super) fn offered(&self) -> Vec<String> {
        self.offered.borrow().clone()
    }

    /// `None` is anyone.
    pub(super) fn picked_user_id(&self) -> Option<String> {
        self.picked.borrow().as_ref().map(|(id, _)| id.clone())
    }

    pub(super) fn picked_user_name(&self) -> Option<String> {
        self.picked.borrow().as_ref().map(|(_, name)| name.clone())
    }

    /// Each is a user ID and a name. A pick stays.
    pub(super) fn set_users(&self, sender_choices: &[(String, String)]) {
        self.sender_choices.replace(sender_choices.to_vec());
    }

    pub(super) fn reset(&self) {
        let had = self.picked.take().is_some();
        self.writing.set(true);
        self.entry.set_text("");
        self.writing.set(false);
        self.offered.replace(Vec::new());
        self.popover.popdown();
        if had {
            self.notify();
        }
    }

    pub(super) fn connect_changed(&self, changed: impl Fn() + 'static) {
        self.changed.borrow_mut().push(Rc::new(changed));
    }
}

fn offer_row(name: &str, id: &str) -> gtk::ListBoxRow {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(
        &gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build(),
    );
    column.append(
        &gtk::Label::builder()
            .label(id)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["caption", "dimmed"])
            .build(),
    );
    let row = gtk::ListBoxRow::builder().child(&column).build();
    row.update_property(&[gtk::accessible::Property::Label(&format!("{name}, {id}"))]);
    row
}

pub(super) const MAX_OFFERS: usize = 8;

/// Each member is a user ID and a name, and both can match. An empty query gives none.
pub(super) fn rank_members(sender_choices: &[(String, String)], query: &str) -> Vec<String> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let texts: Vec<(&str, String)> = sender_choices
        .iter()
        .map(|(id, name)| (id.as_str(), format!("{name} {id}")))
        .collect();
    crate::navigation::rank(query, texts.iter().map(|(id, text)| (*id, text.as_str())))
        .into_iter()
        .take(MAX_OFFERS)
        .map(str::to_owned)
        .collect()
}

/// Only if the text is a complete user ID.
pub(super) fn typed_user_id(text: &str) -> Option<String> {
    let text = text.trim();
    matrix_sdk::ruma::UserId::parse(text)
        .ok()
        .map(|id| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sender_choices() -> Vec<(String, String)> {
        vec![
            ("@ana.lopez:example.org".to_owned(), "Ana López".to_owned()),
            ("@bob:matrix.example".to_owned(), "Robert".to_owned()),
            ("@banana:example.org".to_owned(), "Banana Bot".to_owned()),
        ]
    }

    #[test]
    fn part_of_name_finds_person() {
        let found = rank_members(&sender_choices(), "rob");
        assert_eq!(
            found.first().map(String::as_str),
            Some("@bob:matrix.example")
        );
    }

    #[test]
    fn partial_id_finds_person() {
        let found = rank_members(&sender_choices(), "matrix.ex");
        assert_eq!(
            found.first().map(String::as_str),
            Some("@bob:matrix.example")
        );
    }

    #[test]
    fn non_adjacent_letters_find_member() {
        // "anl" is in "Ana López" as letters in order, with gaps.
        let found = rank_members(&sender_choices(), "anl");
        assert_eq!(
            found.first().map(String::as_str),
            Some("@ana.lopez:example.org")
        );
    }

    #[test]
    fn empty_field_offers_nobody() {
        assert!(rank_members(&sender_choices(), "  ").is_empty());
        let many: Vec<(String, String)> = (0..40)
            .map(|n| (format!("@user{n}:hs"), format!("User {n}")))
            .collect();
        assert_eq!(rank_members(&many, "user").len(), MAX_OFFERS);
    }

    #[test]
    fn new_letter_forgets_pick() {
        skip_without_gtk!();
        let field = UserField::new();
        field.set_users(&sender_choices());
        let changes = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = std::rc::Rc::clone(&changes);
        field.connect_changed(move || seen.set(seen.get() + 1));
        field.entry.set_text("rob");
        assert_eq!(field.offered(), ["@bob:matrix.example"]);
        assert_eq!(field.picked_user_id(), None);
        field.pick_first();
        assert_eq!(
            field.picked_user_id().as_deref(),
            Some("@bob:matrix.example")
        );
        assert_eq!(field.picked_user_name().as_deref(), Some("Robert"));
        assert_eq!(field.entry.text().as_str(), "Robert");
        assert_eq!(changes.get(), 1);
        field.entry.set_text("Roberta");
        assert_eq!(field.picked_user_id(), None);
        assert_eq!(changes.get(), 2);
        field.reset();
        assert_eq!(field.entry.text().as_str(), "");
    }

    #[test]
    fn enter_takes_unknown_user_id() {
        skip_without_gtk!();
        let field = UserField::new();
        field.set_users(&sender_choices());
        field.entry.set_text("@gone:example.org");
        assert!(field.offered().is_empty());
        field.pick_first();
        assert_eq!(field.picked_user_id().as_deref(), Some("@gone:example.org"));
    }

    #[test]
    fn typed_id_beats_near_member() {
        skip_without_gtk!();
        let field = UserField::new();
        field.set_users(&[("@bobby:example.org".to_owned(), "Bobby".to_owned())]);
        field.entry.set_text("@bob:example.org");
        assert!(!field.offered().is_empty(), "Bobby is near");
        field.pick_first();
        assert_eq!(field.picked_user_id().as_deref(), Some("@bob:example.org"));
    }

    #[test]
    fn whole_id_taken_as_typed() {
        assert_eq!(
            typed_user_id(" @gone:example.org "),
            Some("@gone:example.org".to_owned())
        );
        assert_eq!(typed_user_id("gone"), None);
        assert_eq!(typed_user_id("@gone"), None);
        assert_eq!(typed_user_id(""), None);
    }
}
