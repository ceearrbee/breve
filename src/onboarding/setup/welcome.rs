use adw::prelude::*;
use adw::subclass::prelude::*;

use super::OnboardingSetup;

impl OnboardingSetup {
    pub(super) fn welcome_page(&self) -> gtk::Widget {
        let start = gtk::Button::builder()
            .label(gettextrs::gettext("Start Setup"))
            .halign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .build();
        start.connect_clicked(weak!(self as setup, move |_| setup.start()));
        let skip = gtk::Button::builder()
            .label(gettextrs::gettext("Skip Setup"))
            .halign(gtk::Align::Center)
            .css_classes(["pill"])
            .build();
        skip.connect_clicked(weak!(self as setup, move |_| {
            setup.close();
        }));
        let buttons = gtk::Box::new(gtk::Orientation::Vertical, 12);
        buttons.append(&start);
        buttons.append(&skip);
        adw::StatusPage::builder()
            .icon_name(crate::config::APP_ID)
            .title(gettextrs::gettext("Welcome to Breve"))
            .description(crate::support::i18n::fill(
                &gettextrs::gettext("You are signed in as {address}."),
                &[("{address}", &self.imp().user_id.borrow())],
            ))
            .child(&buttons)
            .build()
            .upcast()
    }
}
