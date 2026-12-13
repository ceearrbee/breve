//! The tab grid maps each tab with a stale thumbnail to draw it. Such a tab isn't on screen.
//! It loads nothing and marks nothing as read.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::chat::on_screen::on_screen;
use crate::chat::ChatView;
use crate::models::RoomObject;

fn settle(ms: u64) {
    let main_loop = glib::MainLoop::new(None, false);
    let quit = main_loop.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || quit.quit());
    main_loop.run();
}

fn tabs(n: usize) -> (gtk::Window, adw::TabOverview, adw::TabView, Vec<ChatView>) {
    let view = adw::TabView::new();
    let views: Vec<ChatView> = (0..n)
        .map(|_| {
            let chat = ChatView::default();
            view.append(&chat);
            chat
        })
        .collect();
    let overview = adw::TabOverview::new();
    overview.set_view(Some(&view));
    overview.set_child(Some(&view));
    let window = gtk::Window::builder()
        .child(&overview)
        .default_width(800)
        .default_height(600)
        .build();
    window.present();
    settle(300);
    (window, overview, view, views)
}

#[test]
fn selected_tab_shown_without_grid() {
    assert!(on_screen(true, false));
    assert!(!on_screen(true, true), "grid covers selected");
    assert!(!on_screen(false, false), "unselected tab");
    assert!(!on_screen(false, true), "grid-drawn tab");
}

#[test]
fn grid_tab_defers_loads_to_screen() {
    skip_without_gtk!();
    let (window, overview, view, views) = tabs(3);
    let room: RoomObject = glib::Object::builder()
        .property("display-name", "Design")
        .build();
    for chat in &views[1..] {
        chat.start_composer_loads(&room);
        assert!(chat.imp().composer.pending_loads.borrow().is_some());
    }
    for i in 0..view.n_pages() {
        view.nth_page(i).invalidate_thumbnail();
    }
    // The grid maps a stale tab for one frame. Record what the tab saw then.
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    for chat in &views[1..] {
        let seen = seen.clone();
        chat.connect_map(move |chat| seen.borrow_mut().push(chat.on_screen()));
    }

    overview.set_open(true);
    settle(600);
    assert_eq!(*seen.borrow(), [false, false], "mapped tabs off screen");
    for chat in &views[1..] {
        assert!(
            chat.imp().composer.pending_loads.borrow().is_some(),
            "grid tab parks loads"
        );
    }
    assert!(!views[0].on_screen(), "grid covers selected tab");

    view.set_selected_page(&view.nth_page(2));
    overview.set_open(false);
    settle(900);
    assert!(views[2].on_screen());
    assert!(
        views[2].imp().composer.pending_loads.borrow().is_none(),
        "visible tab loads"
    );
    assert!(
        views[1].imp().composer.pending_loads.borrow().is_some(),
        "grid tab stays parked"
    );
    window.destroy();
}
