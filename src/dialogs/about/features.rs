//! Features page: one list per area, each with a link to the manual.

use adw::prelude::*;

use super::{bullets, column, group, paragraph, scrolled};

pub(super) fn page(parent: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let column = column();
    column.append(&paragraph(
        &gettextrs::gettext("Features in this version."),
        "about-lead",
    ));
    for area in crate::domain::features::groups() {
        let block = group(&area.title);
        block.add(&bullets(&area.items, false));
        // The button goes under the list to save width.
        if let Some(target) = area.manual {
            block.add(&manual_button(parent, &area.title, target));
        }
        column.append(&block);
    }
    column.append(&paragraph(
        &gettextrs::gettext(
            "Breve is in active development. The Get Help page of the manual lists what it doesn't do yet.",
        ),
        "dimmed",
    ));
    scrolled(&column)
}

fn manual_button(parent: &impl IsA<gtk::Widget>, area: &str, target: String) -> gtk::Button {
    let button = gtk::Button::with_label(&gettextrs::gettext("Read in the Manual"));
    button.add_css_class("flat");
    button.add_css_class("about-manual");
    button.set_halign(gtk::Align::Start);
    button.update_property(&[gtk::accessible::Property::Label(
        &gettextrs::gettext("Read about {area} in the manual").replace("{area}", area),
    )]);
    let anchor = parent.as_ref().clone();
    button.connect_clicked(move |_| {
        crate::manual::present(anchor.root().and_downcast().as_ref(), Some(&target));
    });
    button
}
