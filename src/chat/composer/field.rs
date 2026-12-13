//! Layout of the bin around the composer field. It grows to `MAX_LINES` lines, then scrolls. A key
//! press scrolls the old page before growth, so growth must end that scroll, then show the cursor.

use gtk::{prelude::*, subclass::prelude::*};

/// Lines the field grows to, with the text inset. A px cap shows fewer lines at larger zoom.
pub(in crate::chat) const MAX_LINES: i32 = 10;

/// `MAX_LINES` lines of `line` px, capped at half of `window`. `window` is 0 before layout.
pub(in crate::chat) fn height_cap(line: i32, window: i32) -> i32 {
    let lines = line.max(1).saturating_mul(MAX_LINES);
    if window > 0 {
        lines.min(window / 2)
    } else {
        lines
    }
}

/// Smallest scroll from `top` that shows the cursor `(start, end)` in a page of `page` px, or
/// `None` if it's already visible. All values are px from the top of the text.
pub(in crate::chat) fn page_top(top: f64, page: f64, cursor: (f64, f64)) -> Option<f64> {
    let (start, end) = cursor;
    if start < top {
        Some(start)
    } else if end > top + page {
        Some((end - page).min(start))
    } else {
        None
    }
}

// `GtkTextView` keeps the page it targeted while the scroll animates. Setting the current value
// ends that animation.
fn end_scroll(scroller: &gtk::ScrolledWindow) {
    let adjustment = scroller.vadjustment();
    adjustment.set_value(adjustment.value());
}

fn show_cursor(scroller: &gtk::ScrolledWindow) {
    let Some(view) = scroller.child().and_downcast::<gtk::TextView>() else {
        return;
    };
    let adjustment = scroller.vadjustment();
    let buffer = view.buffer();
    let insert = buffer.iter_at_mark(&buffer.get_insert());
    let (y, height) = match display_line(&view, &insert) {
        (y, 0) => {
            let rect = view.iter_location(&insert);
            (y, rect.height())
        }
        line => line,
    };
    let margin = f64::from(view.top_margin());
    let span = (f64::from(y), f64::from(y + height));
    if let Some(top) = page_top(adjustment.value() - margin, adjustment.page_size(), span) {
        adjustment.set_value(top + margin);
    }
}

// Top and height in px of the display line at `iter`. The height is 0 until GTK lays it out.
// The cursor rectangle is taller under a CSS line-height, and `line_yrange` spans wrapped lines.
fn display_line(view: &gtk::TextView, iter: &gtk::TextIter) -> (i32, i32) {
    let (paragraph_y, paragraph_height) = view.line_yrange(iter);
    let mut paragraph = *iter;
    paragraph.set_line_offset(0);
    let mut start = *iter;
    if !view.starts_display_line(&start) {
        view.backward_display_line_start(&mut start);
    }
    let base = view.iter_location(&paragraph).y();
    let top = paragraph_y + view.iter_location(&start).y() - base;
    let mut next = start;
    let bottom = if view.forward_display_line(&mut next) && next.line() == start.line() {
        paragraph_y + view.iter_location(&next).y() - base
    } else {
        paragraph_y + paragraph_height
    };
    (top, (bottom - top).max(0))
}

fn line_height(child: &gtk::Widget) -> i32 {
    let text = child
        .downcast_ref::<gtk::ScrolledWindow>()
        .and_then(gtk::ScrolledWindow::child)
        .and_downcast::<gtk::TextView>();
    if let Some(text) = text {
        let (_, height) = display_line(&text, &text.buffer().start_iter());
        if height > 0 {
            return height;
        }
    }
    child.create_pango_layout(Some("Ag")).pixel_size().1
}

/// Caps the natural height of `bin`'s child. The scroller under it has minimum height 0 and
/// takes the capped height and scrolls.
pub(in crate::chat) fn install(bin: &adw::Bin) {
    bin.set_layout_manager(Some(glib::Object::new::<FieldLayout>()));
}

pub(in crate::chat) fn connect_reflowed(bin: &adw::Bin, reflowed: impl Fn() + 'static) {
    if let Some(layout) = bin.layout_manager().and_downcast::<FieldLayout>() {
        layout.connect_local("reflowed", false, move |_| {
            reflowed();
            None
        });
    }
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct FieldLayout {
        height: std::cell::Cell<i32>,
        width: std::cell::Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FieldLayout {
        const NAME: &'static str = "ComposerFieldLayout";
        type Type = super::FieldLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for FieldLayout {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
                std::sync::OnceLock::new();
            SIGNALS.get_or_init(|| vec![glib::subclass::Signal::builder("reflowed").build()])
        }
    }

    impl LayoutManagerImpl for FieldLayout {
        fn request_mode(&self, bin: &gtk::Widget) -> gtk::SizeRequestMode {
            bin.first_child()
                .map_or(gtk::SizeRequestMode::ConstantSize, |child| {
                    child.request_mode()
                })
        }

        fn measure(
            &self,
            bin: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let Some(child) = bin.first_child() else {
                return (0, 0, -1, -1);
            };
            let (min, natural, min_base, natural_base) = child.measure(orientation, for_size);
            if orientation == gtk::Orientation::Horizontal {
                return (min, natural, min_base, natural_base);
            }
            let line = line_height(&child);
            let window = bin.root().map_or(0, |root| root.height());
            let cap = height_cap(line, window).max(min);
            (min, natural.min(cap), min_base, natural_base)
        }

        fn allocate(&self, bin: &gtk::Widget, width: i32, height: i32, baseline: i32) {
            let Some(child) = bin.first_child() else {
                return;
            };
            let resized = self.height.replace(height) != height;
            let rewrapped = self.width.replace(width) != width;
            let scroller = child
                .downcast_ref::<gtk::ScrolledWindow>()
                .filter(|_| resized);
            if let Some(scroller) = scroller {
                end_scroll(scroller);
            }
            child.allocate(width, height, baseline, None);
            if let Some(scroller) = scroller {
                show_cursor(scroller);
            }
            if resized || rewrapped {
                self.obj().emit_by_name::<()>("reflowed", &[]);
            }
        }
    }
}

glib::wrapper! {
    pub struct FieldLayout(ObjectSubclass<imp::FieldLayout>)
        @extends gtk::LayoutManager;
}
