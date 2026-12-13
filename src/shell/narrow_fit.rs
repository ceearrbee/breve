//! Tests that every window fits the 360 px minimum width of an adaptive GNOME app. Tabs are tested
//! in the chat tests.

use adw::prelude::*;

const NARROW_WIDTH: i32 = 360;

// Lets the window reach its given size. A compositor configure takes more than one main-loop turn.
fn settle() {
    let main_loop = glib::MainLoop::new(None, false);
    let quit = main_loop.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || quit.quit());
    main_loop.run();
}

// Deepest widgets under `root` whose minimum width exceeds [`NARROW_WIDTH`], described by type,
// CSS classes and shown text.
fn too_wide(root: &gtk::Widget) -> Vec<String> {
    let min = |widget: &gtk::Widget| widget.measure(gtk::Orientation::Horizontal, -1).0;
    let mut found = Vec::new();
    let mut child = root.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        if current.is_visible() && min(&current) > NARROW_WIDTH {
            found.extend(too_wide(&current));
        }
    }
    if found.is_empty() && min(root) > NARROW_WIDTH {
        let words = root
            .downcast_ref::<gtk::Label>()
            .map(|label| format!(" \"{}\"", label.text()))
            .unwrap_or_default();
        let mut near = root.clone();
        let id = loop {
            if let Some(id) = near.buildable_id() {
                break id.to_string();
            }
            match near.parent() {
                Some(parent) => near = parent,
                None => break String::from("?"),
            }
        };
        let mut parts = Vec::new();
        let mut part = root.first_child();
        while let Some(current) = part {
            part = current.next_sibling();
            let text = first_text(&current).unwrap_or_default();
            parts.push(format!(
                "{}={} \"{text}\"",
                current.type_().name(),
                min(&current)
            ));
        }
        found.push(format!(
            "{} {:?}{words} asks {}px, under #{id}, holding {parts:?}",
            root.type_().name(),
            root.css_classes(),
            min(root)
        ));
    }
    found
}

fn first_text(widget: &gtk::Widget) -> Option<String> {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        return Some(label.text().to_string());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        if let Some(text) = first_text(&current) {
            return Some(text);
        }
    }
    None
}

// Returns the larger of the window's width and its content's minimum. A window with
// breakpoints clips its content and its own width alone doesn't show whether it fits.
fn width_at_narrow_size(window: &gtk::Window) -> i32 {
    window.set_default_size(NARROW_WIDTH, 720);
    window.present();
    settle();
    // Under load, the first frame can arrive after the settle.
    crate::test_support::pump_until(|| window.width() > 0);
    let width = crate::test_support::settled(|| window.width());
    let content = window
        .downcast_ref::<adw::Window>()
        .and_then(adw::Window::content)
        .or_else(|| {
            window
                .downcast_ref::<adw::ApplicationWindow>()
                .and_then(adw::ApplicationWindow::content)
        })
        .or_else(|| window.child());
    let asks = content.as_ref().map_or(0, |content| {
        content.measure(gtk::Orientation::Horizontal, -1).0
    });
    if asks > NARROW_WIDTH {
        if let Some(content) = &content {
            eprintln!(
                "{}: {:#?}",
                window.title().unwrap_or_default(),
                too_wide(content)
            );
        }
    }
    window.destroy();
    assert!(width > 0, "laid out");
    width.max(asks)
}

#[test]
fn every_settings_window_fits_narrow() {
    skip_without_gtk!();
    let windows: Vec<(&str, gtk::Window)> = vec![
        (
            "Settings",
            crate::preferences::Preferences::default().upcast(),
        ),
        (
            "Room Settings",
            crate::room_settings::RoomSettingsWindow::default().upcast(),
        ),
        (
            "the sidebar shell",
            crate::dialogs::sidebar_window::build("Shell")
                .window
                .upcast(),
        ),
    ];
    let wide: Vec<String> = windows
        .into_iter()
        .map(|(name, window)| (name, width_at_narrow_size(&window)))
        .filter(|(_, width)| *width > NARROW_WIDTH)
        .map(|(name, width)| format!("{name} lays out {width}px wide"))
        .collect();
    assert!(wide.is_empty(), "too wide: {wide:#?}");
}

// Presents `dialog` over a [`NARROW_WIDTH`] window and returns the width it needs: its own width,
// or the least its content asks for.
fn dialog_width_at_narrow_size(dialog: &adw::Dialog) -> i32 {
    let host = adw::Window::new();
    host.set_default_size(NARROW_WIDTH, 720);
    host.present();
    settle();
    dialog.present(Some(&host));
    settle();
    let width = dialog.width();
    let asks = dialog.child().map_or(0, |content| {
        content.measure(gtk::Orientation::Horizontal, -1).0
    });
    dialog.force_close();
    host.destroy();
    width.max(asks)
}

// Sets a text scale for one test step and restores 1.0 on drop. A failing test then doesn't leak
// its scale into the next test in the process.
struct Scale;

impl Scale {
    fn set(scale: f64) -> Self {
        crate::appearance::apply_text_scale(scale);
        Self
    }
}

impl Drop for Scale {
    fn drop(&mut self) {
        crate::appearance::apply_text_scale(1.0);
    }
}

