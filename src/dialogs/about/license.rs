//! Credits and License page: a short license summary, the credits link, and the source links.

use adw::prelude::*;

use super::{boxed_list, column, group, link_out, paragraph, scrolled};

const LICENSE_URL: &str = "https://www.gnu.org/licenses/agpl-3.0.html";
// Credits and licenses of every project, font and icon set Breve uses.
const CREDITS_FILE: &str = "THIRD-PARTY-NOTICES";

fn credits_url() -> String {
    format!("{}/blob/main/{CREDITS_FILE}", crate::config::REPOSITORY)
}

pub(super) fn page() -> gtk::ScrolledWindow {
    let column = column();
    column.append(&license());
    column.append(&credits());
    column.append(&source());
    scrolled(&column)
}

fn license() -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("card");
    card.add_css_class("about-news");
    card.append(&paragraph(
        &gettextrs::gettext(
            "Breve is free software. You can share it and change it under the terms \
             of the GNU Affero General Public License, version 3 or later.",
        ),
        "about-lead",
    ));
    card.append(&paragraph(
        &gettextrs::gettext(
            "Breve comes with no warranty, including the implied warranties of \
             merchantability and fitness for a particular purpose. See the license \
             for details.",
        ),
        "dimmed",
    ));
    card.append(&paragraph(
        &gettextrs::gettext(
            "If you run a modified copy of Breve for other people over a network, \
             you must also offer them its source code.",
        ),
        "dimmed",
    ));
    card
}

fn credits() -> adw::PreferencesGroup {
    let block = group(&gettextrs::gettext("Credits"));
    block.set_description(Some(&gettextrs::gettext(
        "Breve is made by its contributors and built on many other free software \
         projects.",
    )));
    let list = boxed_list();
    list.append(&link_out(
        &gettextrs::gettext("Contributors and Credits"),
        &gettextrs::gettext(
            "The people who made Breve, and the projects, fonts and icon sets it uses, with their licenses",
        ),
        credits_url(),
    ));
    block.add(&list);
    block
}

fn source() -> adw::PreferencesGroup {
    let block = group(&gettextrs::gettext(
        "Copyright © 2026 the Breve contributors",
    ));
    block.set_description(Some(&gettextrs::gettext(
        "Each source file names its license. Code from other projects keeps its own license.",
    )));
    let list = boxed_list();
    list.append(&link_out(
        &gettextrs::gettext("Read the License"),
        &gettextrs::gettext("GNU Affero General Public License, version 3"),
        LICENSE_URL.to_owned(),
    ));
    list.append(&link_out(
        &gettextrs::gettext("Source Code"),
        &gettextrs::gettext("The Breve repository"),
        crate::config::REPOSITORY.to_owned(),
    ));
    block.add(&list);
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_link_names_tracked_file() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(root.join(CREDITS_FILE).is_file());
        assert!(credits_url().ends_with(&format!("/blob/main/{CREDITS_FILE}")));
    }
}
