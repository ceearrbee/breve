//! The four layouts as one choice. A switch selects one and shows its real window as a large
//! image with one line under it. `just layout-pictures` draws the images in light and dark.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::onboarding::layouts::LAYOUTS;

// Resource folder of the images, mirroring `src/pictures/`.
const RESOURCE: &str = "/io/github/ceearrbee/Breve/pictures/";

// Maximum width of the choice. The image is half its drawn width and stays sharp at scale 2.
const WIDEST: i32 = 600;

const PICTURE_MIN: (i32, i32) = (280, 177);

const THUMBNAIL_MIN: (i32, i32) = (200, 127);
const THUMBNAIL_MAX: i32 = 240;

type Callback = Box<dyn Fn(usize)>;

pub(crate) fn layout_image_resource(id: &str, dark: bool) -> String {
    if dark {
        format!("{RESOURCE}dark/{id}.png")
    } else {
        format!("{RESOURCE}{id}.png")
    }
}

#[derive(Clone)]
pub(crate) struct LayoutChoice {
    root: adw::Clamp,
    switch: adw::ToggleGroup,
    frame: adw::Bin,
    picture: gtk::Picture,
    line: gtk::Label,
    /// True while code, not the user, changes the selection.
    silent: Rc<Cell<bool>>,
    callback: Rc<RefCell<Option<Callback>>>,
}

impl std::fmt::Debug for LayoutChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LayoutChoice")
            .field("selected", &self.selected())
            .finish_non_exhaustive()
    }
}

impl LayoutChoice {
    pub(crate) fn new() -> Self {
        let switch = adw::ToggleGroup::builder().homogeneous(true).build();
        switch.add_css_class("layout-switch");
        for layout in LAYOUTS {
            let toggle = adw::Toggle::new();
            toggle.set_name(Some(layout.id));
            toggle.set_label(Some(&layout.title()));
            toggle.set_tooltip(&layout.body());
            switch.add(toggle);
        }
        // A toggle group selects its first toggle by default. Settings that match no layout select
        // none.
        switch.set_active(gtk::INVALID_LIST_POSITION);
        let picture = gtk::Picture::builder()
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        frame(&picture);
        let holder = adw::Bin::builder().child(&picture).build();
        holder.set_layout_manager(Some(glib::Object::new::<AspectLayout>()));
        let line = gtk::Label::builder()
            .wrap(true)
            .justify(gtk::Justification::Center)
            .css_classes(["dimmed"])
            .build();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
        column.append(&switch);
        column.append(&holder);
        column.append(&line);
        let root = adw::Clamp::builder()
            .maximum_size(WIDEST)
            .tightening_threshold(WIDEST)
            .child(&column)
            .build();
        let choice = Self {
            root,
            switch,
            frame: holder,
            picture,
            line,
            silent: Rc::new(Cell::new(false)),
            callback: Rc::new(RefCell::new(None)),
        };
        choice.connect_switch();
        choice.show_selected();
        choice
    }

    pub(crate) fn widget(&self) -> &adw::Clamp {
        &self.root
    }

    pub(crate) fn selected(&self) -> Option<usize> {
        usize::try_from(self.switch.active())
            .ok()
            .filter(|index| *index < LAYOUTS.len())
    }

    pub(crate) fn set_selected(&self, index: Option<usize>) {
        let position = index
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or(gtk::INVALID_LIST_POSITION);
        self.silent.set(true);
        self.switch.set_active(position);
        self.silent.set(false);
        self.show_selected();
    }

    pub(crate) fn connect_selected(&self, callback: impl Fn(usize) + 'static) {
        self.callback.replace(Some(Box::new(callback)));
    }

    // Shows the image and line of the selected layout, and both hide when none is selected.
    fn show_selected(&self) {
        let layout = self.selected().and_then(|index| LAYOUTS.get(index));
        self.frame.set_visible(layout.is_some());
        self.line.set_visible(layout.is_some());
        if let Some(layout) = layout {
            show_picture(&self.picture, layout.id);
            self.line.set_label(&layout.body());
        }
    }

