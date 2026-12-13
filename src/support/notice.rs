//! An inline notice with icon, title, optional second line and link, and one button.
//! It replaces `AdwBanner`. A `notice-*` style class sets the look.

use crate::support::widgets::SetClass;
use adw::prelude::*;
use adw::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct Notice {
        pub icon: gtk::Image,
        pub title: gtk::Label,
        pub subtitle: gtk::Label,
        pub link: gtk::Button,
        pub button: gtk::Button,
        pub close: gtk::Button,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Notice {
        const NAME: &'static str = "BreveNotice";
        type Type = super::Notice;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for Notice {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_spacing(10);
            obj.add_css_class("notice");
            obj.set_visible(false);
            self.icon.set_valign(gtk::Align::Center);
            self.icon.set_visible(false);
            let text = gtk::Box::new(gtk::Orientation::Vertical, 1);
            text.set_hexpand(true);
            text.set_valign(gtk::Align::Center);
            for label in [&self.title, &self.subtitle] {
                label.set_xalign(0.0);
                label.set_wrap(true);
                label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
                label.set_use_markup(false);
                text.append(label);
            }
            self.title.add_css_class("notice-title");
            self.subtitle.add_css_class("dim-label");
            self.subtitle.add_css_class("caption");
            self.subtitle.set_visible(false);
            for button in [&self.link, &self.button] {
                button.set_valign(gtk::Align::Center);
                button.set_visible(false);
            }
            self.link.add_css_class("flat");
            self.link.add_css_class("notice-link");
            self.close.set_icon_name("window-close-symbolic");
            self.close
                .set_tooltip_text(Some(&gettextrs::gettext("Dismiss")));
            self.close
                .update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
                    "Dismiss",
                ))]);
            self.close.set_valign(gtk::Align::Center);
            self.close.set_visible(false);
            self.close.add_css_class("flat");
            self.close.add_css_class("circular");
            // A dismissed notice hides at once, and a caller keeps its own record of it.
            self.close.connect_clicked(weak!(obj as notice, move |_| {
                notice.set_visible(false);
            }));
            obj.append(&self.icon);
            obj.append(&text);
            obj.append(&self.link);
            obj.append(&self.button);
            obj.append(&self.close);
        }
    }

    impl WidgetImpl for Notice {}
    impl BoxImpl for Notice {}
}

