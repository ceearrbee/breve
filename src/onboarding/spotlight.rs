//! Spotlight: a dim layer over the window with a hole around the control a coach mark describes.
//! The layer ignores pointer events. Its dim color is the CSS `color` of `.onboarding-spotlight`.

use std::cell::RefCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::graphene;

use crate::window::MatrixClientWindow;

const PAD: f32 = 6.0;

// How often the layer rereads its control's position. A tick callback would keep the frame clock
// and the compositor busy on every frame.
const FOLLOW_PERIOD: std::time::Duration = std::time::Duration::from_millis(150);

const NAME: &str = "onboarding-spotlight";

#[expect(clippy::cast_precision_loss, reason = "widget sizes fit in f32")]
fn size_of(widget: &impl IsA<gtk::Widget>) -> (f32, f32) {
    (widget.width() as f32, widget.height() as f32)
}

pub(crate) type Rect = (f32, f32, f32, f32);

// Hole for a control at `bounds`, grown by `pad` and clamped to `size`, or `None` if outside it.
fn hole_rect(bounds: Rect, pad: f32, size: (f32, f32)) -> Option<Rect> {
    let (x, y, width, height) = bounds;
    let left = (x - pad).max(0.0);
    let top = (y - pad).max(0.0);
    let right = (x + width + pad).min(size.0);
    let bottom = (y + height + pad).min(size.1);
    (right > left && bottom > top && width > 0.0 && height > 0.0).then_some((
        left,
        top,
        right - left,
        bottom - top,
    ))
}

