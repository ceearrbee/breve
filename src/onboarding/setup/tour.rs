//! The Tour step of Welcome Setup: full-window screenshot with spotlight cutout and numbered pins.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use adw::prelude::*;
use serde::Deserialize;

use super::ui::on_style_change;
use crate::onboarding::eligibility::CoachStep;
use crate::support::widgets::SetClass;

const TOUR_WIDTH: f64 = 1200.0;
const TOUR_HEIGHT: f64 = 760.0;
const PIN_SIZE: i32 = 26;

const PARTS: [(&str, CoachStep); 6] = [
    ("identity", CoachStep::IdentityHeader),
    ("icon_strip", CoachStep::IconStrip),
    ("buddy_list", CoachStep::BuddyList),
    ("conversation", CoachStep::PanelsButton),
    ("composer", CoachStep::Composer),
    ("main_menu", CoachStep::MainMenu),
];

const HIT_ORDER: [usize; 6] = [5, 0, 1, 2, 4, 3];

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
struct Region {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

struct PartCopy {
    title: String,
    body: String,
    region: Region,
}

fn parse_regions(raw: &str) -> Result<BTreeMap<String, Region>, serde_json::Error> {
    serde_json::from_str(raw)
}

#[expect(clippy::expect_used, reason = "build invariant")]
fn load_regions() -> BTreeMap<String, Region> {
    let data = gtk::gio::resources_lookup_data(
        "/io/github/ceearrbee/Breve/pictures/tour-regions.json",
        gtk::gio::ResourceLookupFlags::NONE,
    )
    .expect("tour-regions.json is in gresource");
    let text = std::str::from_utf8(&data).expect("tour-regions.json is utf-8");
    parse_regions(text).expect("tour-regions.json parses")
}

// Maps an image of size (`img_w`, `img_h`) fitted with `ContentFit::Contain` into (`w`, `h`).
fn contain_rect(
    container_w: f64,
    container_h: f64,
    img_w: f64,
    img_h: f64,
) -> (f64, f64, f64, f64) {
    if container_w <= 0.0 || container_h <= 0.0 || img_w <= 0.0 || img_h <= 0.0 {
        return (0.0, 0.0, container_w.max(0.0), container_h.max(0.0));
    }
    let scale = (container_w / img_w).min(container_h / img_h);
    let drawn_w = img_w * scale;
    let drawn_h = img_h * scale;
    let offset_x = (container_w - drawn_w) / 2.0;
    let offset_y = (container_h - drawn_h) / 2.0;
    (offset_x, offset_y, drawn_w, drawn_h)
}

fn hit_test(regions: &[Region], norm_x: f64, norm_y: f64) -> Option<usize> {
    if !(0.0..=1.0).contains(&norm_x) || !(0.0..=1.0).contains(&norm_y) {
        return None;
    }
    for index in HIT_ORDER {
        if let Some(r) = regions.get(index) {
            if norm_x >= r.x && norm_x <= r.x + r.w && norm_y >= r.y && norm_y <= r.y + r.h {
                return Some(index);
            }
        }
    }
    None
}

fn tour_parts() -> Vec<PartCopy> {
    let regions = load_regions();
    let coach = crate::onboarding::catalog::coach_copy();
    PARTS
        .iter()
        .map(|(key, step)| {
            let entry = coach.iter().find(|c| c.step == *step);
            let mut title = entry.map_or_else(String::new, |c| c.title.clone());
            let mut body = entry.map_or_else(String::new, |c| c.body.clone());
            if *key == "conversation" {
                title = gettextrs::gettext("Conversation");
                body = gettextrs::gettext(
                    "Open conversations appear here with their header bar, timeline, and side panel button.",
                );
            }
            let region = regions.get(*key).copied().unwrap_or(Region {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            });
            PartCopy {
                title,
                body,
                region,
            }
        })
        .collect()
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let radius = radius.min(width / 2.0).min(height / 2.0);
    let quarter = std::f64::consts::FRAC_PI_2;
    cr.new_sub_path();
    cr.arc(x + width - radius, y + radius, radius, -quarter, 0.0);
    cr.arc(
        x + width - radius,
        y + height - radius,
        radius,
        0.0,
        quarter,
    );
    cr.arc(
        x + radius,
        y + height - radius,
        radius,
        quarter,
        std::f64::consts::PI,
    );
    cr.arc(
        x + radius,
        y + radius,
        radius,
        std::f64::consts::PI,
        3.0 * quarter,
    );
    cr.close_path();
}

fn tour_image_resource(dark: bool) -> &'static str {
    if dark {
        "/io/github/ceearrbee/Breve/pictures/dark/tour-window.png"
    } else {
        "/io/github/ceearrbee/Breve/pictures/tour-window.png"
    }
}

