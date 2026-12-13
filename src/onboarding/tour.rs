//! Feature Guide: a chapter per part of Breve, with a grouped sidebar and interactive examples.

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::onboarding::catalog;
use crate::onboarding::state;

const fn transition_for(motion_enabled: bool) -> gtk::StackTransitionType {
    if motion_enabled {
        gtk::StackTransitionType::Crossfade
    } else {
        gtk::StackTransitionType::None
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/onboarding_tour.ui")]
    pub struct OnboardingTour {
        #[template_child]
        pub split: TemplateChild<adw::NavigationSplitView>,
        #[template_child]
        pub chapter_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub content_page: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub page_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub pages: TemplateChild<gtk::Stack>,
        #[template_child]
        pub progress_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub progress_bar: TemplateChild<gtk::ProgressBar>,
        #[template_child]
        pub back_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub next_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub skip_button: TemplateChild<gtk::Button>,
        pub(super) page_ids: RefCell<Vec<&'static str>>,
        pub(super) rows: RefCell<Vec<(gtk::ListBoxRow, catalog::TourSection)>>,
        pub(super) current: Cell<usize>,
        pub(crate) finished: Cell<bool>,
    }

    impl std::fmt::Debug for OnboardingTour {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("OnboardingTour").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for OnboardingTour {
        const NAME: &'static str = "OnboardingTour";
        type Type = super::OnboardingTour;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for OnboardingTour {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.back_button
                .connect_clicked(weak!(obj, move |_| obj.step_back()));
            self.next_button
                .connect_clicked(weak!(obj, move |_| obj.step_forward()));
            self.skip_button
                .connect_clicked(weak!(obj, move |_| obj.finish(true)));
            self.chapter_list
                .connect_row_activated(weak!(obj, move |_, row| {
                    if let Ok(index) = usize::try_from(row.index()) {
                        obj.go_to(index);
                        obj.imp().split.set_show_content(true);
                    }
                }));
            obj.connect_closed(weak!(obj, move |_| obj.finish(false)));
            obj.sync_buttons();
        }
    }

    impl WidgetImpl for OnboardingTour {}
    impl AdwDialogImpl for OnboardingTour {}
}

glib::wrapper! {
    pub struct OnboardingTour(ObjectSubclass<imp::OnboardingTour>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for OnboardingTour {
    fn default() -> Self {
        Self::with_pages(&[])
    }
}

impl OnboardingTour {
    pub(crate) fn with_pages(ids: &[&str]) -> Self {
        let tour: Self = glib::Object::new();
        tour.build_pages(ids);
        tour.sync_buttons();
        tour
    }

    fn clear_pages(&self) {
        let imp = self.imp();
        while let Some(child) = imp.pages.first_child() {
            imp.pages.remove(&child);
        }
        while let Some(row) = imp.chapter_list.first_child() {
            imp.chapter_list.remove(&row);
        }
        imp.page_ids.borrow_mut().clear();
        imp.rows.borrow_mut().clear();
        imp.current.set(0);
    }

    fn build_pages(&self, ids: &[&str]) {
        let imp = self.imp();
        let stack = imp.pages.get();
        self.clear_pages();

        for page in catalog::pages() {
            if !includes_page(page.id, ids) {
                continue;
            }
            stack.add_named(&build_page(&page), Some(page.id));
            imp.page_ids.borrow_mut().push(page.id);

            let row = adw::ActionRow::builder()
                .title(&page.title)
                .activatable(true)
                .build();
            imp.chapter_list.append(&row);
            imp.rows
                .borrow_mut()
                .push((row.upcast::<gtk::ListBoxRow>(), page.section));
        }

        let sections: Vec<catalog::TourSection> = imp
            .rows
            .borrow()
            .iter()
            .map(|(_, section)| *section)
            .collect();
        imp.chapter_list
            .set_header_func(move |row, before| section_header(row, before, &sections));

        if self.page_count() <= 1 {
            imp.split.set_collapsed(true);
            imp.split.set_show_content(true);
        }
        if let Some(first) = imp.page_ids.borrow().first() {
            stack.set_visible_child_name(first);
        }
    }

    fn index(&self) -> usize {
        self.imp().current.get()
    }

    pub(crate) fn page_count(&self) -> usize {
        self.imp().page_ids.borrow().len()
    }

    fn step_back(&self) {
        let index = self.index();
        if index > 0 {
            self.go_to(index - 1);
        }
    }

    fn step_forward(&self) {
        let index = self.index();
        if is_last_page(index, self.page_count()) {
            self.finish(false);
            self.close();
        } else {
            self.go_to(index + 1);
        }
    }

    fn go_to(&self, index: usize) {
        let imp = self.imp();
        let Some(&id) = imp.page_ids.borrow().get(index) else {
            return;
        };
        imp.pages
            .set_transition_type(transition_for(crate::appearance::motion_allowed()));
        imp.pages.set_visible_child_name(id);
        imp.current.set(index);
        self.sync_buttons();
    }

    fn sync_buttons(&self) {
        self.sync_buttons_for(self.index());
    }

    fn sync_buttons_for(&self, index: usize) {
        let imp = self.imp();
        let count = self.page_count();
        let last = is_last_page(index, count);
        imp.back_button.set_sensitive(back_enabled(index));
        imp.next_button.set_label(&next_label(last));
        imp.skip_button.set_visible(!last);

        let counter = crate::support::i18n::fill(
            &gettextrs::gettext("Page {current} of {total}"),
            &[
                ("{current}", &(index + 1).min(count.max(1)).to_string()),
                ("{total}", &count.max(1).to_string()),
            ],
        );
        imp.page_title.set_subtitle(&counter);
        imp.progress_label.set_label(&counter);
        #[expect(clippy::cast_precision_loss, reason = "small page count")]
        imp.progress_bar
            .set_fraction((index + 1).min(count.max(1)) as f64 / count.max(1) as f64);
        if let Some((row, _)) = imp.rows.borrow().get(index) {
            imp.chapter_list.select_row(Some(row));
        }
    }

    fn finish(&self, skipped: bool) {
        if self.imp().finished.replace(true) {
            return;
        }
        let outcome = state::tour_outcome(skipped);
        crate::settings::ONBOARDING_TOUR_SEEN.set(outcome.tour_seen);
        if outcome.coachmarks_seen {
            crate::settings::ONBOARDING_COACHMARKS_SEEN.set(true);
        }
        if skipped {
            self.close();
        }
    }
}

const PAGE_MEASURE: i32 = 540;

fn includes_page(id: &str, ids: &[&str]) -> bool {
    ids.is_empty() || ids.contains(&id)
}

fn build_page(page: &catalog::TourPage) -> gtk::Widget {
    #[cfg(test)]
    BUILT.with(|built| built.set(built.get() + 1));
    let column = gtk::Box::new(gtk::Orientation::Vertical, 18);
    column.set_valign(gtk::Align::Center);
    column.set_margin_top(18);
    column.set_margin_bottom(18);
    column.set_margin_start(18);
    column.set_margin_end(18);

    let title = crate::support::widgets::heading_label(&page.title, 1);
    title.add_css_class("title-2");
    title.set_wrap(true);
    title.set_justify(gtk::Justification::Center);
    let body = gtk::Label::new(Some(&page.body));
    body.set_wrap(true);
    body.set_justify(gtk::Justification::Center);
    body.set_max_width_chars(48);
    column.append(&title);
    column.append(&body);
    column.append(&(page.example)());
    column.append(&action_buttons(&page.actions, page.help));

    let clamp = adw::Clamp::builder()
        .maximum_size(PAGE_MEASURE)
        .child(&column)
        .build();
    clamp.add_css_class("breve-welcome");
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .hexpand(true)
        .vexpand(true)
        .build();
    scroller.set_widget_name(page.id);
    scroller.upcast()
}

fn action_buttons(actions: &[catalog::PageAction], help: &str) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    column.set_halign(gtk::Align::Center);
    for action in actions {
        let button = gtk::Button::with_label(&action.label);
        button.set_action_name(Some(action.action_name));
        button.add_css_class("pill");
        if action.suggested {
            button.add_css_class("suggested-action");
        }
        column.append(&button);
    }
    let more = gtk::Button::with_label(&gettextrs::gettext("Read More in Help"));
    more.set_action_name(Some("app.help-page"));
    more.set_action_target_value(Some(&help.to_variant()));
    more.add_css_class("flat");
    column.append(&more);
    column
}

#[derive(Debug, PartialEq)]
enum Header {
    Keep,
    Clear,
    Show(catalog::TourSection),
}

fn header_for(sections: &[catalog::TourSection], idx: usize, above: Option<usize>) -> Header {
    let Some(&section) = sections.get(idx) else {
        return Header::Keep;
    };
    let prev = above.and_then(|i| sections.get(i).copied());
    if prev == Some(section) {
        Header::Clear
    } else {
        Header::Show(section)
    }
}

fn section_header(
    row: &gtk::ListBoxRow,
    before: Option<&gtk::ListBoxRow>,
    sections: &[catalog::TourSection],
) {
    let Ok(idx) = usize::try_from(row.index()) else {
        return;
    };
    let above = before.and_then(|b| usize::try_from(b.index()).ok());
    match header_for(sections, idx, above) {
        Header::Keep => {}
        Header::Clear => row.set_header(None::<&gtk::Widget>),
        Header::Show(section) => {
            let header = gtk::Label::builder()
                .label(section.title())
                .xalign(0.0)
                .margin_top(if idx == 0 { 6 } else { 14 })
                .margin_bottom(4)
                .margin_start(12)
                .margin_end(12)
                .css_classes(["caption-heading", "dim-label"])
                .build();
            row.set_header(Some(&header));
        }
    }
}

const fn back_enabled(index: usize) -> bool {
    index > 0
}

const fn is_last_page(index: usize, count: usize) -> bool {
    index + 1 >= count
}

fn next_label(is_last: bool) -> String {
    if is_last {
        gettextrs::gettext("Done")
    } else {
        gettextrs::gettext("Next")
    }
}

#[cfg(test)]
thread_local! {
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_page_tour_collapses_sidebar() {
        skip_without_gtk!();
        BUILT.with(|built| built.set(0));
        let tour = OnboardingTour::with_pages(&["encryption"]);
        assert_eq!(tour.page_count(), 1);
        assert_eq!(BUILT.with(std::cell::Cell::get), 1);
        assert!(tour.imp().split.is_collapsed());
        assert!(tour.imp().split.shows_content());
    }

    #[gtk::test]
    fn stack_has_page_per_entry() {
        skip_without_gtk!();
        let tour = OnboardingTour::default();
        assert_eq!(tour.page_count(), catalog::pages().len());
        assert_eq!(tour.imp().rows.borrow().len(), catalog::pages().len());
    }

    #[gtk::test]
    fn chapter_jump_updates_counter_bar() {
        skip_without_gtk!();
        let tour = OnboardingTour::default();
        let total = tour.page_count();
        tour.go_to(3);
        assert_eq!(tour.index(), 3);
        assert_eq!(
            tour.imp().progress_label.label(),
            format!("Page 4 of {total}")
        );
        let expected = 4.0 / f64::from(u32::try_from(total).expect("small count"));
        assert!((tour.imp().progress_bar.fraction() - expected).abs() < 0.01);
    }

    #[gtk::test]
    fn first_page_disables_back() {
        skip_without_gtk!();
        let tour = OnboardingTour::default();
        assert!(!tour.imp().back_button.is_sensitive());
        assert_eq!(tour.imp().next_button.label().unwrap(), next_label(false));
    }

    #[gtk::test]
    fn last_page_offers_done() {
        skip_without_gtk!();
        let tour = OnboardingTour::default();
        let last = tour.page_count() - 1;
        tour.sync_buttons_for(last);
        assert_eq!(tour.imp().next_button.label().unwrap(), next_label(true));
        assert!(tour.imp().back_button.is_sensitive());
        assert!(!tour.imp().skip_button.is_visible(), "Skip beside Done");
        tour.sync_buttons_for(0);
        assert!(tour.imp().skip_button.is_visible());
    }

    #[gtk::test]
    fn every_page_scrolls() {
        skip_without_gtk!();
        let tour = OnboardingTour::default();
        let stack = tour.imp().pages.get();
        for id in tour.imp().page_ids.borrow().iter() {
            let child = stack.child_by_name(id).expect("page in stack");
            assert!(child.is::<gtk::ScrolledWindow>(), "page {id}");
        }
    }

    #[test]
    fn only_first_page_disables_back() {
        assert!(!back_enabled(0));
        assert!(back_enabled(1));
        assert!(back_enabled(4));
    }

    #[test]
    fn last_page_detects_final_index() {
        assert!(!is_last_page(0, 5));
        assert!(!is_last_page(3, 5));
        assert!(is_last_page(4, 5));
        assert!(is_last_page(0, 0));
    }

    #[gtk::test]
    fn gates_are_written_once() {
        skip_without_gtk!();
        let tour = OnboardingTour::default();
        tour.finish(false);
        assert!(tour.imp().finished.get());
        tour.finish(true);
        assert!(tour.imp().finished.get());
    }

    #[test]
    fn list_shows_only_named_pages() {
        assert!(includes_page("words", &["words", "threads"]));
        assert!(!includes_page("start", &["words", "threads"]));
    }

    #[gtk::test]
    fn tour_pages_follow_tour_order() {
        skip_without_gtk!();
        let tour = OnboardingTour::with_pages(&["words", "composer", "no-such-page"]);
        let names = tour.imp().page_ids.borrow().clone();
        assert_eq!(names, vec!["composer", "words"]);
    }

    #[test]
    fn section_title_opens_each_section() {
        use crate::onboarding::catalog::TourSection::{Conversations, Overview};
        let sections = [Overview, Overview, Conversations];
        assert_eq!(header_for(&sections, 0, None), Header::Show(Overview));
        assert_eq!(header_for(&sections, 1, Some(0)), Header::Clear);
        assert_eq!(
            header_for(&sections, 2, Some(1)),
            Header::Show(Conversations)
        );
    }

    #[test]
    fn row_outside_list_keeps_header() {
        let sections = [catalog::TourSection::Overview];
        assert_eq!(header_for(&sections, 1, Some(0)), Header::Keep);
        assert_eq!(
            header_for(&sections, 0, Some(9)),
            Header::Show(catalog::TourSection::Overview)
        );
    }

    #[test]
    fn less_motion_means_no_transition() {
        assert_eq!(transition_for(true), gtk::StackTransitionType::Crossfade);
        assert_eq!(transition_for(false), gtk::StackTransitionType::None);
    }

    #[test]
    fn two_forward_labels_differ() {
        assert_ne!(next_label(true), next_label(false));
        assert!(!next_label(true).is_empty());
    }
}
