//! Identity header layout puts avatar, name, actions and menu on one line. In a narrow column the
//! actions wrap under the name and the buddy list can narrow without losing one.

use gtk::prelude::*;
use gtk::subclass::prelude::*;

const SPACING: i32 = 9;

const LINE_SPACING: i32 = 4;

const WRAPS: &str = "header-actions";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    min: i32,
    nat: i32,
    height: i32,
    /// The name, which takes the line's free width.
    filler: bool,
    wraps: bool,
}

// `(x, y, width, height)` from the start edge.
type Place = (i32, i32, i32, i32);

fn line_width(parts: impl Iterator<Item = i32>) -> i32 {
    let (sum, count) = parts.fold((0, 0), |(sum, count), width| (sum + width, count + 1));
    sum + SPACING * (count - 1).max(0)
}

fn one_line_width(parts: &[Part]) -> i32 {
    line_width(parts.iter().map(|part| part.min))
}

// The wider of the line without the actions and the actions alone.
fn min_width(parts: &[Part]) -> i32 {
    let line = line_width(parts.iter().filter(|part| !part.wraps).map(|part| part.min));
    parts
        .iter()
        .filter(|part| part.wraps)
        .map(|part| part.min)
        .fold(line, i32::max)
}

fn natural_width(parts: &[Part]) -> i32 {
    line_width(parts.iter().map(|part| part.nat))
}

// An unknown `width` (`-1`) is one line.
fn wraps_at(parts: &[Part], width: i32) -> bool {
    width >= 0 && width < one_line_width(parts)
}

fn height_at(parts: &[Part], width: i32) -> i32 {
    let wrap = wraps_at(parts, width);
    let line = parts
        .iter()
        .filter(|part| !(wrap && part.wraps))
        .map(|part| part.height)
        .max()
        .unwrap_or(0);
    let under = parts
        .iter()
        .filter(|part| wrap && part.wraps)
        .map(|part| part.height)
        .max();
    under.map_or(line, |under| line + LINE_SPACING + under)
}

// Each part of the line gets its natural width while there is space, and the filler gets
// the rest. A part that wraps goes at the end of the second line.
fn place(parts: &[Part], width: i32, height: i32) -> Vec<Place> {
    let wrap = wraps_at(parts, width);
    let on_line = |part: &Part| !(wrap && part.wraps);
    let under = parts
        .iter()
        .filter(|part| !on_line(part))
        .map(|part| part.height)
        .max();
    let line_height = under.map_or(height, |under| (height - LINE_SPACING - under).max(0));
    let mut widths: Vec<i32> = parts.iter().map(|part| part.min).collect();
    let mut extra = width - line_width(parts.iter().filter(|p| on_line(p)).map(|p| p.min));
    for (index, part) in parts.iter().enumerate() {
        if on_line(part) && !part.filler {
            let give = (part.nat - part.min).min(extra).max(0);
            widths[index] += give;
            extra -= give;
        }
    }
    if let Some(filler) = parts.iter().position(|part| on_line(part) && part.filler) {
        widths[filler] += extra.max(0);
    }
    let mut places = Vec::with_capacity(parts.len());
    let mut x = 0;
    for (part, width_of) in parts.iter().zip(&widths) {
        if on_line(part) {
            places.push((x, 0, *width_of, line_height));
            x += width_of + SPACING;
        } else {
            let wide = part.nat.min(width).max(part.min);
            places.push((width - wide, line_height + LINE_SPACING, wide, part.height));
        }
    }
    places
}

fn parts_of(widget: &gtk::Widget) -> Vec<(gtk::Widget, Part)> {
    let mut parts = Vec::new();
    let mut child = widget.first_child();
    while let Some(current) = child {
        if current.should_layout() {
            let (min, nat, _, _) = current.measure(gtk::Orientation::Horizontal, -1);
            let height = current.measure(gtk::Orientation::Vertical, -1).1;
            let part = Part {
                min,
                nat,
                height,
                filler: current.compute_expand(gtk::Orientation::Horizontal),
                wraps: current.has_css_class(WRAPS),
            };
            parts.push((current.clone(), part));
        }
        child = current.next_sibling();
    }
    parts
}

mod imp {
    use super::*;

    #[derive(Default, Debug)]
    pub struct HeaderLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for HeaderLayout {
        const NAME: &'static str = "BreveHeaderLayout";
        type Type = super::HeaderLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for HeaderLayout {}