fn build_scrim(parts: &Rc<Vec<PartCopy>>, active: &Rc<Cell<usize>>) -> gtk::DrawingArea {
    let scrim = gtk::DrawingArea::builder()
        .can_target(false)
        .hexpand(true)
        .vexpand(true)
        .css_classes(["tour-spotlight"])
        .build();
    scrim.set_draw_func(glib::clone!(
        #[strong]
        parts,
        #[strong]
        active,
        move |area, cr, width, height| {
            let (ox, oy, dw, dh) =
                contain_rect(f64::from(width), f64::from(height), TOUR_WIDTH, TOUR_HEIGHT);
            let Some(part) = parts.get(active.get()) else {
                return;
            };
            let rx = ox + part.region.x * dw;
            let ry = oy + part.region.y * dh;
            let rw = part.region.w * dw;
            let rh = part.region.h * dh;

            cr.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
            cr.rectangle(ox, oy, dw, dh);
            rounded_rect(cr, rx, ry, rw, rh, 6.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.44);
            let _ = cr.fill();

            let ink = area.color();
            cr.set_source_rgba(
                f64::from(ink.red()),
                f64::from(ink.green()),
                f64::from(ink.blue()),
                0.95,
            );
            cr.set_line_width(2.0);
            rounded_rect(cr, rx, ry, rw, rh, 6.0);
            let _ = cr.stroke();
        }
    ));
    scrim
}

struct TourControls {
    scrim: glib::WeakRef<gtk::DrawingArea>,
    pins: Vec<glib::WeakRef<gtk::Button>>,
    part_title: glib::WeakRef<gtk::Label>,
    counter: glib::WeakRef<gtk::Label>,
    caption: glib::WeakRef<gtk::Label>,
    previous: glib::WeakRef<gtk::Button>,
    next: glib::WeakRef<gtk::Button>,
}