    // The handlers don't hold a strong reference to the choice and it is freed with its window.
    fn connect_switch(&self) {
        let weak = WeakChoice::from(self);
        self.switch.connect_active_notify(move |_| {
            let Some(choice) = weak.upgrade() else {
                return;
            };
            choice.show_selected();
            if let (Some(index), false) = (choice.selected(), choice.silent.get()) {
                if let Some(callback) = choice.callback.borrow().as_ref() {
                    callback(index);
                }
            }
        });
        let weak = WeakChoice::from(self);
        on_style_change(&self.picture, move || {
            if let Some(choice) = weak.upgrade() {
                choice.show_selected();
            }
        });
    }
}

struct WeakChoice {
    root: glib::WeakRef<adw::Clamp>,
    switch: glib::WeakRef<adw::ToggleGroup>,
    frame: glib::WeakRef<adw::Bin>,
    picture: glib::WeakRef<gtk::Picture>,
    line: glib::WeakRef<gtk::Label>,
    silent: std::rc::Weak<Cell<bool>>,
    callback: std::rc::Weak<RefCell<Option<Callback>>>,
}

impl From<&LayoutChoice> for WeakChoice {
    fn from(choice: &LayoutChoice) -> Self {
        Self {
            root: choice.root.downgrade(),
            switch: choice.switch.downgrade(),
            frame: choice.frame.downgrade(),
            picture: choice.picture.downgrade(),
            line: choice.line.downgrade(),
            silent: Rc::downgrade(&choice.silent),
            callback: Rc::downgrade(&choice.callback),
        }
    }
}

impl WeakChoice {
    fn upgrade(&self) -> Option<LayoutChoice> {
        Some(LayoutChoice {
            root: self.root.upgrade()?,
            switch: self.switch.upgrade()?,
            frame: self.frame.upgrade()?,
            picture: self.picture.upgrade()?,
            line: self.line.upgrade()?,
            silent: self.silent.upgrade()?,
            callback: self.callback.upgrade()?,
        })
    }
}

mod imp {
    use super::*;

    // Gives an image the height its width requires. A scrolled page gives each child its minimum
    // height, and the minimum of a shrinkable image is only its size request.
    #[derive(Debug, Default)]
    pub struct AspectLayout;

    #[glib::object_subclass]
    impl ObjectSubclass for AspectLayout {
        const NAME: &'static str = "LayoutPictureAspect";
        type Type = super::AspectLayout;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for AspectLayout {}

    impl LayoutManagerImpl for AspectLayout {
        fn request_mode(&self, _bin: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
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
            let (min, natural, _, _) = child.measure(orientation, for_size);
            let ratio = child
                .downcast_ref::<gtk::Picture>()
                .and_then(gtk::Picture::paintable)
                .map(|paintable| paintable.intrinsic_aspect_ratio())
                .filter(|ratio| *ratio > 0.0);
            match ratio {
                Some(ratio) if orientation == gtk::Orientation::Vertical && for_size > 0 => {
                    let height = height_for(for_size, ratio).max(min);
                    (height, height, -1, -1)
                }
                _ => (min, natural, -1, -1),
            }
        }

