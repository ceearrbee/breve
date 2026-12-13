//! Composer row layout. The field moves above the buttons when the row is too narrow for it
//! (such as the side panel at a large size).

use gtk::prelude::*;
use gtk::subclass::prelude::*;

const SPACING: i32 = 2;

const LINE_SPACING: i32 = 2;

// Below this many characters the field stacks over the buttons.
const LEAST_CHARS: i32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    min: i32,
    nat: i32,
    // True for the field, which takes the free width of the line.
    field: bool,
}

// `(x, y, width, height)` from the start edge.
type Place = (i32, i32, i32, i32);

fn line_width(widths: impl Iterator<Item = i32>) -> i32 {
    let (sum, count) = widths.fold((0, 0), |(sum, count), width| (sum + width, count + 1));
    sum + SPACING * (count - 1).max(0)
}

fn tools_on_line(parts: &[Part]) -> i32 {
    parts
        .iter()
        .filter(|part| !part.field)
        .map(|part| part.nat + SPACING)
        .sum()
}

// True when the field would get less than `least` px on one line, so the row stacks.
// Unknown width (`-1`) counts as one line.
fn stacks_at(parts: &[Part], width: i32, least: i32) -> bool {
    width >= 0 && parts.iter().any(|part| part.field) && width - tools_on_line(parts) < least
}

fn min_width(parts: &[Part]) -> i32 {
    let tools = line_width(parts.iter().filter(|p| !p.field).map(|p| p.min));
    parts
        .iter()
        .filter(|part| part.field)
        .map(|part| part.min)
        .fold(tools, i32::max)
}

fn natural_width(parts: &[Part]) -> i32 {
    line_width(parts.iter().map(|part| part.nat))
}

fn widths_at(parts: &[Part], width: i32, stacked: bool) -> impl Iterator<Item = i32> + '_ {
    let field = if stacked {
        width
    } else {
        width - tools_on_line(parts)
    };
    parts.iter().map(move |part| {
        if part.field {
            field.max(part.min)
        } else {
            part.nat
        }
    })
}

fn height_of(parts: &[Part], heights: &[(i32, i32)], stacked: bool) -> (i32, i32) {
    let tallest = |field: bool| {
        parts
            .iter()
            .zip(heights)
            .filter(|(part, _)| !stacked || part.field == field)
            .fold((0, 0), |(min, nat), (_, height)| {
                (min.max(height.0), nat.max(height.1))
            })
    };
    if !stacked {
        return tallest(false);
    }
    let (field, tools) = (tallest(true), tallest(false));
    (
        field.0 + LINE_SPACING + tools.0,
        field.1 + LINE_SPACING + tools.1,
    )
}

// On one line each child gets the full height. Stacked, the buttons get a line `tools` high
// under the field. Parts before the field sit at the start and the rest at the end.
fn place(parts: &[Part], width: i32, height: i32, tools: Option<i32>) -> Vec<Place> {
    let widths: Vec<i32> = widths_at(parts, width, tools.is_some()).collect();
    let Some(tools) = tools else {
        let mut x = 0;
        return widths
            .iter()
            .map(|wide| {
                let place = (x, 0, *wide, height);
                x += wide + SPACING;
                place
            })
            .collect();
    };
    let field_height = (height - LINE_SPACING - tools).max(0);
    let y = field_height + LINE_SPACING;
    let split = parts
        .iter()
        .position(|part| part.field)
        .unwrap_or(parts.len());
    let mut x = 0;
    let mut places = Vec::with_capacity(parts.len());
    for (index, wide) in widths.iter().enumerate() {
        if index == split {
            places.push((0, 0, width, field_height));
            x = width - line_width(widths[index + 1..].iter().copied());
        } else {
            places.push((x, y, *wide, tools));
            x += wide + SPACING;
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
            let field = current.compute_expand(gtk::Orientation::Horizontal);
            parts.push((current.clone(), Part { min, nat, field }));
        }
        child = current.next_sibling();
    }
    parts
}

// `LEAST_CHARS` characters in `widget`'s font, so the minimum follows the room zoom.
fn least_width(widget: &gtk::Widget) -> i32 {
    let metrics = widget.pango_context().metrics(None, None);
    metrics.approximate_char_width() * LEAST_CHARS / gtk::pango::SCALE
}

mod imp {
    use super::*;

    #[derive(Default, Debug)]
    pub struct ComposerRowLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for ComposerRowLayout {
        const NAME: &'static str = "ComposerRowLayout";
        type Type = super::ComposerRowLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for ComposerRowLayout {}

    impl LayoutManagerImpl for ComposerRowLayout {
        fn request_mode(&self, _widget: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            widget: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let children = parts_of(widget);
            let parts: Vec<Part> = children.iter().map(|(_, part)| *part).collect();
            if orientation == gtk::Orientation::Horizontal {
                return (min_width(&parts), natural_width(&parts), -1, -1);
            }
            let stacked = stacks_at(&parts, for_size, least_width(widget));
            let heights: Vec<(i32, i32)> = children
                .iter()
                .zip(widths_at(&parts, for_size, stacked))
                .map(|((child, _), wide)| {
                    let wide = if for_size < 0 { -1 } else { wide };
                    let (min, nat, _, _) = child.measure(gtk::Orientation::Vertical, wide);
                    (min, nat)
                })
                .collect();
            let (min, nat) = height_of(&parts, &heights, stacked);
            (min, nat, -1, -1)
        }

