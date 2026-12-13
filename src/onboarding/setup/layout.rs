//! The Layout step of Welcome Setup: side-by-side comparison cards for Home and Classic.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ui::{clamp, column, heading, on_style_change};
use super::OnboardingSetup;
use crate::onboarding::layouts::{self, LAYOUTS};
use crate::support::widgets::SetClass;

// The two layouts the setup offers: Home and Classic. Settings, Layout has all four.
const OFFERED: [usize; 2] = [layouts::DEFAULT, 0];

fn layout_description(index: usize) -> String {
    if index == 0 {
        gettextrs::gettext("A buddy list window plus a separate window for each conversation.")
    } else {
        LAYOUTS[index].body()
    }
}

fn layout_card(index: usize) -> (gtk::Button, gtk::Picture) {
    let layout = LAYOUTS[index];
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .height_request(190)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["layout-picture"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let show = weak!(picture, move || {
        let dark = adw::StyleManager::default().is_dark();
        picture.set_resource(Some(
            &crate::onboarding::layout_choice::layout_image_resource(layout.id, dark),
        ));
    });
    show();
    on_style_change(&picture, show);

    let title = gtk::Label::builder()
        .label(layout.title())
        .xalign(0.0)
        .css_classes(["heading"])
        .build();
    let desc = gtk::Label::builder()
        .label(layout_description(index))
        .xalign(0.0)
        .wrap(true)
        .css_classes(["caption", "dim-label"])
        .build();

    let inner = gtk::Box::new(gtk::Orientation::Vertical, 8);
    inner.append(&picture);
    inner.append(&title);
    inner.append(&desc);

    let button = gtk::Button::builder()
        .child(&inner)
        .css_classes(["flat", "setup-choice-card"])
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&layout.title())]);
    (button, picture)
}

impl OnboardingSetup {
    pub(super) fn layout_page(&self) -> gtk::Widget {
        let page = column(16);
        page.append(&heading(&gettextrs::gettext("Select a window layout")));

        let row = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .homogeneous(true)
            .build();
        let current = layouts::current_or_default();
        let mut cards: Vec<(usize, gtk::Button)> = Vec::new();
        for index in OFFERED {
            let (button, _) = layout_card(index);
            if index == current {
                button.add_css_class("selected");
            }
            row.append(&button);
            cards.push((index, button));
        }

        for (index, button) in &cards {
            let chosen_index = *index;
            let all_cards = cards.clone();
            button.connect_clicked(weak!(self as setup, move |_| {
                setup.imp().layout.set(Some(chosen_index));
                setup.apply_layout();
                for (idx, card) in &all_cards {
                    card.set_class("selected", *idx == chosen_index);
                }
                setup.refresh_choice_rows();
            }));
        }

        page.append(&row);
        page.append(
            &gtk::Label::builder()
                .label(gettextrs::gettext(
                    "Settings, Layout also has Tabs and No tabs.",
                ))
                .wrap(true)
                .justify(gtk::Justification::Center)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        clamp(&page, 700)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_offers_home_then_classic() {
        assert_eq!(LAYOUTS[OFFERED[0]].id, "layout-home");
        assert_eq!(LAYOUTS[OFFERED[1]].id, "layout-buddy-list");
        assert!(!LAYOUTS[OFFERED[1]].single_window);
    }
}
