use std::collections::HashSet;

use gtk::prelude::*;

const CAP: usize = 2000;

pub(super) struct Snapshot {
    mapped: HashSet<gtk::Widget>,
}

impl Snapshot {
    pub(super) fn take() -> Self {
        let mut mapped = HashSet::new();
        for window in toplevels() {
            collect_mapped(window.upcast_ref(), &mut mapped);
        }
        Self { mapped }
    }

    /// Every text of every part that came on screen since the snapshot. A widget that
    /// wasn't mapped then yields all texts under it, including texts another window
    /// also shows. Each part has its own cap.
    pub(super) fn new_texts(&self) -> Vec<String> {
        let mut texts = Vec::new();
        let mut seen = HashSet::new();
        for window in toplevels() {
            self.find_new(window.upcast_ref(), &mut texts, &mut seen);
        }
        texts
    }

    fn find_new(&self, widget: &gtk::Widget, texts: &mut Vec<String>, seen: &mut HashSet<String>) {
        if !widget.is_mapped() {
            return;
        }
        if !self.mapped.contains(widget) {
            let mut part = Vec::new();
            walk(widget, &mut part, seen);
            texts.extend(part);
            return;
        }
        let mut child = widget.first_child();
        while let Some(at) = child {
            self.find_new(&at, texts, seen);
            child = at.next_sibling();
        }
    }
}

fn collect_mapped(widget: &gtk::Widget, mapped: &mut HashSet<gtk::Widget>) {
    if !widget.is_mapped() {
        return;
    }
    mapped.insert(widget.clone());
    let mut child = widget.first_child();
    while let Some(at) = child {
        collect_mapped(&at, mapped);
        child = at.next_sibling();
    }
}

/// Each text a mapped widget under `root` shows, once, in tree order.
#[cfg(test)]
pub(super) fn shown_in(root: &gtk::Widget) -> Vec<String> {
    let mut texts = Vec::new();
    walk(root, &mut texts, &mut HashSet::new());
    texts
}

pub(super) fn toplevels() -> Vec<gtk::Window> {
    let list = gtk::Window::toplevels();
    crate::support::list_model::items::<gtk::Window>(&list).collect()
}

fn walk(widget: &gtk::Widget, texts: &mut Vec<String>, seen: &mut HashSet<String>) {
    if !widget.is_mapped() || texts.len() >= CAP {
        return;
    }
    for text in crate::support::string_pick::shown(widget) {
        if !text.trim().is_empty() && seen.insert(text.clone()) {
            texts.push(text);
        }
    }
    let mut child = widget.first_child();
    while let Some(at) = child {
        walk(&at, texts, seen);
        child = at.next_sibling();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn new_part_inherits_shared_texts() {
        skip_without_gtk!();
        let old = gtk::Window::new();
        old.set_child(Some(&gtk::Label::new(Some("Cancel"))));
        old.present();
        crate::test_support::pump_until(|| old.is_mapped());
        let before = Snapshot::take();
        let new = gtk::Window::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&gtk::Label::new(Some("Cancel")));
        column.append(&gtk::Label::new(Some("Delete Message")));
        new.set_child(Some(&column));
        new.present();
        crate::test_support::pump_until(|| new.is_mapped());
        assert_eq!(before.new_texts(), vec!["Cancel", "Delete Message"]);
        old.destroy();
        new.destroy();
    }

    #[gtk::test]
    fn new_texts_survive_busy_window() {
        skip_without_gtk!();
        let busy = gtk::Window::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for at in 0..(CAP + 50) {
            column.append(&gtk::Label::new(Some(&format!("Row {at}"))));
        }
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_child(Some(&column));
        busy.set_child(Some(&scroller));
        busy.present();
        crate::test_support::pump_until(|| busy.is_mapped());
        let before = Snapshot::take();
        let new = gtk::Window::new();
        new.set_child(Some(&gtk::Label::new(Some("Report Message"))));
        new.present();
        crate::test_support::pump_until(|| new.is_mapped());
        assert_eq!(before.new_texts(), vec!["Report Message"]);
        busy.destroy();
        new.destroy();
    }

    #[test]
    fn hidden_widget_shows_no_text() {
        if !crate::test_support::gtk_init_or_skip() {
            return;
        }
        let window = gtk::Window::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let shown = gtk::Label::new(Some("Shown"));
        let hidden = gtk::Label::new(Some("Hidden"));
        hidden.set_visible(false);
        column.append(&shown);
        column.append(&hidden);
        column.append(&gtk::Label::new(Some("Shown")));
        window.set_child(Some(&column));
        window.present();
        crate::test_support::pump_until(|| shown.is_mapped());
        assert_eq!(shown_in(window.upcast_ref()), vec!["Shown"]);
        window.destroy();
    }
}