        fn allocate(&self, widget: &gtk::Widget, width: i32, height: i32, _baseline: i32) {
            let children = parts_of(widget);
            let parts: Vec<Part> = children.iter().map(|(_, part)| *part).collect();
            let tools = stacks_at(&parts, width, least_width(widget)).then(|| {
                children
                    .iter()
                    .filter(|(_, part)| !part.field)
                    .map(|(child, part)| child.measure(gtk::Orientation::Vertical, part.nat).1)
                    .max()
                    .unwrap_or(0)
            });
            let rtl = widget.direction() == gtk::TextDirection::Rtl;
            for ((child, _), (x, y, w, h)) in
                children.iter().zip(place(&parts, width, height, tools))
            {
                let x = if rtl { width - x - w } else { x };
                child.size_allocate(&gtk::Allocation::new(x, y, w, h), -1);
            }
        }
    }

    #[derive(Default, Debug)]
    pub struct ComposerRow;

    #[glib::object_subclass]
    impl ObjectSubclass for ComposerRow {
        const NAME: &'static str = "ComposerRow";
        type Type = super::ComposerRow;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<super::ComposerRowLayout>();
            klass.set_css_name("box");
            klass.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for ComposerRow {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for ComposerRow {}
}

glib::wrapper! {
    pub struct ComposerRowLayout(ObjectSubclass<imp::ComposerRowLayout>)
        @extends gtk::LayoutManager;
}

glib::wrapper! {
    /// Children are laid out by [`ComposerRowLayout`].
    pub struct ComposerRow(ObjectSubclass<imp::ComposerRow>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUTTON: Part = Part {
        min: 35,
        nat: 35,
        field: false,
    };
    const FIELD: Part = Part {
        min: 20,
        nat: 400,
        field: true,
    };
    // Attach, field, emoji, format, voice, send.
    const ROW: [Part; 6] = [BUTTON, FIELD, BUTTON, BUTTON, BUTTON, BUTTON];

    const TOOLS: i32 = 5 * 35 + 5 * SPACING;

    #[test]
    fn tool_buttons_width_plus_gap() {
        assert_eq!(tools_on_line(&ROW), TOOLS);
        assert_eq!(natural_width(&ROW), 400 + TOOLS);
        assert_eq!(min_width(&ROW), 5 * 35 + 4 * SPACING);
    }

    #[test]
    fn field_stacks_below_minimum() {
        assert!(!stacks_at(&ROW, TOOLS + 160, 160));
        assert!(stacks_at(&ROW, TOOLS + 159, 160));
        assert!(!stacks_at(&ROW, -1, 160), "unknown width");
        assert!(!stacks_at(&[BUTTON, BUTTON], 10, 160), "no field, one line");
    }

    #[test]
    fn wide_row_is_one_line() {
        let places = place(&ROW, 600, 40, None);
        assert_eq!(places[0], (0, 0, 35, 40));
        assert_eq!(places[1], (35 + SPACING, 0, 600 - TOOLS, 40));
        assert_eq!(places[5], (600 - 35, 0, 35, 40));
    }

    #[test]
    fn stacked_row_buttons_under_field() {
        let places = place(&ROW, 300, 100, Some(35));
        let y = 100 - 35;
        assert_eq!(places[1], (0, 0, 300, y - LINE_SPACING));
        assert_eq!(places[0], (0, y, 35, 35));
        assert_eq!(places[2], (300 - 4 * 35 - 3 * SPACING, y, 35, 35));
        assert_eq!(places[5], (300 - 35, y, 35, 35));
    }

    #[test]
    fn stacked_height_fits_both_lines() {
        let heights = [(35, 35), (30, 90), (35, 35), (35, 35), (35, 35), (40, 40)];
        assert_eq!(height_of(&ROW, &heights, false), (40, 90));
        assert_eq!(
            height_of(&ROW, &heights, true),
            (30 + LINE_SPACING + 40, 90 + LINE_SPACING + 40)
        );
    }

    #[test]
    fn widget_measures_by_rule() {
        skip_without_gtk!();
        let row: ComposerRow = glib::Object::new();
        let sized = |width: i32| {
            let child = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            child.set_size_request(width, 30);
            child.set_parent(&row);
            child
        };
        sized(35);
        sized(20).set_hexpand(true);
        sized(35);
        let (min, nat, _, _) = row.measure(gtk::Orientation::Horizontal, -1);
        assert_eq!(min, 35 + SPACING + 35);
        assert_eq!(nat, 35 + 20 + 35 + 2 * SPACING);
        let least = least_width(row.upcast_ref());
        let wide = 70 + 2 * SPACING + least;
        assert_eq!(row.measure(gtk::Orientation::Vertical, wide).0, 30);
        assert_eq!(
            row.measure(gtk::Orientation::Vertical, wide - 1).0,
            30 + LINE_SPACING + 30
        );
    }
}