        fn allocate(&self, bin: &gtk::Widget, width: i32, height: i32, baseline: i32) {
            if let Some(child) = bin.first_child() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    pub struct AspectLayout(ObjectSubclass<imp::AspectLayout>)
        @extends gtk::LayoutManager;
}

#[expect(clippy::cast_possible_truncation)]
fn height_for(width: i32, ratio: f64) -> i32 {
    (f64::from(width) / ratio).round() as i32
}

fn frame(picture: &gtk::Picture) {
    picture.set_can_shrink(true);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_size_request(PICTURE_MIN.0, PICTURE_MIN.1);
    picture.set_overflow(gtk::Overflow::Hidden);
    picture.add_css_class("layout-picture");
}

fn show_picture(picture: &gtk::Picture, id: &str) {
    let dark = adw::StyleManager::default().is_dark();
    picture.set_resource(Some(&layout_image_resource(id, dark)));
}

fn on_style_change(owner: &impl IsA<gtk::Widget>, redraw: impl Fn() + 'static) {
    let handler = adw::StyleManager::default().connect_dark_notify(move |_| redraw());
    crate::support::widgets::on_destroy(owner, move || {
        adw::StyleManager::default().disconnect(handler);
    });
}

/// Small image of layout `id` for a list of layouts. Follows the light or dark style.
pub(crate) fn picture(id: &'static str) -> adw::Clamp {
    let picture = gtk::Picture::new();
    frame(&picture);
    picture.set_size_request(THUMBNAIL_MIN.0, THUMBNAIL_MIN.1);
    show_picture(&picture, id);
    let weak = picture.downgrade();
    on_style_change(&picture, move || {
        if let Some(picture) = weak.upgrade() {
            show_picture(&picture, id);
        }
    });
    // Align the image with the start of the text, in a row wider than the image.
    adw::Clamp::builder()
        .maximum_size(THUMBNAIL_MAX)
        .tightening_threshold(THUMBNAIL_MAX)
        .halign(gtk::Align::Start)
        .child(&picture)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn every_layout_has_two_pictures() {
        skip_without_gtk!();
        for layout in LAYOUTS {
            for dark in [false, true] {
                let path = layout_image_resource(layout.id, dark);
                assert!(
                    gtk::gio::resources_get_info(&path, gtk::gio::ResourceLookupFlags::NONE)
                        .is_ok(),
                    "no picture at {path}"
                );
            }
        }
    }

    #[gtk::test]
    fn toggle_per_layout_one_selected() {
        skip_without_gtk!();
        let choice = LayoutChoice::new();
        assert_eq!(choice.switch.n_toggles() as usize, LAYOUTS.len());
        assert_eq!(choice.selected(), None);
        choice.set_selected(Some(2));
        assert_eq!(choice.selected(), Some(2));
        choice.switch.set_active(0);
        assert_eq!(choice.selected(), Some(0), "toggles grouped");
        choice.set_selected(None);
        assert_eq!(choice.selected(), None);
    }

    #[gtk::test]
    fn only_user_selections_are_reported() {
        skip_without_gtk!();
        let choice = LayoutChoice::new();
        let seen = Rc::new(Cell::new(None));
        let record = seen.clone();
        choice.connect_selected(move |index| record.set(Some(index)));
        choice.set_selected(Some(1));
        assert_eq!(seen.get(), None);
        choice.switch.set_active(3);
        assert_eq!(seen.get(), Some(3));
    }

    #[gtk::test]
    fn picture_shows_selected_layout() {
        skip_without_gtk!();
        let choice = LayoutChoice::new();
        assert!(!choice.frame.is_visible() && !choice.line.is_visible());
        for (index, layout) in LAYOUTS.iter().enumerate() {
            choice.switch.set_active(u32::try_from(index).unwrap_or(0));
            assert!(choice.frame.is_visible());
            assert_eq!(choice.line.label(), layout.body());
            let shown = choice.picture.paintable().map(|p| p.intrinsic_width());
            assert!(shown.is_some_and(|width| width > 0), "{}", layout.id);
        }
        choice.set_selected(None);
        assert!(!choice.frame.is_visible());
    }

    #[test]
    fn height_follows_width() {
        assert_eq!(height_for(600, 1200.0 / 760.0), 380);
        assert_eq!(height_for(1200, 1200.0 / 760.0), 760);
        assert_eq!(height_for(280, 1200.0 / 760.0), 177);
    }

    #[gtk::test]
    fn scrolled_page_gives_full_height() {
        skip_without_gtk!();
        let choice = LayoutChoice::new();
        choice.set_selected(Some(0));
        let (min, natural, _, _) = choice.frame.measure(gtk::Orientation::Vertical, 600);
        assert_eq!((min, natural), (380, 380));
    }

    #[gtk::test]
    fn choice_frees_with_its_widget() {
        skip_without_gtk!();
        let choice = LayoutChoice::new();
        let weak = choice.root.downgrade();
        let callback = Rc::downgrade(&choice.callback);
        drop(choice);
        assert!(weak.upgrade().is_none());
        assert!(callback.upgrade().is_none());
    }
}
