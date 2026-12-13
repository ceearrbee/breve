//! On a short screen (1280x720 under `WSLg`), chat windows and popovers must fit its height.

use gtk::prelude::*;

use super::*;
use crate::chat::image_viewer::{build_viewer, ViewerActions};

// The viewer has only a transient parent, and the `window_added` hook skips it. It joins the
// application to let the hook fit its default height to the screen. The window scrolls, and an
// image of any size leaves its minimum height low.
#[test]
fn viewer_joins_app_low_height() {
    skip_without_gtk!();
    let app = crate::test_support::test_app();
    let parent = gtk::ApplicationWindow::new(&app);
    let paintable = solid_paintable(3000, 2000);
    let viewer = build_viewer(&parent, &paintable, "Picture", ViewerActions::default());

    assert_eq!(
        viewer.window.application(),
        Some(app.clone().upcast::<gtk::Application>()),
        "viewer belongs to app"
    );
    assert_eq!(
        viewer.window.transient_for().as_ref(),
        Some(parent.upcast_ref::<gtk::Window>())
    );
    let (floor, _, _, _) = viewer.window.measure(gtk::Orientation::Vertical, 900);
    assert!(floor < 600, "the viewer asks for {floor} px");
    viewer.window.destroy();
    parent.destroy();
}

fn find_view_stack(widget: &gtk::Widget) -> Option<adw::ViewStack> {
    if let Some(stack) = widget.downcast_ref::<adw::ViewStack>() {
        return Some(stack.clone());
    }
    if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
        return popover.child().and_then(|child| find_view_stack(&child));
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = find_view_stack(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

// The tallest page doesn't set the height of the others. The width is equal on every page;
// a popover that changes width on a tab switch jumps.
#[test]
fn picker_pages_own_height() {
    skip_without_gtk!();
    let (view, _commands) = view_with_command();
    let shell = view.build_expression_shell(&crate::chat::PickTarget::Send);
    let stack = find_view_stack(&shell.widget()).expect("the picker has pages");
    assert!(!stack.is_vhomogeneous());
    assert!(stack.is_hhomogeneous(), "popover width kept");
}
