//! Computed colors of the tool icons that a skin colors by meaning.

use gtk::prelude::*;

use super::providers::Layer;
use super::sheets::{base_css, dark_css, hc_css, skin_css};

fn load(css: &str, layer: Layer) {
    let display = gtk::gdk::Display::default().expect("a display");
    let provider = gtk::CssProvider::new();
    provider.load_from_string(css);
    gtk::style_context_add_provider_for_display(&display, &provider, layer.priority());
}

fn load_skin(name: &str) {
    load(&base_css(), Layer::Skin);
    load(&skin_css(name, false), Layer::Skin);
}

// A menu button with no popover is insensitive, so the probe adds one.
fn menu_icon(class: &str) -> gtk::gdk::RGBA {
    let menu = gtk::MenuButton::new();
    menu.set_popover(Some(&gtk::Popover::new()));
    menu.add_css_class(class);
    menu.first_child().expect("the button of the menu").color()
}

fn button_icon(class: &str) -> gtk::gdk::RGBA {
    let button = gtk::Button::new();
    button.add_css_class(class);
    button.color()
}

fn rgba(hex: &str) -> gtk::gdk::RGBA {
    gtk::gdk::RGBA::parse(hex).expect("a color")
}

fn ink() -> gtk::gdk::RGBA {
    let label = gtk::Label::new(None);
    label.add_css_class("message-sender");
    label.add_css_class("own");
    label.color()
}

#[test]
fn skin_reaches_menu_button_icon() {
    skip_without_gtk!();
    load_skin("aero");
    assert_eq!(menu_icon("action-emoji"), rgba("#c88700"));
    assert_eq!(menu_icon("action-attach"), rgba("#54698a"));
    assert_eq!(menu_icon("action-format"), rgba("#1f6fd1"));
    assert_eq!(menu_icon("action-new"), rgba("#2e9e4a"));
}

#[test]
fn breve_colors_tools_by_meaning() {
    skip_without_gtk!();
    load_skin("breve");
    let ink = ink();
    assert_eq!(button_icon("action-search"), ink);
    assert_eq!(menu_icon("action-format"), ink);
    assert_eq!(menu_icon("action-new"), rgba("#2f8a4e"));
    assert_eq!(menu_icon("action-emoji"), rgba("#c47d10"));
}

#[test]
fn high_contrast_leaves_tools_plain() {
    skip_without_gtk!();
    load_skin("breve");
    load(hc_css(true), Layer::HighContrast);
    let plain = gtk::Button::new().color();
    assert_eq!(button_icon("action-search"), plain);
    assert_eq!(menu_icon("action-new"), plain);
    assert_eq!(menu_icon("action-emoji"), plain);
}

#[test]
fn dark_sheet_lightens_tool_colors() {
    let dark = dark_css("breve", true, false);
    assert!(dark.contains("@define-color breve_icon_add #6fcf8f;"));
    assert!(dark.contains("@define-color breve_icon_emoji #f2b544;"));
}
