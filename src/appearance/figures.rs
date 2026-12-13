//! Draws a skin off screen through the real provider ladder, in light and dark, plain and tinted.
//! Ignored by default so gate runs write no files. `BREVE_FIGURE_DIR` sets the output folder.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::models::RoomObject;
use crate::settings::{MessageStyle, StoredChoice as _};

// Tints each surface toward the accent, like the `ChromaLeon` extension. It sits on the user
// layer, above the application. A skin with its own palette must not show it.
const TINTED_LIGHT: &str = "\
@define-color accent_bg_color #fd0c08;
@define-color window_bg_color mix(#fafafb, @accent_bg_color, 0.12);
@define-color view_bg_color mix(#ffffff, @accent_bg_color, 0.12);
@define-color headerbar_bg_color mix(#ffffff, @accent_bg_color, 0.12);
@define-color popover_bg_color mix(#ffffff, @accent_bg_color, 0.12);
@define-color dialog_bg_color mix(#fafafb, @accent_bg_color, 0.12);
@define-color card_bg_color mix(#ffffff, @accent_bg_color, 0.06);
@define-color sidebar_bg_color mix(#ebebed, @accent_bg_color, 0.12);
";

const TINTED_DARK: &str = "\
@define-color accent_bg_color #fd0c08;
@define-color window_bg_color mix(#222226, @accent_bg_color, 0.12);
@define-color view_bg_color mix(#1d1d20, @accent_bg_color, 0.12);
@define-color headerbar_bg_color mix(#2e2e32, @accent_bg_color, 0.12);
@define-color popover_bg_color mix(#36363a, @accent_bg_color, 0.12);
@define-color dialog_bg_color mix(#36363a, @accent_bg_color, 0.12);
@define-color card_bg_color mix(#ffffff, @accent_bg_color, 0.08);
@define-color sidebar_bg_color mix(#2e2e32, @accent_bg_color, 0.12);
";

pub(crate) fn settle() {
    let context = glib::MainContext::default();
    for _ in 0..300 {
        while context.pending() {
            context.iteration(false);
        }
    }
}

pub(crate) fn shoot(window: &gtk::Window, path: &str) {
    let Some(node) = frame_of(window) else {
        eprintln!("{path}: skipped, the compositor gave the window no frame");
        return;
    };
    let renderer = gtk::gsk::CairoRenderer::new();
    renderer.realize(None).expect("an off-screen renderer");
    renderer
        .render_texture(&node, None)
        .save_to_png(path)
        .expect("the figure is written");
    renderer.unrealize();
}

pub(crate) fn frame_of(window: &gtk::Window) -> Option<gtk::gsk::RenderNode> {
    // The window opens on the desktop, so it ignores the pointer to keep any control from hovering.
    window.set_can_target(false);
    window.present();
    // A window drawn before its first allocation draws nothing.
    let context = glib::MainContext::default();
    let mut spins = 0;
    while window.width() == 0 && spins < 5_000 {
        context.iteration(true);
        spins += 1;
    }
    // An unmapped window draws nothing, and a compositor sends no frames to a window it thinks
    // is covered. Retry a few frames, then give up rather than lose the rest.
    let paintable = gtk::WidgetPaintable::new(Some(window));
    for _ in 0..50 {
        settle();
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(
            &snapshot,
            f64::from(window.width()),
            f64::from(window.height()),
        );
        if let Some(node) = snapshot.to_node() {
            return Some(node);
        }
    }
    None
}

pub(crate) fn main_window() -> crate::window::MatrixClientWindow {
    figure_window(false)
}

// With `docked`, two rooms dock beside the list. An off-screen window gets no frame after a
// layout change, so the rooms dock before it is shown.
fn figure_window(docked: bool) -> crate::window::MatrixClientWindow {
    let app = adw::Application::builder()
        .application_id("io.github.ceearrbee.BreveFigures")
        .build();
    let window = crate::window::MatrixClientWindow::new(&app);
    window.show_session(0);
    window.set_default_size(1200, 720);
    let model = window
        .roster_view()
        .imp()
        .roster
        .get()
        .expect("roster")
        .clone();
    for (index, name) in ["Apple", "GNOME Design", "Rust Lounge", "Matrix HQ"]
        .iter()
        .enumerate()
    {
        let room: RoomObject = glib::Object::new();
        room.set_room_id(format!("!r{index}:example.org"));
        room.set_display_name(*name);
        room.set_unread_count(u32::try_from(index).unwrap_or(0) * 3);
        room.set_has_unread(index > 0);
        room.set_last_message("It did. Every control wears it now.");
        model.insert_synthetic(&room);
    }
    window.ensure_tab_view();
    if docked {
        dock_rooms(&window);
    }
    window.present();
    settle();
    window
}

fn dock_rooms(window: &crate::window::MatrixClientWindow) {
    for (id, name) in [
        ("!d0:example.org", "Rust Lounge"),
        ("!d1:example.org", "Apple"),
    ] {
        let room: RoomObject = glib::Object::builder()
            .property("room-id", id)
            .property("display-name", name)
            .build();
        window.open_room_embedded(&room, crate::chat_window::Raise::Now);
    }
}

fn chat_pane(style: MessageStyle) -> gtk::Box {
    // Rows take the style from the settings and ignore their list.
    crate::settings::set_message_style(style);
    // A skin's conversation rules apply only under the room class that a room tab has, on an
    // ancestor of the list.
    let tab = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // A bare window draws no background, and a translucent tray on it appears white in the file.
    tab.add_css_class("view");
    if let Some(class) = super::room_skin_class(&crate::settings::skin()) {
        tab.add_css_class(&class);
    }
    tab.append(&room_header());
    tab.append(&info_line());
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.set_vexpand(true);
    tab.append(&list);
    list.add_css_class("message-list");
    if let Some(class) = crate::chat::list_class(style) {
        list.add_css_class(class);
    }
    for (sender, body, own, mention) in [
        (
            "Priya Shah",
            "Did the new build fix the scrolling?",
            false,
            false,
        ),
        (
            "You",
            "It did. The timeline keeps its place now.",
            true,
            false,
        ),
        ("Sam Okafor", "Nice. Same here.", false, false),
        (
            "Priya Shah",
            "@you can you check the upload too?",
            false,
            true,
        ),
    ] {
        let row = crate::shell::samples::message_row(sender, body, own, mention);
        list.append(&row);
    }
    tab.append(&crate::shell::samples::composer());
    tab
}

// Stand-in for the real bar in `chat_window/header.rs`, which needs a live room tab.
fn room_header() -> adw::HeaderBar {
    let header = adw::HeaderBar::new();
    header.add_css_class("room-header");
    header.set_show_start_title_buttons(false);
    header.set_show_end_title_buttons(false);
    let strip = crate::shell::samples::tab_strip(&["Book Club", "Priya Shah"], 1);
    strip.add_css_class("inline");
    strip.set_hexpand(true);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.append(&strip);
    for (icon, class) in [
        ("system-search-symbolic", "action-search"),
        ("sidebar-show-right-symbolic", "action-panel"),
        ("view-more-symbolic", "room-menu"),
    ] {
        let button = gtk::Button::from_icon_name(icon);
        button.add_css_class(class);
        row.append(&button);
    }
    header.set_title_widget(Some(&row));
    header
}

fn info_line() -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    line.add_css_class("room-info");
    let size = super::avatar_sizes(crate::settings::avatar_size_choice()).header;
    let avatar = adw::Avatar::new(size, Some("Priya Shah"), true);
    avatar.set_custom_image(Some(&round_picture()));
    line.append(&avatar);
    let topic = gtk::Label::new(Some("Slides for Monday"));
    topic.add_css_class("dimmed");
    topic.add_css_class("caption");
    topic.set_hexpand(true);
    topic.set_xalign(0.0);
    line.append(&topic);
    let pins = gtk::Button::with_label("2");
    pins.add_css_class("flat");
    pins.add_css_class("call-pill");
    pins.add_css_class("pin-chip");
    line.append(&pins);
    line
}

// Dark disc with transparent corners, like many room logos, to test how a frame fits it.
fn round_picture() -> gtk::gdk::MemoryTexture {
    const SIDE: u16 = 64;
    let mut pixels = Vec::with_capacity(usize::from(SIDE) * usize::from(SIDE) * 4);
    let centre = f64::from(SIDE - 1) / 2.0;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let inside = (f64::from(x) - centre).hypot(f64::from(y) - centre) < 30.0;
            pixels.extend_from_slice(if inside {
                &[20, 20, 24, 255]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    gtk::gdk::MemoryTexture::new(
        i32::from(SIDE),
        i32::from(SIDE),
        gtk::gdk::MemoryFormat::R8g8b8a8,
        &glib::Bytes::from_owned(pixels),
        usize::from(SIDE) * 4,
    )
}

fn controls() -> gtk::Box {
    let strip = gtk::Box::new(gtk::Orientation::Vertical, 12);
    // A bare window draws no background and light text on it is invisible.
    strip.add_css_class("view");
    strip.set_margin_start(16);
    strip.set_margin_end(16);
    strip.set_margin_top(16);
    strip.set_margin_bottom(16);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    for (label, class, state) in [
        ("Button", "", None),
        ("Hover", "", Some(gtk::StateFlags::PRELIGHT)),
        ("Pressed", "", Some(gtk::StateFlags::ACTIVE)),
        ("Suggested", "suggested-action", None),
        ("Destructive", "destructive-action", None),
        ("Flat", "flat", None),
        ("Flat hover", "flat", Some(gtk::StateFlags::PRELIGHT)),
    ] {
        let button = gtk::Button::with_label(label);
        if !class.is_empty() {
            button.add_css_class(class);
        }
        if let Some(state) = state {
            button.set_state_flags(state, false);
        }
        buttons.append(&button);
    }
    let toggle = gtk::ToggleButton::with_label("Toggled");
    toggle.set_active(true);
    buttons.append(&toggle);
    strip.append(&buttons);

    let fields = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let entry = gtk::Entry::new();
    entry.set_text("An entry");
    fields.append(&entry);
    fields.append(&gtk::SpinButton::with_range(0.0, 10.0, 1.0));
    let check = gtk::CheckButton::with_label("Check");
    check.set_active(true);
    fields.append(&check);
    fields.append(&gtk::CheckButton::with_label("Off"));
    let radio = gtk::CheckButton::with_label("Radio");
    radio.set_active(true);
    fields.append(&radio);
    let other = gtk::CheckButton::with_label("Other");
    other.set_group(Some(&radio));
    fields.append(&other);
    for active in [true, false] {
        let switch = gtk::Switch::new();
        switch.set_active(active);
        switch.set_valign(gtk::Align::Center);
        fields.append(&switch);
    }
    strip.append(&fields);

    let bars = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    scale.set_value(60.0);
    scale.set_size_request(200, -1);
    bars.append(&scale);
    let progress = gtk::ProgressBar::new();
    progress.set_fraction(0.6);
    progress.set_valign(gtk::Align::Center);
    progress.set_size_request(200, -1);
    bars.append(&progress);
    strip.append(&bars);

    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    let row = adw::ActionRow::builder()
        .title("A boxed row")
        .subtitle("with a switch")
        .activatable(true)
        .build();
    let switch = gtk::Switch::new();
    switch.set_active(true);
    switch.set_valign(gtk::Align::Center);
    row.add_suffix(&switch);
    list.append(&row);
    list.append(&adw::ActionRow::builder().title("Another row").build());
    strip.append(&list);
    strip
}

// Run: BREVE_FIGURE_SKIN=aero cargo nextest run --run-ignored ignored-only \
//   -E 'test(render_skin_figures)'
#[test]
#[ignore = "writes PNG files; run it to look at a skin"]
fn render_skin_figures() {
    skip_without_gtk!();
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
    let skin = std::env::var("BREVE_FIGURE_SKIN").unwrap_or_else(|_| "aero".to_owned());
    let display = gtk::gdk::Display::default().expect("a display");
    gtk::IconTheme::for_display(&display).add_resource_path("/io/github/ceearrbee/Breve/icons");
    crate::support::fonts::register_bundled();
    crate::home::figures::load_style();
    crate::settings::SKIN.set(&skin);
    crate::settings::MOTION_ENABLED.set(false);
    crate::appearance::apply_room_looks();
    let manager = adw::StyleManager::default();
    for (mode, scheme) in [
        ("light", adw::ColorScheme::ForceLight),
        ("dark", adw::ColorScheme::ForceDark),
    ] {
        manager.set_color_scheme(scheme);
        for desktop in ["plain", "tinted"] {
            let tint = gtk::CssProvider::new();
            if desktop == "tinted" {
                tint.load_from_string(if mode == "dark" {
                    TINTED_DARK
                } else {
                    TINTED_LIGHT
                });
                gtk::style_context_add_provider_for_display(
                    &display,
                    &tint,
                    gtk::STYLE_PROVIDER_PRIORITY_USER,
                );
            }
            crate::appearance::apply();
            settle();
            let stem = format!("{directory}/{skin}-{mode}-{desktop}");

            let window = main_window();
            shoot(window.upcast_ref(), &format!("{stem}-window.png"));
            window.destroy();

            let window = figure_window(true);
            shoot(window.upcast_ref(), &format!("{stem}-docked.png"));
            window.destroy();

            let prefs = crate::preferences::Preferences::default();
            prefs.set_default_size(1000, 760);
            prefs.show_page("appearance");
            shoot(prefs.upcast_ref(), &format!("{stem}-settings.png"));
            prefs.destroy();

            for style in [MessageStyle::Rows, MessageStyle::Bubbles] {
                crate::home::figures::render(
                    &chat_pane(style),
                    760,
                    520,
                    &format!("{stem}-chat-{}.png", style.as_str()),
                );
            }
            crate::home::figures::render(&controls(), 900, 330, &format!("{stem}-controls.png"));
            gtk::style_context_remove_provider_for_display(&display, &tint);
        }
    }
}
