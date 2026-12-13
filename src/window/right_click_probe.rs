//! Probe of a right click on a buddy-list row, sent as a real X event by xdotool. It prints
//! whether the row's menu opened.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::screenshots::{let_the_pane_fill, prepare, sample_room, window_with, Pane, SIZE};
use crate::appearance::figures::settle;
use crate::roster::row::RoomRow;

fn rows(widget: &gtk::Widget, out: &mut Vec<RoomRow>) {
    if let Some(row) = widget.downcast_ref::<RoomRow>() {
        if row.is_mapped() {
            out.push(row.clone());
        }
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        rows(&next, out);
        child = next.next_sibling();
    }
}

fn run_xdotool(args: &[String]) {
    let args = args.to_vec();
    let handle = std::thread::spawn(move || {
        std::process::Command::new("xdotool")
            .args(&args)
            .output()
            .expect("xdotool")
    });
    while !handle.is_finished() {
        crate::test_support::pump();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let out = handle.join().expect("thread");
    eprintln!(
        "xdotool {:?}: {} {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    for _ in 0..40 {
        crate::test_support::pump();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

// Run under xvfb with `--run-ignored only --no-capture -E 'test(right_click_probe)'`.
#[test]
#[ignore = "needs xdotool and an X server"]
fn right_click_probe() {
    skip_without_gtk!();
    prepare();
    let (_server, room) = sample_room();
    let window = window_with(&Pane::Rooms(std::slice::from_ref(&room)), None, SIZE);
    let_the_pane_fill();
    window.set_can_target(true);
    window.set_title(Some("rightclickprobe"));
    settle();
    let mut found = Vec::new();
    rows(window.upcast_ref(), &mut found);
    eprintln!("mapped rows: {}", found.len());
    assert!(found.len() >= 2, "needs two mapped rows");
    let target = found[1]
        .imp()
        .bound_room
        .borrow()
        .clone()
        .expect("bound")
        .room_id();
    let ids: std::collections::HashSet<String> = [target.clone()].into();
    window
        .roster_view()
        .set_open_state(&ids, &std::collections::HashSet::default(), Some(&target));
    settle();
    found.clear();
    rows(window.upcast_ref(), &mut found);
    for r in &found {
        eprintln!("row classes: {:?}", r.css_classes());
    }
    let row = found
        .iter()
        .find(|r| r.has_css_class("room-current"))
        .or(found.first())
        .expect("a mapped row")
        .clone();
    let bounds = row.compute_bounds(&window).expect("bounds");
    let (x, y) = (
        bounds.x() + bounds.width() / 2.0,
        bounds.y() + bounds.height() / 2.0,
    );
    eprintln!("row at {x},{y} size {}x{}", bounds.width(), bounds.height());
    let picked = window.pick(f64::from(x), f64::from(y), gtk::PickFlags::DEFAULT);
    let mut chain = Vec::new();
    let mut w = picked;
    while let Some(widget) = w {
        chain.push(widget.type_().name().to_owned());
        w = widget.parent();
    }
    eprintln!("pick chain: {}", chain.join(" < "));
    let id = std::process::Command::new("xdotool")
        .args(["search", "--name", "rightclickprobe"])
        .output()
        .expect("xdotool search");
    let id = String::from_utf8_lossy(&id.stdout)
        .lines()
        .next()
        .expect("window id")
        .to_owned();
    run_xdotool(&[
        "mousemove".into(),
        "--window".into(),
        id.clone(),
        format!("{x:.0}"),
        format!("{y:.0}"),
    ]);
    run_xdotool(&["click".into(), "3".into()]);
    let menu = row.imp().context_menu.upgrade();
    eprintln!(
        "right click: menu={} visible={}",
        menu.is_some(),
        menu.as_ref()
            .is_some_and(gtk::prelude::WidgetExt::is_visible)
    );
    let bound = row.imp().bound_room.borrow().clone().expect("bound");
    let now = super::screenshots::minutes_ago(0);
    bound.set_last_ts(now);
    bound.set_recency(now);
    bound.set_unread_count(0);
    bound.set_has_unread(false);
    settle();
    eprintln!(
        "after an update of the room: menu={} visible={}",
        row.imp().context_menu.upgrade().is_some(),
        menu.as_ref()
            .is_some_and(gtk::prelude::WidgetExt::is_visible)
    );
    if let Some(menu) = menu {
        menu.popdown();
    }
    run_xdotool(&["click".into(), "2".into()]);
    eprintln!(
        "after middle click, windows: {}",
        gtk::Window::list_toplevels().len()
    );
    window.destroy();
}
