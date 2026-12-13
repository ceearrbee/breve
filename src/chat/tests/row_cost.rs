//! Heap cost of a message row. The test only measures and is ignored by default. Run `cargo nextest
//! run --run-ignored only row_heap_cost --no-capture`.

use crate::chat::row::ChatRow;

fn heap_in_use() -> usize {
    // SAFETY: `mallinfo2` reads only the allocator's counters.
    unsafe { libc::mallinfo2().uordblks }
}

#[test]
#[ignore = "a measurement"]
fn row_heap_cost() {
    const ROWS: usize = 300;
    skip_without_gtk!();
    let warm = ChatRow::default();
    drop(warm);
    let before = heap_in_use();
    let rows: Vec<ChatRow> = (0..ROWS).map(|_| ChatRow::default()).collect();
    let after = heap_in_use();
    println!(
        "row heap cost: {} bytes for each of {ROWS} rows",
        after.saturating_sub(before) / ROWS
    );
    drop(rows);
}

fn action_bar() -> gtk::Box {
    use gtk::prelude::*;
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    for icon in ["face-smile-symbolic", "view-more-symbolic"] {
        let button = gtk::MenuButton::builder().icon_name(icon).build();
        bar.append(&button);
    }
    for icon in [
        "mail-reply-sender-symbolic",
        "mail-reply-all-symbolic",
        "view-refresh-symbolic",
        "document-edit-symbolic",
        "user-trash-symbolic",
    ] {
        bar.append(&gtk::Button::from_icon_name(icon));
    }
    bar
}

#[test]
#[ignore = "a measurement"]
fn action_bar_heap_cost() {
    const BARS: usize = 300;
    skip_without_gtk!();
    drop(action_bar());
    let before = heap_in_use();
    let bars: Vec<gtk::Box> = (0..BARS).map(|_| action_bar()).collect();
    let after = heap_in_use();
    println!(
        "action bar heap cost: {} bytes for each of {BARS} bars",
        after.saturating_sub(before) / BARS
    );
    drop(bars);
}

fn descendants(widget: &gtk::Widget) -> usize {
    use gtk::prelude::*;
    let mut count = 1;
    let mut child = widget.first_child();
    while let Some(next) = child {
        count += descendants(&next);
        child = next.next_sibling();
    }
    count
}

fn print_tree(widget: &gtk::Widget, depth: usize) {
    use gtk::prelude::*;
    let n = descendants(widget);
    if n < 3 || depth > 7 {
        return;
    }
    let id = widget.buildable_id().unwrap_or_default();
    println!(
        "{:indent$}{n:4} {} {id} {}",
        "",
        widget.type_().name(),
        if widget.is_visible() { "" } else { "(hidden)" },
        indent = depth * 2
    );
    let mut child = widget.first_child();
    while let Some(next) = child {
        print_tree(&next, depth + 1);
        child = next.next_sibling();
    }
}

#[test]
#[ignore = "a measurement"]
fn row_widget_count() {
    use gtk::prelude::*;
    skip_without_gtk!();
    let row = ChatRow::default();
    print_tree(row.upcast_ref(), 0);
}
