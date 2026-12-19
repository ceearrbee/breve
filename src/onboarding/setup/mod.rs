//! The welcome setup: one dialog over the main window after sign-in. [`steps`] decides what shows.
//! Each page writes its setting when chosen. Next on Words restarts Breve if the words changed.

mod appearance;
mod conversation;
mod encryption;
mod features;
mod layout;
pub(crate) mod steps;
mod tour;
mod ui;
mod welcome;
mod words;

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::Client;

use self::steps::{next_action_label, Facts, Mark, NextLabel, Run, Step};
use crate::settings::{StoredChoice as _, Wording};
use crate::support::i18n::N_;
use crate::window::MatrixClientWindow;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/onboarding_setup.ui")]
    pub struct OnboardingSetup {
        #[template_child]
        pub split: TemplateChild<adw::NavigationSplitView>,
        #[template_child]
        pub step_list: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub done_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub done_bar: TemplateChild<gtk::ProgressBar>,
        #[template_child]
        pub content_page: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub step_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub back_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub next_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub skip_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub pages: TemplateChild<gtk::Stack>,
        pub(super) run: RefCell<Option<Run>>,
        pub(super) window: glib::WeakRef<MatrixClientWindow>,
        pub(super) client: RefCell<Option<Client>>,
        pub(super) user_id: RefCell<String>,
        pub(super) layout: Cell<Option<usize>>,
        pub(super) words: Cell<Wording>,
        pub(super) rows: RefCell<Vec<(Step, adw::ActionRow, adw::Bin)>>,
        pub(super) setup_watch: RefCell<Option<glib::JoinHandle<()>>>,
        pub(super) finished: Cell<bool>,
        pub(super) restarting: Cell<bool>,
    }

    impl std::fmt::Debug for OnboardingSetup {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("OnboardingSetup").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for OnboardingSetup {
        const NAME: &'static str = "OnboardingSetup";
        type Type = super::OnboardingSetup;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for OnboardingSetup {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            self.back_button
                .connect_clicked(weak!(obj, move |_| obj.back()));
            self.next_button
                .connect_clicked(weak!(obj, move |_| obj.next()));
            self.skip_button
                .connect_clicked(weak!(obj, move |_| obj.skip()));
            self.step_list
                .connect_row_activated(weak!(obj, move |_, row| obj.open_row(row)));
            obj.connect_closed(super::OnboardingSetup::finish);
        }

        fn dispose(&self) {
            if let Some(handle) = self.setup_watch.borrow_mut().take() {
                handle.abort();
            }
        }
    }

    impl WidgetImpl for OnboardingSetup {}
    impl AdwDialogImpl for OnboardingSetup {}
}