fn build_overlay(
    parts: &Rc<Vec<PartCopy>>,
    active: &Rc<Cell<usize>>,
) -> (gtk::Overlay, gtk::DrawingArea, Rc<Vec<gtk::Button>>) {
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .height_request(290)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["layout-picture"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let sync_pic = weak!(picture, move || {
        picture.set_resource(Some(tour_image_resource(
            adw::StyleManager::default().is_dark(),
        )));
    });
    sync_pic();
    on_style_change(&picture, sync_pic);

    let overlay = gtk::Overlay::builder().child(&picture).build();
    let scrim = build_scrim(parts, active);
    overlay.add_overlay(&scrim);

    let pins: Rc<Vec<gtk::Button>> = Rc::new(
        parts
            .iter()
            .enumerate()
            .map(|(index, part)| {
                let pin = gtk::Button::builder()
                    .label((index + 1).to_string())
                    .css_classes(["tour-pin"])
                    .build();
                pin.set_widget_name(&format!("tour-pin-{index}"));
                pin.update_property(&[gtk::accessible::Property::Label(&format!(
                    "{}: {}",
                    index + 1,
                    part.title
                ))]);
                overlay.add_overlay(&pin);
                pin
            })
            .collect(),
    );

    overlay.connect_get_child_position(glib::clone!(
        #[strong]
        parts,
        move |overlay, child| {
            let index: usize = child
                .widget_name()
                .strip_prefix("tour-pin-")?
                .parse()
                .ok()?;
            let part = parts.get(index)?;
            let w = f64::from(overlay.width());
            let h = f64::from(overlay.height());
            let (ox, oy, dw, dh) = contain_rect(w, h, TOUR_WIDTH, TOUR_HEIGHT);
            let cx = ox + (part.region.x + part.region.w / 2.0) * dw;
            let cy = oy + (part.region.y + part.region.h / 2.0) * dh;
            #[expect(clippy::cast_possible_truncation)]
            let x = (cx - f64::from(PIN_SIZE) / 2.0).clamp(0.0, (w - f64::from(PIN_SIZE)).max(0.0))
                as i32;
            #[expect(clippy::cast_possible_truncation)]
            let y = (cy - f64::from(PIN_SIZE) / 2.0).clamp(0.0, (h - f64::from(PIN_SIZE)).max(0.0))
                as i32;
            Some(gtk::gdk::Rectangle::new(x, y, PIN_SIZE, PIN_SIZE))
        }
    ));

    (overlay, scrim, pins)
}

fn build_caption_card() -> (
    gtk::Box,
    gtk::Label,
    gtk::Label,
    gtk::Label,
    gtk::Button,
    gtk::Button,
) {
    let part_title = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["heading"])
        .hexpand(true)
        .build();
    let counter = gtk::Label::builder()
        .css_classes(["caption", "dim-label", "numeric"])
        .build();
    let caption = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .lines(2)
        .build();
    let previous = gtk::Button::builder()
        .icon_name("go-previous-symbolic")
        .css_classes(["circular"])
        .build();
    crate::support::widgets::name_control(&previous, &gettextrs::gettext("Previous"));
    let next = gtk::Button::builder()
        .icon_name("go-next-symbolic")
        .css_classes(["circular"])
        .build();
    crate::support::widgets::name_control(&next, &gettextrs::gettext("Next"));

    let title_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    title_row.append(&part_title);
    title_row.append(&counter);

    let text_col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    text_col.set_hexpand(true);
    text_col.append(&title_row);
    text_col.append(&caption);

    let card_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    card_row.set_valign(gtk::Align::Center);
    card_row.append(&previous);
    card_row.append(&text_col);
    card_row.append(&next);

    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["card", "tour-caption-card"])
        .build();
    card.append(&card_row);
    (card, part_title, counter, caption, previous, next)
}

fn apply_selection(parts: &[PartCopy], active: &Cell<usize>, ui: &TourControls, index: usize) {
    let clamped = index.min(parts.len().saturating_sub(1));
    active.set(clamped);
    for (i, pin_ref) in ui.pins.iter().enumerate() {
        if let Some(pin) = pin_ref.upgrade() {
            pin.set_class("active", i == clamped);
        }
    }
    if let Some(part) = parts.get(clamped) {
        if let Some(part_title) = ui.part_title.upgrade() {
            part_title.set_label(&part.title);
        }
        if let Some(caption) = ui.caption.upgrade() {
            caption.set_label(&part.body);
        }
        if let Some(counter) = ui.counter.upgrade() {
            counter.set_label(&crate::support::i18n::fill(
                &gettextrs::gettext("{current} of {total}"),
                &[
                    ("{current}", &(clamped + 1).to_string()),
                    ("{total}", &parts.len().to_string()),
                ],
            ));
        }
    }
    if let Some(previous) = ui.previous.upgrade() {
        previous.set_sensitive(clamped > 0);
    }
    if let Some(next) = ui.next.upgrade() {
        next.set_sensitive(clamped + 1 < parts.len());
    }
    if let Some(scrim) = ui.scrim.upgrade() {
        scrim.queue_draw();
    }
}

