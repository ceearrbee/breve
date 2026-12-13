//! Font and Emoji font rows: GTK's font chooser at family level, plus reset to the system font.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::pango;

use crate::appearance::fonts;
use crate::settings;

impl super::imp::Preferences {
    pub(super) fn setup_font_rows(&self) {
        narrow(self.font_button.upcast_ref());
        narrow(self.emoji_font_button.upcast_ref());
        self.setup_text_font();
        self.setup_emoji_font();
    }

    fn setup_text_font(&self) {
        let system = crate::appearance::system_font_family();
        show_family(
            &self.font_button,
            Some(fonts::shown_family(&settings::font_family(), &system)),
        );
        self.font_reset.set_visible(settings::font_family_chosen());
        let shown = move || fonts::shown_family(&settings::font_family(), &system);
        let reset = self.font_reset.clone();
        let current = shown.clone();
        self.font_button.connect_font_desc_notify(move |button| {
            // A family that the button already shows is a seed, not a user choice.
            let Some(family) = chosen_family(button).filter(|family| *family != current()) else {
                return;
            };
            settings::set_font_family(&family);
            crate::appearance::apply_font(&family, &settings::EMOJI_FONT.get());
            reset.set_visible(true);
        });
        let button = self.font_button.clone();
        self.font_reset.connect_clicked(move |reset| {
            settings::reset_font_family();
            crate::appearance::apply_font(&settings::font_family(), &settings::EMOJI_FONT.get());
            show_family(&button, Some(shown()));
            reset.set_visible(false);
        });
    }

    // Lists only emoji fonts and hides the row when the system has none.
    fn setup_emoji_font(&self) {
        let installed = fonts::installed_emoji_families(&*self.obj());
        if installed.is_empty() {
            self.emoji_font_row.set_visible(false);
            return;
        }
        if let Some(dialog) = self.emoji_font_button.dialog() {
            dialog.set_filter(Some(&gtk::CustomFilter::new(|item| {
                family_name(item).is_some_and(|name| fonts::is_emoji_family(&name))
            })));
        }
        let shown = move || fonts::shown_emoji_family(&settings::EMOJI_FONT.get(), &installed);
        show_family(&self.emoji_font_button, shown());
        self.emoji_font_reset
            .set_visible(!settings::EMOJI_FONT.get().is_empty());
        let reset = self.emoji_font_reset.clone();
        let current = shown.clone();
        self.emoji_font_button
            .connect_font_desc_notify(move |button| {
                let Some(family) =
                    chosen_family(button).filter(|family| Some(family) != current().as_ref())
                else {
                    return;
                };
                settings::EMOJI_FONT.set(&family);
                crate::appearance::apply_font(&settings::font_family(), &family);
                reset.set_visible(true);
            });
        let button = self.emoji_font_button.clone();
        self.emoji_font_reset.connect_clicked(move |reset| {
            settings::EMOJI_FONT.set("");
            crate::appearance::apply_font(&settings::font_family(), "");
            show_family(&button, shown());
            reset.set_visible(false);
        });
    }
}

// Ellipsizes every label under `widget` so long family names fit the row at large text sizes.
fn narrow(widget: &gtk::Widget) {
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_max_width_chars(12);
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        narrow(&current);
        child = current.next_sibling();
    }
}

fn show_family(button: &gtk::FontDialogButton, family: Option<String>) {
    let Some(family) = family else {
        return;
    };
    let mut desc = pango::FontDescription::new();
    desc.set_family(&family);
    button.set_font_desc(&desc);
}

fn chosen_family(button: &gtk::FontDialogButton) -> Option<String> {
    button
        .font_desc()?
        .family()
        .map(|family| family.to_string())
        .filter(|family| !family.is_empty())
}

fn family_name(item: &glib::Object) -> Option<String> {
    if let Some(family) = item.downcast_ref::<pango::FontFamily>() {
        return Some(family.name().to_string());
    }
    item.downcast_ref::<pango::FontFace>()
        .map(|face| pango::prelude::FontFaceExt::family(face).name().to_string())
}
