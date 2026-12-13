//! Shows a long list of rows one page at a time, under a row that appends the
//! next page. See [`crate::domain::paging`].

use std::rc::Rc;

use adw::prelude::*;

use crate::domain::paging::page_end;

/// A container that takes rows: a list box, a preferences group or a box.
pub(crate) trait RowHost: IsA<gtk::Widget> {
    fn put(&self, row: &gtk::Widget);
    fn take(&self, row: &gtk::Widget);
}

impl RowHost for gtk::ListBox {
    fn put(&self, row: &gtk::Widget) {
        self.append(row);
    }
    fn take(&self, row: &gtk::Widget) {
        self.remove(row);
    }
}

impl RowHost for adw::PreferencesGroup {
    fn put(&self, row: &gtk::Widget) {
        self.add(row);
    }
    fn take(&self, row: &gtk::Widget) {
        self.remove(row);
    }
}

impl RowHost for adw::ExpanderRow {
    fn put(&self, row: &gtk::Widget) {
        self.add_row(row);
    }
    fn take(&self, row: &gtk::Widget) {
        self.remove(row);
    }
}

impl RowHost for gtk::Box {
    fn put(&self, row: &gtk::Widget) {
        self.append(row);
    }
    fn take(&self, row: &gtk::Widget) {
        self.remove(row);
    }
}

/// Appends the first page of `items` to `host`, one row from `build` per item. While
/// items remain, a row titled `more` appends the next page in its place. The rows hold
/// `host` weakly.
pub(crate) fn append_paged<H: RowHost, T: 'static>(
    host: &H,
    items: Rc<Vec<T>>,
    more: &str,
    build: Rc<dyn Fn(&T) -> gtk::Widget>,
) {
    append_from(host, items, 0, more, build);
}

fn append_from<H: RowHost, T: 'static>(
    host: &H,
    items: Rc<Vec<T>>,
    from: usize,
    more: &str,
    build: Rc<dyn Fn(&T) -> gtk::Widget>,
) {
    let to = page_end(from, items.len());
    for item in items.get(from..to).unwrap_or_default() {
        host.put(&build(item));
    }
    if to >= items.len() {
        return;
    }
    let row = adw::ButtonRow::builder().title(more).build();
    let (weak, title) = (host.downgrade(), more.to_owned());
    row.connect_activated(move |row| {
        if let Some(host) = weak.upgrade() {
            host.take(row.upcast_ref());
            append_from(&host, items.clone(), to, &title, build.clone());
        }
    });
    host.put(row.upcast_ref());
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use adw::prelude::*;

    use super::append_paged;
    use crate::domain::paging::PAGE;

    fn rows(list: &gtk::ListBox) -> Vec<gtk::Widget> {
        let mut found = Vec::new();
        let mut child = list.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            found.push(widget);
        }
        found
    }

    #[test]
    fn long_list_has_more_row() {
        skip_without_gtk!();
        let list = gtk::ListBox::new();
        let items: Rc<Vec<usize>> = Rc::new((0..PAGE + 5).collect());
        let build: Rc<dyn Fn(&usize) -> gtk::Widget> =
            Rc::new(|n| gtk::Label::new(Some(&n.to_string())).upcast());
        append_paged(&list, items, "Show More", build);
        let shown = rows(&list);
        assert_eq!(shown.len(), PAGE + 1);
        let more = shown
            .last()
            .and_then(|row| row.downcast_ref::<adw::ButtonRow>())
            .expect("the last row adds the next page")
            .clone();
        more.emit_by_name::<()>("activated", &[]);
        let shown = rows(&list);
        assert_eq!(shown.len(), PAGE + 5, "the rest, and no row for more");
        assert!(shown.iter().all(|row| !row.is::<adw::ButtonRow>()));
    }

    #[test]
    fn short_list_no_more_row() {
        skip_without_gtk!();
        let group = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let build: Rc<dyn Fn(&u8) -> gtk::Widget> = Rc::new(|_| gtk::Label::new(None).upcast());
        append_paged(&group, Rc::new(vec![1, 2]), "Show More", build);
        assert_eq!(group.observe_children().n_items(), 2);
    }
}