/// The four dim strips around `hole` in a layer of `size`. Empty strips are left out.
pub(crate) fn strips(hole: Rect, size: (f32, f32)) -> Vec<Rect> {
    let (x, y, w, h) = hole;
    let (width, height) = size;
    [
        (0.0, 0.0, width, y),
        (0.0, y + h, width, height - y - h),
        (0.0, y, x, h),
        (x + w, y, width - x - w, h),
    ]
    .into_iter()
    .filter(|strip| strip.2 > 0.0 && strip.3 > 0.0)
    .collect()
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct Spotlight {
        pub(super) target: glib::WeakRef<gtk::Widget>,
        /// The hole drawn in the last frame. A frame with the same hole isn't redrawn.
        pub(super) hole: RefCell<Option<Rect>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Spotlight {
        const NAME: &'static str = "BreveSpotlight";
        type Type = super::Spotlight;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("spotlight");
            klass.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Spotlight {}

    impl WidgetImpl for Spotlight {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = size_of(&*widget);
            let color = widget.color();
            let whole = graphene::Rect::new(0.0, 0.0, width, height);
            let Some((x, y, w, h)) = *self.hole.borrow() else {
                snapshot.append_color(&color, &whole);
                return;
            };
            // Plain color strips look the same in every renderer. With GL, an outset shadow with a
            // huge spread tears, and with Cairo, a mask node draws no hole.
            for strip in strips((x, y, w, h), (width, height)) {
                snapshot.append_color(
                    &color,
                    &graphene::Rect::new(strip.0, strip.1, strip.2, strip.3),
                );
            }
        }
    }
}

glib::wrapper! {
    pub struct Spotlight(ObjectSubclass<imp::Spotlight>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Spotlight {
    fn new(target: &gtk::Widget) -> Self {
        let layer: Self = glib::Object::new();
        layer.set_widget_name(NAME);
        layer.add_css_class("onboarding-spotlight");
        layer.set_can_target(false);
        layer.set_can_focus(false);
        layer.set_hexpand(true);
        layer.set_vexpand(true);
        layer.imp().target.set(Some(target));
        layer
    }

    // Follows the control while the layer shows, as it can move. Redraws only if the hole moves.
    // The timer stops with the layer and while its window is hidden, and the next map restarts it.
    fn keep_following(&self) {
        self.follow_target();
        let weak = self.downgrade();
        glib::timeout_add_local(FOLLOW_PERIOD, move || {
            let Some(layer) = weak.upgrade().filter(still_shown) else {
                return glib::ControlFlow::Break;
            };
            if !layer.is_mapped() {
                layer.follow_on_next_map();
                return glib::ControlFlow::Break;
            }
            layer.follow_target();
            glib::ControlFlow::Continue
        });
    }

    fn follow_on_next_map(&self) {
        let handler = std::rc::Rc::new(std::cell::Cell::new(None));
        let held = std::rc::Rc::clone(&handler);
        handler.set(Some(self.connect_map(move |layer| {
            if let Some(id) = held.take() {
                layer.disconnect(id);
            }
            if still_shown(layer) {
                layer.keep_following();
            }
        })));
    }

    fn follow_target(&self) {
        let hole = self.imp().target.upgrade().and_then(|target| {
            let bounds = target.compute_bounds(self)?;
            hole_rect(
                (bounds.x(), bounds.y(), bounds.width(), bounds.height()),
                PAD,
                size_of(self),
            )
        });
        if self.imp().hole.replace(hole) != hole {
            self.queue_draw();
        }
    }
}

fn still_shown(layer: &Spotlight) -> bool {
    layer.parent().is_some()
}

fn find(overlay: &gtk::Overlay) -> Option<Spotlight> {
    let mut child = overlay.first_child();
    while let Some(current) = child {
        if let Ok(layer) = current.clone().downcast::<Spotlight>() {
            return Some(layer);
        }
        child = current.next_sibling();
    }
    None
}

/// Dims `window` and leaves a hole around `target`. A second call moves the hole.
pub(crate) fn show(window: &MatrixClientWindow, target: &gtk::Widget) {
    let overlay = window.onboarding_overlay();
    hide_in(&overlay);
    let layer = Spotlight::new(target);
    overlay.add_overlay(&layer);
    layer.keep_following();
}

#[cfg(test)]
pub(crate) fn is_shown(window: &MatrixClientWindow) -> bool {
    find(&window.onboarding_overlay()).is_some()
}

pub(crate) fn hide(window: &MatrixClientWindow) {
    hide_in(&window.onboarding_overlay());
}

fn hide_in(overlay: &gtk::Overlay) {
    while let Some(layer) = find(overlay) {
        overlay.remove_overlay(&layer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hole_grows_by_pad() {
        assert_eq!(
            hole_rect((100.0, 50.0, 40.0, 20.0), 6.0, (800.0, 600.0)),
            Some((94.0, 44.0, 52.0, 32.0))
        );
    }

    #[test]
    fn hole_stops_at_window_edge() {
        assert_eq!(
            hole_rect((2.0, 0.0, 40.0, 20.0), 6.0, (800.0, 600.0)),
            Some((0.0, 0.0, 48.0, 26.0))
        );
        assert_eq!(
            hole_rect((780.0, 590.0, 40.0, 20.0), 6.0, (800.0, 600.0)),
            Some((774.0, 584.0, 26.0, 16.0))
        );
    }

    #[test]
    fn off_window_control_no_hole() {
        assert_eq!(
            hole_rect((900.0, 50.0, 40.0, 20.0), 6.0, (800.0, 600.0)),
            None
        );
        assert_eq!(
            hole_rect((10.0, -80.0, 40.0, 20.0), 6.0, (800.0, 600.0)),
            None
        );
    }

    #[test]
    fn strips_cover_all_but_hole() {
        let strips = strips((100.0, 50.0, 40.0, 20.0), (800.0, 600.0));
        assert_eq!(strips.len(), 4);
        let area: f32 = strips.iter().map(|strip| strip.2 * strip.3).sum();
        assert!((area - (800.0 * 600.0 - 40.0 * 20.0)).abs() < 0.01);
        for strip in &strips {
            let overlaps = strip.0 < 140.0
                && strip.0 + strip.2 > 100.0
                && strip.1 < 70.0
                && strip.1 + strip.3 > 50.0;
            assert!(!overlaps, "{strip:?} covers the hole");
        }
    }

    #[test]
    fn corner_hole_skips_empty_strips() {
        assert_eq!(strips((0.0, 0.0, 40.0, 20.0), (800.0, 600.0)).len(), 2);
    }

    #[test]
    fn zero_size_control_no_hole() {
        assert_eq!(
            hole_rect((10.0, 10.0, 0.0, 20.0), 6.0, (800.0, 600.0)),
            None
        );
    }

    #[gtk::test]
    fn show_and_hide_one_layer() {
        skip_without_gtk!();
        let overlay = gtk::Overlay::new();
        let target = gtk::Button::with_label("x");
        overlay.set_child(Some(&target));
        for _ in 0..2 {
            hide_in(&overlay);
            let layer = Spotlight::new(target.upcast_ref());
            overlay.add_overlay(&layer);
        }
        hide_in(&overlay);
        assert!(find(&overlay).is_none());
        let layer = Spotlight::new(target.upcast_ref());
        assert!(!still_shown(&layer), "detached layer stops");
        overlay.add_overlay(&layer);
        assert!(still_shown(&layer));
        hide_in(&overlay);
        assert!(!still_shown(&layer));
        assert!(!layer.can_target(), "hole stays clickable");
    }

    #[test]
    #[ignore = "writes a PNG file; run it to see the spotlight"]
    fn render_onboarding_spotlight() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        let window = crate::appearance::figures::main_window();
        let target = window
            .roster_view()
            .onboarding_target(crate::onboarding::eligibility::CoachStep::NewConversation)
            .expect("the compose button is on screen");
        // Off screen, no frame clock ticks and no timer runs, which stalls the fade and the follow.
        // Stop the fade, and place the hole after the first layout.
        let still = gtk::CssProvider::new();
        still.load_from_string(".onboarding-spotlight, .onboarding-spot { animation: none; }");
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&window),
            &still,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
        show(&window, &target);
        // The first shot lays the layer out. Only then does it have a size to place the hole in.
        let path = format!("{directory}/spotlight.png");
        crate::appearance::figures::shoot(window.upcast_ref(), &path);
        if let Some(layer) = find(&window.onboarding_overlay()) {
            layer.follow_target();
        }
        crate::appearance::figures::shoot(
            window.upcast_ref(),
            &format!("{directory}/spotlight.png"),
        );
    }
}
