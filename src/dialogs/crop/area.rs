//! Crop area widget. It draws the image, a dark veil outside the frame and the handles, and takes
//! drags and arrow keys. The rules are in `domain::crop`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::gdk::prelude::GdkCairoContextExt as _;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::*;

use crate::domain::crop::{Crop, CropRect, Fit, Grip};

// How far from a corner or edge a press still grabs it, in view points.
const REACH: f64 = 20.0;
const HANDLE: f64 = 14.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct FrameInk {
    /// Opacity of the black veil outside the frame.
    pub veil: f64,
    /// Opacity of the white thirds lines.
    pub thirds: f64,
}

/// Darker veil and solid lines under high contrast.
pub(super) fn frame_ink(high_contrast: bool) -> FrameInk {
    if high_contrast {
        FrameInk {
            veil: 0.75,
            thirds: 1.0,
        }
    } else {
        FrameInk {
            veil: 0.55,
            thirds: 0.45,
        }
    }
}

// The four corners and the middle of each edge.
fn handle_points(left: f64, top: f64, right: f64, bottom: f64) -> [(f64, f64); 8] {
    let (middle_x, middle_y) = (f64::midpoint(left, right), f64::midpoint(top, bottom));
    [
        (left, top),
        (middle_x, top),
        (right, top),
        (right, middle_y),
        (right, bottom),
        (middle_x, bottom),
        (left, bottom),
        (left, middle_y),
    ]
}

type Changed = Rc<RefCell<Option<Box<dyn Fn(CropRect)>>>>;

/// State shared by the area and the dialog.
pub(super) struct Area {
    pub(super) widget: gtk::DrawingArea,
    pub(super) crop: Rc<RefCell<Crop>>,
    changed: Changed,
}

impl Area {
    /// `crop` holds the full image size; `pixbuf` is the preview to draw.
    pub(super) fn new(pixbuf: Pixbuf, crop: Crop) -> Self {
        let widget = gtk::DrawingArea::builder()
            .hexpand(true)
            .vexpand(true)
            .focusable(true)
            .content_width(320)
            .content_height(240)
            .build();
        widget.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Crop area. Use the arrow keys to move the frame, or Shift and the arrow keys to resize it.",
        ))]);
        let area = Self {
            widget,
            crop: Rc::new(RefCell::new(crop)),
            changed: Rc::default(),
        };
        area.setup_draw(pixbuf);
        area.connect_drag();
        area.connect_grip_cursor();
        area.connect_arrow_keys();
        area
    }

    pub(super) fn connect_changed(&self, notify: impl Fn(CropRect) + 'static) {
        self.changed.replace(Some(Box::new(notify)));
    }

    /// Redraws and notifies the dialog. The crop isn't borrowed while the notification runs.
    pub(super) fn refresh(&self) {
        refresh(&self.widget, &self.crop, &self.changed);
    }

    fn fit(widget: &gtk::DrawingArea, crop: &Crop) -> Fit {
        Fit::new(
            crop.width,
            crop.height,
            f64::from(widget.width()),
            f64::from(widget.height()),
        )
    }

    fn setup_draw(&self, pixbuf: Pixbuf) {
        // Image scaled to the view, rebuilt when the size changes.
        let scaled: RefCell<Option<(i32, i32, Pixbuf)>> = RefCell::default();
        let crop = self.crop.clone();
        self.widget
            .set_draw_func(move |area, cairo, width, height| {
                let crop = *crop.borrow();
                let fit = Fit::new(crop.width, crop.height, f64::from(width), f64::from(height));
                let (shown_w, shown_h) = shown_size(&crop, fit);
                let mut cache = scaled.borrow_mut();
                if cache
                    .as_ref()
                    .is_none_or(|(w, h, _)| (*w, *h) != (shown_w, shown_h))
                {
                    *cache = pixbuf
                        .scale_simple(shown_w, shown_h, gtk::gdk_pixbuf::InterpType::Bilinear)
                        .map(|small| (shown_w, shown_h, small));
                }
                if let Some((_, _, small)) = cache.as_ref() {
                    cairo.set_source_pixbuf(small, fit.offset_x, fit.offset_y);
                    crate::logging::warn_err("failed to draw picture", cairo.paint());
                }
                draw_frame(area, cairo, fit, crop.rect);
            });
    }

    fn connect_drag(&self) {
        let drag = gtk::GestureDrag::new();
        let held: Rc<Cell<Option<(Grip, CropRect)>>> = Rc::default();
        // A controller belongs to the widget and holds only a weak reference to it.
        let (crop, widget) = (self.crop.clone(), self.widget.downgrade());
        let begin_held = held.clone();
        drag.connect_drag_begin(move |_, x, y| {
            let Some(widget) = widget.upgrade() else {
                return;
            };
            let crop = *crop.borrow();
            let fit = Self::fit(&widget, &crop);
            begin_held.set(
                fit.grip_at(crop.rect, x, y, REACH)
                    .map(|grip| (grip, crop.rect)),
            );
            widget.grab_focus();
        });
        let (crop, widget, changed) = (
            self.crop.clone(),
            self.widget.downgrade(),
            self.changed.clone(),
        );
        drag.connect_drag_update(move |_, dx, dy| {
            let (Some((grip, start)), Some(widget)) = (held.get(), widget.upgrade()) else {
                return;
            };
            {
                let mut state = crop.borrow_mut();
                let fit = Self::fit(&widget, &state);
                state.drag(
                    grip,
                    start,
                    fit.to_image_distance(dx),
                    fit.to_image_distance(dy),
                );
            }
            refresh(&widget, &crop, &changed);
        });
        self.widget.add_controller(drag);
    }

    fn connect_grip_cursor(&self) {
        let motion = gtk::EventControllerMotion::new();
        let (crop, widget) = (self.crop.clone(), self.widget.downgrade());
        motion.connect_motion(move |_, x, y| {
            let Some(widget) = widget.upgrade() else {
                return;
            };
            let crop = *crop.borrow();
            let grip = Self::fit(&widget, &crop).grip_at(crop.rect, x, y, REACH);
            widget.set_cursor_from_name(grip.map(cursor_of));
        });
        self.widget.add_controller(motion);
    }

    fn connect_arrow_keys(&self) {
        let keys = gtk::EventControllerKey::new();
        let (crop, widget, changed) = (
            self.crop.clone(),
            self.widget.downgrade(),
            self.changed.clone(),
        );
        keys.connect_key_pressed(move |_, key, _, state| {
            let (Some((dx, dy)), Some(widget)) = (arrow_of(key), widget.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            {
                let mut crop = crop.borrow_mut();
                let step = i32::try_from((crop.width.min(crop.height) / 100).max(1)).unwrap_or(1);
                crop.nudge(
                    dx * step,
                    dy * step,
                    state.contains(gtk::gdk::ModifierType::SHIFT_MASK),
                );
            }
            refresh(&widget, &crop, &changed);
            glib::Propagation::Stop
        });
        self.widget.add_controller(keys);
    }
}