glib::wrapper! {
    pub struct OnboardingSetup(ObjectSubclass<imp::OnboardingSetup>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl OnboardingSetup {
    pub(crate) fn new(
        window: &MatrixClientWindow,
        client: Option<Client>,
        user_id: &str,
        facts: Facts,
        at: Step,
    ) -> Self {
        let setup: Self = glib::Object::new();
        let imp = setup.imp();
        imp.window.set(Some(window));
        imp.client.replace(client.clone());
        imp.user_id.replace(user_id.to_owned());
        imp.words.set(crate::settings::wording());
        let run = Run::new(facts, at);
        for step in run.steps() {
            let page = if *step == Step::Encryption {
                gtk::Box::default().upcast()
            } else {
                setup.build_page(*step)
            };
            imp.pages.add_named(&page, Some(step.key()));
            let row = adw::ActionRow::builder()
                .title(title(*step))
                .activatable(true)
                .build();
            let badge = step_badge();
            row.add_prefix(&badge);
            imp.step_list.append(&row);
            imp.rows.borrow_mut().push((*step, row, badge));
        }
        imp.run.replace(Some(run));
        if let Some(client) = client {
            setup.watch_verification(&client);
        }
        setup.show_current();
        setup
    }

    fn watch_verification(&self, client: &Client) {
        let mut rx = crate::matrix::watch_setup_done(client);
        let weak = self.downgrade();
        let handle = glib::spawn_future_local(async move {
            while let Some(event) = rx.recv().await {
                if matches!(event, crate::matrix::SetupDone::Verified) {
                    if let Some(setup) = weak.upgrade() {
                        setup.on_device_verified();
                    }
                }
            }
        });
        if let Some(old) = self.imp().setup_watch.borrow_mut().replace(handle) {
            old.abort();
        }
    }

    fn on_device_verified(&self) {
        if !self.device_verified() {
            return;
        }
        self.with_run(|run| run.mark_done(Step::Encryption));
        if self.current() == Some(Step::Encryption) {
            self.rebuild_encryption();
            self.imp()
                .pages
                .set_visible_child_name(Step::Encryption.key());
            self.imp().skip_button.set_visible(false);
        }
        self.refresh_choice_rows();
    }

    fn build_page(&self, step: Step) -> gtk::Widget {
        match step {
            Step::Welcome => self.welcome_page(),
            Step::Words => self.words_page(),
            Step::Layout => self.layout_page(),
            Step::Appearance => self.appearance_page(),
            Step::Encryption => self.encryption_page(),
            Step::Tour => tour::tour_page(),
            Step::Features => features::features_page(),
            Step::Conversation => self.conversation_page(),
        }
    }

    fn with_run<T>(&self, f: impl FnOnce(&mut Run) -> T) -> Option<T> {
        self.imp().run.borrow_mut().as_mut().map(f)
    }

    fn current(&self) -> Option<Step> {
        self.imp().run.borrow().as_ref().map(Run::current)
    }

    pub(super) fn start(&self) {
        self.with_run(Run::next);
        self.show_current();
    }

    fn back(&self) {
        let verified = self.device_verified();
        self.with_run(|run| run.back_past(|step| step == Step::Encryption && verified));
        self.show_current();
    }

    fn skip(&self) {
        self.with_run(Run::skip);
        self.show_current();
    }

    fn next(&self) {
        match self.current() {
            Some(Step::Words) if self.restart_for_words() => return,
            Some(Step::Layout) => self.apply_layout(),
            _ => {}
        }
        if self.with_run(Run::next) == Some(false) {
            self.close();
            return;
        }
        self.show_current();
    }

    fn open_row(&self, row: &gtk::ListBoxRow) {
        let step = self
            .imp()
            .rows
            .borrow()
            .iter()
            .find(|(_, r, _)| r.upcast_ref::<gtk::ListBoxRow>() == row)
            .map(|(step, _, _)| *step);
        if let Some(step) = step {
            self.with_run(|run| run.go_to(step));
        }
        self.show_current();
        self.imp().split.set_show_content(true);
    }

    fn restart_for_words(&self) -> bool {
        let chosen = self.imp().words.get();
        let restart = steps::words_restart(
            crate::support::wording::available(),
            crate::support::wording::active().as_str(),
            chosen.as_str(),
        );
        if !restart {
            return false;
        }
        crate::settings::ONBOARDING_SETUP_STEP.set(Step::Layout.key());
        self.imp().restarting.set(true);
        let restarted = self
            .activate_action(&format!("app.{}", crate::application::RESTART_ACTION), None)
            .is_ok();
        if !restarted {
            self.imp().restarting.set(false);
            crate::settings::ONBOARDING_SETUP_STEP.set("");
        }
        restarted
    }

    pub(super) fn apply_layout(&self) {
        let chosen = self
            .imp()
            .layout
            .get()
            .and_then(|index| crate::onboarding::layouts::LAYOUTS.get(index).copied());
        let (Some(layout), Some(window)) = (chosen, self.imp().window.upgrade()) else {
            return;
        };
        layout.apply_to(&window);
        if !layout.single_window {
            crate::settings::set_tab_grouping(crate::settings::TabGrouping::Floating);
        }
        crate::settings::ONBOARDING_LAYOUT_SEEN.set(true);
    }

    fn show_current(&self) {
        let imp = self.imp();
        let Some(run) = imp.run.borrow().clone() else {
            return;
        };
        let step = run.current();
        if step == Step::Encryption {
            if self.device_verified() {
                self.with_run(|r| r.mark_done(Step::Encryption));
            }
            self.rebuild_encryption();
        }
        imp.pages.set_visible_child_name(step.key());
        let (number, total) = run.position();
        imp.step_title.set_title(&title(step));
        imp.step_title.set_subtitle(&crate::support::i18n::fill(
            &gettextrs::gettext("Step {number} of {total}"),
            &[
                ("{number}", &number.to_string()),
                ("{total}", &total.to_string()),
            ],
        ));
        imp.content_page.set_title(&title(step));
        imp.back_button.set_visible(!run.is_first());
        imp.next_button.set_visible(step != Step::Welcome);
        imp.skip_button
            .set_visible(step.skippable() && !self.device_verified());
        self.sync_next_button();
        self.refresh_rows(&run);
    }

    pub(super) fn sync_next_button(&self) {
        let Some(run) = self.imp().run.borrow().clone() else {
            return;
        };
        let will_restart = steps::words_restart(
            crate::support::wording::available(),
            crate::support::wording::active().as_str(),
            self.imp().words.get().as_str(),
        );
        let label = match next_action_label(run.current(), run.is_last(), will_restart) {
            NextLabel::Next => gettextrs::gettext("Next"),
            NextLabel::RestartAndContinue => gettextrs::gettext("Restart and Continue"),
            NextLabel::Done => gettextrs::gettext("Done"),
        };
        self.imp().next_button.set_label(&label);
    }

    fn refresh_rows(&self, run: &Run) {
        let imp = self.imp();
        for (step, row, badge) in imp.rows.borrow().iter() {
            let mark = run.mark(*step);
            let number = run.step_number(*step).unwrap_or(1);
            set_badge(badge, number, mark);
            row.set_subtitle(&self.choice_text(*step));
            if mark == Mark::Current {
                imp.step_list.select_row(Some(row));
            }
        }
        let (done, total) = run.done_count();
        imp.done_label.set_label(&crate::support::i18n::fill(
            &gettextrs::gettext("{done} of {total} steps done"),
            &[
                ("{done}", &done.to_string()),
                ("{total}", &total.to_string()),
            ],
        ));
        #[expect(clippy::cast_precision_loss, reason = "eight steps at most")]
        imp.done_bar.set_fraction(done as f64 / total.max(1) as f64);
    }

    pub(super) fn refresh_choice_rows(&self) {
        let run = self.imp().run.borrow().clone();
        if let Some(run) = run {
            self.refresh_rows(&run);
        }
    }

    fn choice_text(&self, step: Step) -> String {
        match step {
            Step::Words => words::wording_name(self.imp().words.get()),
            Step::Layout => {
                let index = self
                    .imp()
                    .layout
                    .get()
                    .unwrap_or_else(crate::onboarding::layouts::current_or_default);
                crate::onboarding::layouts::LAYOUTS
                    .get(index)
                    .map(|layout| layout.title())
                    .unwrap_or_default()
            }
            Step::Appearance => appearance::style_name(crate::settings::message_style()),
            Step::Encryption => {
                if self.device_verified() {
                    gettextrs::gettext("Verified")
                } else {
                    gettextrs::gettext("Not verified")
                }
            }
            Step::Conversation => {
                let count = self.invites().len();
                if count > 0 {
                    crate::support::i18n::ngettext("{n} invite", "{n} invites", count)
                } else {
                    String::new()
                }
            }
            _ => String::new(),
        }
    }

    fn rebuild_encryption(&self) {
        let pages = &self.imp().pages;
        let key = Step::Encryption.key();
        if let Some(old) = pages.child_by_name(key) {
            pages.remove(&old);
        }
        pages.add_named(&self.encryption_page(), Some(key));
    }

    fn device_verified(&self) -> bool {
        self.imp()
            .client
            .borrow()
            .as_ref()
            .is_some_and(crate::matrix::device_verified)
    }

    fn invites(&self) -> Vec<matrix_sdk::Room> {
        self.imp()
            .client
            .borrow()
            .as_ref()
            .map(invites_of)
            .unwrap_or_default()
    }

    pub(super) fn finish_and_run_action(&self, action: &str) {
        self.finish();
        self.close();
        let action = action.to_owned();
        let window = self.imp().window.clone();
        glib::idle_add_local_once(move || {
            if let Some(window) = window.upgrade() {
                let _ = gtk::prelude::WidgetExt::activate_action(&window, &action, None);
            }
        });
    }

    pub(crate) fn abandon(&self) {
        if let Some(handle) = self.imp().setup_watch.borrow_mut().take() {
            handle.abort();
        }
        self.imp().finished.set(true);
        crate::settings::ONBOARDING_SETUP_STEP.set("");
        crate::onboarding::clear_running(crate::onboarding::state::Surface::Setup);
        self.force_close();
    }

    fn finish(&self) {
        let quitting = crate::application::instance().is_some_and(|app| app.is_quitting());
        if self.imp().restarting.get() && quitting {
            return;
        }
        if self.imp().finished.replace(true) {
            return;
        }
        if let Some(handle) = self.imp().setup_watch.borrow_mut().take() {
            handle.abort();
        }
        crate::settings::SINGLE_WINDOW.set(crate::settings::SINGLE_WINDOW.get());
        crate::settings::LAYOUT_PRESET.set(&crate::settings::LAYOUT_PRESET.get());
        crate::settings::ONBOARDING_CHECKLIST_OPEN.set(true);
        crate::settings::ONBOARDING_SETUP_SEEN.set(true);
        crate::settings::ONBOARDING_LAYOUT_SEEN.set(true);
        crate::settings::ONBOARDING_TOUR_SEEN.set(true);
        crate::settings::ONBOARDING_COACHMARKS_SEEN.set(true);
        crate::settings::ONBOARDING_SETUP_STEP.set("");
        crate::onboarding::clear_running(crate::onboarding::state::Surface::Setup);
    }
}

pub(crate) fn invites_of(client: &Client) -> Vec<matrix_sdk::Room> {
    let mut invites = client.invited_rooms();
    invites.retain(|room| !crate::matrix::invite_dropped(room.room_id().as_str()));
    invites
}

fn title(step: Step) -> String {
    gettextrs::gettext(match step {
        Step::Welcome => N_("Welcome"),
        Step::Words => N_("Words"),
        Step::Layout => N_("Layout"),
        Step::Appearance => N_("Appearance"),
        Step::Encryption => N_("Encryption"),
        Step::Tour => N_("Overview"),
        Step::Features => N_("Features"),
        Step::Conversation => N_("Start a Conversation"),
    })
}

fn step_badge() -> adw::Bin {
    adw::Bin::builder()
        .css_classes(["setup-step-badge"])
        .width_request(24)
        .height_request(24)
        .hexpand(false)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Start)
        .build()
}

fn set_badge(badge: &adw::Bin, number: usize, mark: Mark) {
    let widget = badge.upcast_ref::<gtk::Widget>();
    for class in ["current", "done", "skipped"] {
        badge.remove_css_class(class);
    }
    match mark {
        Mark::Done => {
            badge.add_css_class("done");
            let icon = gtk::Image::builder()
                .icon_name("object-select-symbolic")
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build();
            badge.set_child(Some(&icon));
            widget.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
                "Done",
            ))]);
        }
        Mark::Skipped => {
            badge.add_css_class("skipped");
            let icon = gtk::Image::builder()
                .icon_name("dialog-warning-symbolic")
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .build();
            badge.set_child(Some(&icon));
            widget.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
                "Skipped",
            ))]);
        }
        Mark::Current => {
            badge.add_css_class("current");
            let label = gtk::Label::builder()
                .label(number.to_string())
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .css_classes(["numeric"])
                .build();
            badge.set_child(Some(&label));
            widget.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
                "Current step",
            ))]);
        }
        Mark::Waiting => {
            let label = gtk::Label::builder()
                .label(number.to_string())
                .halign(gtk::Align::Center)
                .valign(gtk::Align::Center)
                .css_classes(["numeric"])
                .build();
            badge.set_child(Some(&label));
            widget.update_property(&[gtk::accessible::Property::Label("")]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_window() -> MatrixClientWindow {
        let app = adw::Application::builder()
            .application_id(crate::config::APP_ID)
            .build();
        MatrixClientWindow::new(&app)
    }

    #[gtk::test]
    fn badge_centers_number_and_icons() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        let badge = step_badge();
        let window = gtk::Window::builder()
            .default_width(80)
            .default_height(80)
            .child(&badge)
            .build();
        window.present();
        for mark in [Mark::Current, Mark::Waiting, Mark::Done, Mark::Skipped] {
            set_badge(&badge, 1, mark);
            assert!(
                crate::test_support::pump_until(|| {
                    badge.width() >= 24 && badge.child().is_some_and(|c| c.width() > 0)
                }),
                "badge size for {mark:?}"
            );
            crate::test_support::pump();
            let child = badge.child().expect("badge child");
            let rect = child.compute_bounds(&badge).expect("child bounds");
            let child_cx = f64::from(rect.x()) + f64::from(rect.width()) / 2.0;
            let badge_cx = f64::from(badge.width()) / 2.0;
            let child_cy = f64::from(rect.y()) + f64::from(rect.height()) / 2.0;
            let badge_cy = f64::from(badge.height()) / 2.0;
            assert!(
                (child_cx - badge_cx).abs() <= 1.0,
                "{mark:?} child horizontal center {child_cx} != badge center {badge_cx} (rect={rect:?}, badge={}x{})",
                badge.width(),
                badge.height()
            );
            assert!(
                (child_cy - badge_cy).abs() <= 1.0,
                "{mark:?} child vertical center {child_cy} != badge center {badge_cy} (rect={rect:?}, badge={}x{})",
                badge.width(),
                badge.height()
            );
        }
        window.destroy();
    }

    #[gtk::test]
    fn encryption_page_visible_after_rebuild() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        let window = test_window();
        let setup = OnboardingSetup::new(
            &window,
            None,
            "@you:example.org",
            Facts { verified: false },
            Step::Encryption,
        );
        assert_eq!(
            setup.imp().pages.visible_child_name().as_deref(),
            Some(Step::Encryption.key())
        );
        setup.rebuild_encryption();
        setup
            .imp()
            .pages
            .set_visible_child_name(Step::Encryption.key());
        assert_eq!(
            setup.imp().pages.visible_child_name().as_deref(),
            Some(Step::Encryption.key())
        );
        window.destroy();
    }

    #[gtk::test]
    fn setup_pages_fit_580px() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        let prev_scale = crate::settings::TEXT_SCALE.get();
        let window = test_window();
        for scale in [1.0, 1.25] {
            crate::settings::TEXT_SCALE.set(scale);
            crate::appearance::apply();
            let setup = OnboardingSetup::new(
                &window,
                None,
                "@you:example.org",
                Facts { verified: false },
                Step::Welcome,
            );
            for step in steps::ALL {
                setup.with_run(|run| run.go_to(step));
                setup.show_current();
                let page = setup
                    .imp()
                    .pages
                    .child_by_name(step.key())
                    .expect("page exists");
                let (_, natural, _, _) = page.measure(gtk::Orientation::Vertical, 740);
                assert!(
                    natural <= 580,
                    "{step:?} at scale {scale} natural height {natural} > 580"
                );
            }
        }
        crate::settings::TEXT_SCALE.set(prev_scale);
        crate::appearance::apply();
        window.destroy();
    }

    #[test]
    #[ignore = "writes PNG files for visual inspection of Setup and Feature Guide"]
    fn render_nux_and_tour_previews() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display)
                .add_resource_path("/io/github/ceearrbee/Breve/icons");
        }
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_enable_animations(false);
        }
        crate::settings::MOTION_ENABLED.set(false);
        crate::support::fonts::register_bundled();
        let dir = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        std::fs::create_dir_all(format!("{dir}/dark")).expect("output dir");
        let manager = adw::StyleManager::default();
        let window = test_window();
        window.set_default_size(1200, 760);
        window.present();

        for (prefix, scheme) in [
            ("", adw::ColorScheme::ForceLight),
            ("dark/", adw::ColorScheme::ForceDark),
        ] {
            manager.set_color_scheme(scheme);
            crate::appearance::apply();
            crate::appearance::figures::settle();

            let setup = OnboardingSetup::new(
                &window,
                None,
                "@alice:example.org",
                Facts { verified: false },
                Step::Welcome,
            );
            setup
                .imp()
                .pages
                .set_transition_type(gtk::StackTransitionType::None);
            setup.present(Some(&window));
            for _ in 0..5 {
                crate::appearance::figures::settle();
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            for step in steps::ALL {
                setup.with_run(|run| run.go_to(step));
                setup.show_current();
                crate::appearance::figures::settle();
                crate::appearance::figures::shoot(
                    window.upcast_ref(),
                    &format!("{dir}/{prefix}setup-{}.png", step.key()),
                );
            }
            setup.force_close();

            let tour = crate::onboarding::tour::OnboardingTour::default();
            tour.present(Some(&window));
            for _ in 0..5 {
                crate::appearance::figures::settle();
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            crate::appearance::figures::shoot(
                window.upcast_ref(),
                &format!("{dir}/{prefix}feature-guide.png"),
            );
            tour.force_close();
        }
        window.destroy();
    }
}