#[test]
fn scale_guard_restores_text_scale() {
    skip_without_gtk!();
    {
        let _scale = Scale::set(2.0);
        assert!(crate::appearance::interface_scale() > 1.5);
    }
    assert!((crate::appearance::interface_scale() - 1.0).abs() < 1e-9);
}

// A dialog over a narrow window is a full-width sheet. Its content must fit at normal text size
// and at twice that size.
#[test]
fn every_dialog_fits_narrow_window() {
    skip_without_gtk!();
    let mut wide = Vec::new();
    for scale in [1.0, 2.0] {
        let _scale = Scale::set(scale);
        let dialogs: Vec<(&str, adw::Dialog)> = vec![(
            "Verification",
            crate::dialogs::verification::VerificationDialog::default().upcast(),
        )];
        for (name, dialog) in dialogs {
            let width = dialog_width_at_narrow_size(&dialog);
            if width > NARROW_WIDTH {
                wide.push(format!("{name} at {scale}x lays out {width}px wide"));
            }
        }
    }
    assert!(wide.is_empty(), "too wide: {wide:#?}");
}

#[test]
fn about_fits_narrow_window() {
    skip_without_gtk!();
    let parent = gtk::Window::new();
    let about = crate::dialogs::about::window(&parent);
    let width = width_at_narrow_size(about.upcast_ref());
    parent.destroy();
    assert!(width <= NARROW_WIDTH, "About {width}px wide");
}

// Large text widens a label that doesn't wrap.
#[test]
fn windows_fit_narrow_double_text() {
    skip_without_gtk!();
    let mut wide = Vec::new();
    for scale in [1.5, 2.0] {
        let _scale = Scale::set(scale);
        let app = crate::test_support::test_app();
        let main = crate::window::MatrixClientWindow::new(&app);
        main.show_session(0);
        let parent = gtk::Window::new();
        let windows: Vec<(&str, gtk::Window)> = vec![
            ("the main window", main.upcast()),
            (
                "Settings",
                crate::preferences::Preferences::default().upcast(),
            ),
            (
                "Room Settings",
                crate::room_settings::RoomSettingsWindow::default().upcast(),
            ),
            ("About", crate::dialogs::about::window(&parent).upcast()),
        ];
        for (name, window) in windows {
            let width = width_at_narrow_size(&window);
            if width > NARROW_WIDTH {
                wide.push(format!("{name} at {scale}x lays out {width}px wide"));
            }
        }
        parent.destroy();
    }
    assert!(wide.is_empty(), "too wide: {wide:#?}");
}

// The buddy list is the whole window when no conversation is open. Its status line must not set
// the list's minimum width.
#[test]
fn buddy_list_fits_narrow_status() {
    use adw::subclass::prelude::*;

    skip_without_gtk!();
    let mut wide = Vec::new();
    for scale in [1.0, 1.5, 2.0] {
        let _scale = Scale::set(scale);
        let app = crate::test_support::test_app();
        let main = crate::window::MatrixClientWindow::new(&app);
        main.show_session(0);
        let roster = main.roster_view();
        roster.imp().status_box.set_visible(true);
        let (least, _, _, _) = roster.measure(gtk::Orientation::Horizontal, -1);
        if least > NARROW_WIDTH {
            wide.push(format!("at {scale}x the buddy list asks {least}px"));
        }
    }
    assert!(wide.is_empty(), "too wide: {wide:#?}");
}

#[test]
fn panes_fit_narrow_double_text() {
    skip_without_gtk!();
    let mut wide = Vec::new();
    crate::home::figures::load_style();
    for scale in [1.0, 1.5, 2.0] {
        let _scale = Scale::set(scale);
        let panes: Vec<(&str, gtk::Widget)> = vec![
            ("a conversation", crate::chat::ChatView::default().upcast()),
            ("Home", crate::home::HomeView::default().upcast()),
            ("a room tab", crate::room_tab::RoomTab::default().upcast()),
        ];
        for (name, pane) in panes {
            let window = gtk::Window::new();
            window.set_child(Some(&pane));
            let (least, _, _, _) = pane.measure(gtk::Orientation::Horizontal, -1);
            if least > NARROW_WIDTH {
                wide.push(format!(
                    "{name} at {scale}x asks {least}px: {:?}",
                    too_wide(&pane)
                ));
            }
            window.destroy();
        }
    }
    assert!(wide.is_empty(), "too wide: {wide:#?}");
}

#[test]
fn room_tab_panel_fits_narrow() {
    use adw::subclass::prelude::*;

    skip_without_gtk!();
    let mut wide = Vec::new();
    for scale in [1.0, 2.0] {
        let _scale = Scale::set(scale);
        let tab = crate::room_tab::RoomTab::default();
        tab.setup_side_overlay();
        tab.imp().side_split.set_show_sidebar(true);
        let (least, _, _, _) = tab.measure(gtk::Orientation::Horizontal, -1);
        if least > NARROW_WIDTH {
            wide.push(format!(
                "at {scale}x it asks {least}px: {:?}",
                too_wide(tab.upcast_ref())
            ));
        }
    }
    assert!(wide.is_empty(), "too wide: {wide:#?}");
}