fn refresh(widget: &gtk::DrawingArea, crop: &Rc<RefCell<Crop>>, changed: &Changed) {
    widget.queue_draw();
    let rect = crop.borrow().rect;
    if let Some(notify) = changed.borrow().as_ref() {
        notify(rect);
    }
}

fn shown_size(crop: &Crop, fit: Fit) -> (i32, i32) {
    let side = |pixels: u32| {
        // A view side is far smaller than `i32::MAX`.
        #[expect(clippy::cast_possible_truncation)]
        let points = (f64::from(pixels) * fit.scale).round().max(1.0) as i32;
        points
    };
    (side(crop.width), side(crop.height))
}

fn arrow_of(key: gtk::gdk::Key) -> Option<(i32, i32)> {
    match key {
        gtk::gdk::Key::Left | gtk::gdk::Key::KP_Left => Some((-1, 0)),
        gtk::gdk::Key::Right | gtk::gdk::Key::KP_Right => Some((1, 0)),
        gtk::gdk::Key::Up | gtk::gdk::Key::KP_Up => Some((0, -1)),
        gtk::gdk::Key::Down | gtk::gdk::Key::KP_Down => Some((0, 1)),
        _ => None,
    }
}

fn cursor_of(grip: Grip) -> &'static str {
    match grip {
        Grip::TopLeft => "nw-resize",
        Grip::Top => "n-resize",
        Grip::TopRight => "ne-resize",
        Grip::Right => "e-resize",
        Grip::BottomRight => "se-resize",
        Grip::Bottom => "s-resize",
        Grip::BottomLeft => "sw-resize",
        Grip::Left => "w-resize",
        Grip::Body => "move",
    }
}