glib::wrapper! {
    pub struct Notice(ObjectSubclass<imp::Notice>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for Notice {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Notice {
    pub(crate) fn set_title(&self, title: &str) {
        self.imp().title.set_label(title);
        self.update_property(&[gtk::accessible::Property::Label(title)]);
    }

    pub(crate) fn title(&self) -> glib::GString {
        self.imp().title.label()
    }

    /// `None` or an empty text hides the second line.
    pub(crate) fn set_subtitle(&self, subtitle: Option<&str>) {
        let line = &self.imp().subtitle;
        let subtitle = subtitle.unwrap_or_default();
        line.set_label(subtitle);
        line.set_visible(!subtitle.is_empty());
    }

    #[cfg(test)]
    pub(crate) fn subtitle(&self) -> Option<glib::GString> {
        let line = &self.imp().subtitle;
        line.property::<bool>("visible").then(|| line.label())
    }

    pub(crate) fn set_icon_name(&self, icon: Option<&str>) {
        let image = &self.imp().icon;
        image.set_icon_name(icon);
        image.set_visible(icon.is_some());
    }

    /// `None` hides the button.
    pub(crate) fn set_button_label(&self, label: Option<&str>) {
        let button = &self.imp().button;
        button.set_label(label.unwrap_or_default());
        button.set_visible(label.is_some_and(|label| !label.is_empty()));
    }

    #[cfg(test)]
    pub(crate) fn button_label(&self) -> Option<glib::GString> {
        let button = &self.imp().button;
        button
            .property::<bool>("visible")
            .then(|| button.label())
            .flatten()
    }

    /// Styles the button as the suggested action, the one next step.
    pub(crate) fn set_suggested(&self, suggested: bool) {
        let button = &self.imp().button;
        button.set_class("suggested-action", suggested);
    }

    pub(crate) fn connect_button_clicked<F: Fn(&Self) + 'static>(&self, f: F) {
        self.imp()
            .button
            .connect_clicked(weak!(self as notice, move |_| {
                f(&notice);
            }));
    }

    /// A second, quieter choice beside the button. `None` hides it.
    pub(crate) fn set_link_label(&self, label: Option<&str>) {
        let link = &self.imp().link;
        link.set_label(label.unwrap_or_default());
        link.set_visible(label.is_some_and(|label| !label.is_empty()));
    }

    #[cfg(test)]
    pub(crate) fn link_label(&self) -> Option<glib::GString> {
        let link = &self.imp().link;
        link.property::<bool>("visible")
            .then(|| link.label())
            .flatten()
    }

    pub(crate) fn connect_link_clicked<F: Fn(&Self) + 'static>(&self, f: F) {
        self.imp()
            .link
            .connect_clicked(weak!(self as notice, move |_| {
                f(&notice);
            }));
    }

    /// Shows a close button that hides the notice, after which `connect_dismissed` runs.
    pub(crate) fn set_dismissible(&self, dismissible: bool) {
        self.imp().close.set_visible(dismissible);
    }

    pub(crate) fn connect_dismissed<F: Fn(&Self) + 'static>(&self, f: F) {
        self.imp()
            .close
            .connect_clicked(weak!(self as notice, move |_| {
                f(&notice);
            }));
    }

    /// A hidden notice takes no space.
    pub(crate) fn set_revealed(&self, revealed: bool) {
        self.set_visible(revealed);
    }

    /// The notice's own state. A hidden parent does not change it.
    pub(crate) fn is_revealed(&self) -> bool {
        self.property::<bool>("visible")
    }

    #[cfg(test)]
    pub(crate) fn click(&self) {
        self.imp().button.emit_clicked();
    }

    #[cfg(test)]
    pub(crate) fn click_link(&self) {
        self.imp().link.emit_clicked();
    }

    #[cfg(test)]
    pub(crate) fn click_close(&self) {
        self.imp().close.emit_clicked();
    }

    #[cfg(test)]
    pub(crate) fn is_dismissible(&self) -> bool {
        self.imp().close.property::<bool>("visible")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_hidden_then_shows_parts() {
        skip_without_gtk!();
        let notice = Notice::default();
        assert!(!notice.is_revealed());
        assert_eq!(notice.button_label(), None);
        assert_eq!(notice.link_label(), None);
        assert_eq!(notice.subtitle(), None);

        notice.set_title("Title");
        notice.set_subtitle(Some("Second line"));
        notice.set_button_label(Some("Go"));
        notice.set_link_label(Some("More"));
        notice.set_revealed(true);
        assert!(notice.is_revealed());
        assert_eq!(notice.title(), "Title");
        assert_eq!(notice.subtitle().as_deref(), Some("Second line"));
        assert_eq!(notice.button_label().as_deref(), Some("Go"));
        assert_eq!(notice.link_label().as_deref(), Some("More"));

        notice.set_subtitle(Some(""));
        notice.set_button_label(None);
        notice.set_link_label(None);
        assert_eq!(notice.subtitle(), None, "an empty line hides");
        assert_eq!(notice.button_label(), None);
        assert_eq!(notice.link_label(), None);
    }

    #[test]
    fn button_link_call_handler() {
        skip_without_gtk!();
        let notice = Notice::default();
        let pressed = std::rc::Rc::new(std::cell::Cell::new((0, 0)));
        let (button, link) = (pressed.clone(), pressed.clone());
        notice.connect_button_clicked(move |_| button.set((button.get().0 + 1, button.get().1)));
        notice.connect_link_clicked(move |_| link.set((link.get().0, link.get().1 + 1)));
        notice.click();
        notice.click_link();
        notice.click_link();
        assert_eq!(pressed.get(), (1, 2));
    }

    #[test]
    fn dismissible_notice_hides_calls_handler() {
        skip_without_gtk!();
        let notice = Notice::default();
        assert!(!notice.is_dismissible(), "no close button");
        notice.set_dismissible(true);
        assert!(notice.is_dismissible());
        let closed = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = closed.clone();
        notice.connect_dismissed(move |_| seen.set(seen.get() + 1));
        notice.set_revealed(true);
        notice.click_close();
        assert!(!notice.is_revealed());
        assert_eq!(closed.get(), 1);
    }

    #[test]
    fn title_is_plain_text() {
        skip_without_gtk!();
        let notice = Notice::default();
        notice.set_title("<b>Bob</b> & co");
        assert_eq!(notice.title(), "<b>Bob</b> & co");
        assert!(!notice.imp().title.uses_markup());
    }
}