    impl LayoutManagerImpl for HeaderLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let parts: Vec<Part> = parts_of(widget).into_iter().map(|(_, part)| part).collect();
            if orientation == gtk::Orientation::Horizontal {
                (min_width(&parts), natural_width(&parts), -1, -1)
            } else {
                let height = height_at(&parts, for_size);
                (height, height, -1, -1)
            }
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let children = parts_of(widget);
            let parts: Vec<Part> = children.iter().map(|(_, part)| *part).collect();
            let rtl = widget.direction() == gtk::TextDirection::Rtl;
            for ((child, _), (x, y, w, h)) in children.iter().zip(place(&parts, width, height)) {
                let x = if rtl { width - x - w } else { x };
                child.size_allocate(&gtk::Allocation::new(x, y, w, h), -1);
            }
        }
    }

    #[derive(Default, Debug)]
    pub struct HeaderRow;

    #[glib::object_subclass]
    impl ObjectSubclass for HeaderRow {
        const NAME: &'static str = "BreveHeaderRow";
        type Type = super::HeaderRow;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<super::HeaderLayout>();
        }
    }

    impl ObjectImpl for HeaderRow {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for HeaderRow {}
}

glib::wrapper! {
    pub struct HeaderLayout(ObjectSubclass<imp::HeaderLayout>)
        @extends gtk::LayoutManager;
}

glib::wrapper! {
    pub struct HeaderRow(ObjectSubclass<imp::HeaderRow>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

#[cfg(test)]
impl HeaderRow {
    pub(crate) fn one_line_width(&self) -> i32 {
        let parts: Vec<Part> = parts_of(self.upcast_ref())
            .into_iter()
            .map(|(_, part)| part)
            .collect();
        one_line_width(&parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AVATAR: Part = Part {
        min: 64,
        nat: 64,
        height: 64,
        filler: false,
        wraps: false,
    };
    const NAME: Part = Part {
        min: 40,
        nat: 120,
        height: 50,
        filler: true,
        wraps: false,
    };
    const ACTIONS: Part = Part {
        min: 178,
        nat: 178,
        height: 34,
        filler: false,
        wraps: true,
    };
    const MENU: Part = Part {
        min: 34,
        nat: 34,
        height: 34,
        filler: false,
        wraps: false,
    };
    const PARTS: [Part; 4] = [AVATAR, NAME, ACTIONS, MENU];

    #[test]
    fn min_width_is_wider_line() {
        assert_eq!(min_width(&PARTS), 178);
        assert_eq!(one_line_width(&PARTS), 64 + 40 + 178 + 34 + 3 * SPACING);
        assert!(min_width(&PARTS) < one_line_width(&PARTS));
    }

    #[test]
    fn wide_header_is_one_line() {
        let places = place(&PARTS, 600, 64);
        assert_eq!(places[0], (0, 0, 64, 64));
        assert_eq!(places[2].1, 0, "actions left the line");
        assert_eq!(places[3], (600 - 34, 0, 34, 64));
        assert_eq!(places[1].2, 600 - 64 - 178 - 34 - 3 * SPACING);
        assert_eq!(height_at(&PARTS, 600), 64);
    }

    #[test]
    fn actions_wrap_below_one_line() {
        let one_line = one_line_width(&PARTS);
        assert!(!wraps_at(&PARTS, one_line));
        assert!(wraps_at(&PARTS, one_line - 1));
        assert!(!wraps_at(&PARTS, -1));
    }

    #[test]
    fn narrow_header_wraps_actions() {
        let height = height_at(&PARTS, 250);
        assert_eq!(height, 64 + LINE_SPACING + 34);
        let places = place(&PARTS, 250, height);
        assert_eq!(places[2], (250 - 178, 64 + LINE_SPACING, 178, 34));
        assert_eq!(places[3], (250 - 34, 0, 34, 64), "menu stays on line");
        for (part, (_, _, width, _)) in PARTS.iter().zip(&places) {
            assert!(*width >= part.min, "{part:?} got {width}");
        }
    }

    #[test]
    fn widget_measures_by_rule() {
        skip_without_gtk!();
        let row: HeaderRow = glib::Object::new();
        let sized = |width: i32| {
            let child = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            child.set_size_request(width, 30);
            child.set_parent(&row);
            child
        };
        sized(60);
        sized(40).set_hexpand(true);
        sized(170).add_css_class(WRAPS);
        let (min, nat, _, _) = row.measure(gtk::Orientation::Horizontal, -1);
        assert_eq!(min, 170);
        assert_eq!(nat, 60 + 40 + 170 + 2 * SPACING);
        assert_eq!(row.measure(gtk::Orientation::Vertical, nat).0, 30);
        assert_eq!(
            row.measure(gtk::Orientation::Vertical, 200).0,
            30 + LINE_SPACING + 30
        );
    }
}