// The handles use the area's text color, which follows the skin, the dark style and high
// contrast.
fn draw_frame(area: &gtk::DrawingArea, cairo: &gtk::cairo::Context, fit: Fit, rect: CropRect) {
    let (left, top) = fit.to_view(f64::from(rect.x), f64::from(rect.y));
    let (right, bottom) = fit.to_view(f64::from(rect.x + rect.w), f64::from(rect.y + rect.h));
    let (width, height) = (f64::from(area.width()), f64::from(area.height()));
    let ink = frame_ink(adw::StyleManager::default().is_high_contrast());
    cairo.set_source_rgba(0.0, 0.0, 0.0, ink.veil);
    cairo.rectangle(0.0, 0.0, width, top);
    cairo.rectangle(0.0, bottom, width, height - bottom);
    cairo.rectangle(0.0, top, left, bottom - top);
    cairo.rectangle(right, top, width - right, bottom - top);
    crate::logging::warn_err("failed to draw veil", cairo.fill());
    cairo.set_source_rgba(1.0, 1.0, 1.0, ink.thirds);
    cairo.set_line_width(1.0);
    for third in [1.0, 2.0] {
        let x = left + (right - left) * third / 3.0;
        let y = top + (bottom - top) * third / 3.0;
        cairo.move_to(x, top);
        cairo.line_to(x, bottom);
        cairo.move_to(left, y);
        cairo.line_to(right, y);
    }
    crate::logging::warn_err("failed to draw thirds lines", cairo.stroke());
    // A thin light line over a wider dark one stays visible on any image.
    for (shade, line) in [(0.0, 3.0), (1.0, 1.5)] {
        cairo.set_source_rgba(shade, shade, shade, 0.9);
        cairo.set_line_width(line);
        cairo.rectangle(left, top, right - left, bottom - top);
        crate::logging::warn_err("failed to draw frame", cairo.stroke());
    }
    let text = area.color();
    cairo.set_source_rgba(
        f64::from(text.red()),
        f64::from(text.green()),
        f64::from(text.blue()),
        1.0,
    );
    for (x, y) in handle_points(left, top, right, bottom) {
        cairo.rectangle(x - HANDLE / 2.0, y - HANDLE / 2.0, HANDLE, HANDLE);
    }
    crate::logging::warn_err("failed to draw handles", cairo.fill_preserve());
    cairo.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cairo.set_line_width(1.0);
    crate::logging::warn_err("failed to draw handle outlines", cairo.stroke());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grip_has_cursor_and_direction() {
        assert_eq!(cursor_of(Grip::Body), "move");
        assert_eq!(cursor_of(Grip::BottomRight), "se-resize");
        assert_eq!(arrow_of(gtk::gdk::Key::Left), Some((-1, 0)));
        assert_eq!(arrow_of(gtk::gdk::Key::KP_Down), Some((0, 1)));
        assert_eq!(arrow_of(gtk::gdk::Key::a), None);
    }

    #[test]
    fn area_holds_no_self_reference() {
        skip_without_gtk!();
        let pixbuf =
            Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 40, 30).expect("a pixbuf");
        let area = Area::new(pixbuf, Crop::new(40, 30, crate::domain::crop::Aspect::Free));
        let weak = area.widget.downgrade();
        drop(area);
        assert!(weak.upgrade().is_none(), "crop area alive");
    }

    #[test]
    fn key_moves_rect_notifies_dialog() {
        skip_without_gtk!();
        let pixbuf =
            Pixbuf::new(gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, 400, 300).expect("a pixbuf");
        let mut crop = Crop::new(400, 300, crate::domain::crop::Aspect::Free);
        crop.rect = CropRect {
            x: 10,
            y: 10,
            w: 100,
            h: 100,
        };
        let area = Area::new(pixbuf, crop);
        let told = Rc::new(Cell::new(None));
        let sink = told.clone();
        area.connect_changed(move |rect| sink.set(Some(rect)));
        area.crop.borrow_mut().nudge(3, 0, false);
        area.refresh();
        assert_eq!(told.get().map(|rect| rect.x), Some(13));
    }

    #[test]
    fn handle_at_corners_and_edges() {
        let points = handle_points(0.0, 0.0, 100.0, 50.0);
        assert_eq!(points.len(), 8);
        for point in [
            (0.0, 0.0),
            (50.0, 0.0),
            (100.0, 25.0),
            (50.0, 50.0),
            (0.0, 25.0),
        ] {
            assert!(points.contains(&point), "no handle at {point:?}");
        }
    }

    #[test]
    fn handles_large_enough_to_grab() {
        const { assert!(HANDLE >= 14.0) };
        const { assert!(REACH >= 20.0) };
        const { assert!(REACH > HANDLE / 2.0) };
    }

    #[test]
    fn high_contrast_frame_stands_out() {
        let normal = frame_ink(false);
        let high = frame_ink(true);
        assert!(high.veil > normal.veil);
        assert!(high.thirds > normal.thirds);
        assert!((high.thirds - 1.0).abs() < f64::EPSILON);
    }
}