pub(super) fn tour_page() -> gtk::Widget {
    let parts = Rc::new(tour_parts());
    let active = Rc::new(Cell::new(0_usize));
    let (overlay, scrim, pins) = build_overlay(&parts, &active);
    let (card_box, part_title, counter, caption, previous, next) = build_caption_card();

    let controls = Rc::new(TourControls {
        scrim: scrim.downgrade(),
        pins: pins
            .iter()
            .map(glib::object::ObjectExt::downgrade)
            .collect(),
        part_title: part_title.downgrade(),
        counter: counter.downgrade(),
        caption: caption.downgrade(),
        previous: previous.downgrade(),
        next: next.downgrade(),
    });

    let select: Rc<dyn Fn(usize)> = Rc::new(glib::clone!(
        #[strong]
        parts,
        #[strong]
        active,
        #[strong]
        controls,
        move |index: usize| apply_selection(&parts, &active, &controls, index)
    ));

    for (index, pin) in pins.iter().enumerate() {
        let select = select.clone();
        pin.connect_clicked(move |_| select(index));
    }

    let click = gtk::GestureClick::new();
    let regions: Vec<Region> = parts.iter().map(|p| p.region).collect();
    click.connect_pressed(glib::clone!(
        #[weak]
        overlay,
        #[strong]
        select,
        move |_, _, x, y| {
            let (ox, oy, dw, dh) = contain_rect(
                f64::from(overlay.width()),
                f64::from(overlay.height()),
                TOUR_WIDTH,
                TOUR_HEIGHT,
            );
            if dw > 0.0 && dh > 0.0 {
                if let Some(index) = hit_test(&regions, (x - ox) / dw, (y - oy) / dh) {
                    select(index);
                }
            }
        }
    ));
    overlay.add_controller(click);

    previous.connect_clicked(glib::clone!(
        #[strong]
        active,
        #[strong]
        select,
        move |_| select(active.get().saturating_sub(1))
    ));
    next.connect_clicked(glib::clone!(
        #[strong]
        active,
        #[strong]
        select,
        move |_| select(active.get() + 1)
    ));

    select(0);

    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(20)
        .margin_end(20)
        .valign(gtk::Align::Center)
        .build();
    page.append(&overlay);
    page.append(&card_box);

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        active,
        #[strong]
        select,
        move |_, key, _, _| match key {
            gtk::gdk::Key::Left => {
                select(active.get().saturating_sub(1));
                glib::Propagation::Stop
            }
            gtk::gdk::Key::Right => {
                select(active.get() + 1);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    ));
    page.add_controller(keys);
    page.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tour_part_has_card() {
        let copy = crate::onboarding::catalog::coach_copy();
        for (_, step) in PARTS {
            assert!(copy.iter().any(|copy| copy.step == step), "{step:?}");
        }
    }

    #[test]
    fn tour_assets_in_bundle() {
        let bundle = include_str!("../../breve.gresource.xml");
        assert!(bundle.contains("pictures/tour-window.png"));
        assert!(bundle.contains("pictures/dark/tour-window.png"));
        assert!(bundle.contains("pictures/tour-regions.json"));
    }

    #[test]
    fn contain_rect_centers_letterboxed_image() {
        let (ox, oy, dw, dh) = contain_rect(800.0, 400.0, 1200.0, 760.0);
        assert!((dh - 400.0).abs() < 0.01);
        assert!((oy - 0.0).abs() < 0.01);
        assert!((dw - 400.0 * (1200.0 / 760.0)).abs() < 0.01);
        assert!(ox > 80.0);
    }

    #[test]
    fn hit_test_prefers_menu_region() {
        let regions = parse_regions(include_str!("../../pictures/tour-regions.json")).unwrap();
        let ordered: Vec<Region> = PARTS
            .iter()
            .map(|(k, _)| *regions.get(*k).unwrap())
            .collect();
        let menu = ordered[5];
        assert_eq!(
            hit_test(&ordered, menu.x + menu.w / 2.0, menu.y + menu.h / 2.0),
            Some(5)
        );
        let comp = ordered[4];
        assert_eq!(
            hit_test(&ordered, comp.x + comp.w / 2.0, comp.y + comp.h / 2.0),
            Some(4)
        );
        assert_eq!(hit_test(&ordered, -0.1, 0.5), None);
    }

    #[test]
    fn parse_regions_loads_all_six() {
        let raw = include_str!("../../pictures/tour-regions.json");
        let map = parse_regions(raw).expect("valid json");
        for (key, _) in PARTS {
            assert!(map.contains_key(key), "missing {key}");
        }
    }

    #[gtk::test]
    fn tour_page_frees_widgets() {
        skip_without_gtk!();
        let page = tour_page();
        let overlay = page.first_child().expect("overlay");
        let weak_page = page.downgrade();
        let weak_overlay = overlay.downgrade();
        drop(overlay);
        drop(page);
        assert!(weak_page.upgrade().is_none(), "tour page leaked");
        assert!(weak_overlay.upgrade().is_none(), "tour overlay leaked");
    }
}
