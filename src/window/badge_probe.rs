//! Probe that draws the unread count of Show Buddy List on a bar.

use adw::prelude::*;

use super::screenshots::{let_the_pane_fill, prepare};
use crate::appearance::figures::shoot;

// Run with `GSETTINGS_SCHEMA_DIR=_build/data BREVE_FIGURE_DIR=<folder> cargo nextest run
// --all-features --run-ignored only -E 'test(badge_probe)'`.
#[test]
#[ignore = "draws PNG files of the unread counts"]
fn badge_probe() {
    skip_without_gtk!();
    let directory =
        std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| "target/figures/badges".to_owned());
    std::fs::create_dir_all(&directory).expect("the folder of the figures");
    prepare();
    let bar = adw::HeaderBar::new();
    for count in [7, 140] {
        let (content, badge) = crate::shell::count_badge::counted_icon("sidebar-show-symbolic");
        let button = gtk::Button::builder().child(&content).build();
        crate::shell::count_badge::show(&badge, &button, count);
        bar.pack_start(&button);
    }
    let small = adw::ApplicationWindow::builder()
        .default_width(320)
        .default_height(80)
        .content(&adw::ToolbarView::new())
        .build();
    small
        .content()
        .and_downcast::<adw::ToolbarView>()
        .expect("the toolbar view")
        .add_top_bar(&bar);
    small.present();
    let_the_pane_fill();
    shoot(small.upcast_ref(), &format!("{directory}/buddy-list.png"));
    small.destroy();
}
