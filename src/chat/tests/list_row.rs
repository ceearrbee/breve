//! Message row set up by a list factory, and the list row that contains it.

use gtk::prelude::*;

use crate::chat::row::ChatRow;

// Set up like the timeline factory, in a shown window.
fn list_of_rows(model: &gtk::StringList) -> (gtk::Window, gtk::ListView) {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let item = crate::support::widgets::list_item(item);
        let row = ChatRow::default();
        row.set_list_item(item);
        item.set_child(Some(&row));
    });
    let selection = gtk::NoSelection::new(Some(model.clone()));
    let list = gtk::ListView::new(Some(selection), Some(factory));
    let window = gtk::Window::new();
    window.set_child(Some(&list));
    window.present();
    (window, list)
}

fn list_rows(list: &gtk::ListView) -> Vec<gtk::Widget> {
    let mut rows = Vec::new();
    let mut child = list.first_child();
    while let Some(widget) = child {
        if widget.first_child().and_downcast::<ChatRow>().is_some() {
            rows.push(widget.clone());
        }
        child = widget.next_sibling();
    }
    rows
}

fn watches_focus(widget: &gtk::Widget) -> bool {
    let controllers = widget.observe_controllers();
    (0..controllers.n_items()).any(|i| {
        controllers
            .item(i)
            .and_downcast::<gtk::EventControllerFocus>()
            .is_some()
    })
}

#[test]
fn added_rows_keep_list_focus() {
    skip_without_gtk!();
    let model = gtk::StringList::new(&["a", "b"]);
    let (window, list) = list_of_rows(&model);
    crate::test_support::pump();
    model.splice(0, 0, &["c", "d", "e"]);
    crate::test_support::pump();
    let rows = list_rows(&list);
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(watches_focus), "rows watch focus");
    window.destroy();
}
