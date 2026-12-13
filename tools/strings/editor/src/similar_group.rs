// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Similar Strings group of a page: strings that read like this one, to keep wording consistent
//! across the app. A row opens its string.

use std::rc::Rc;

use adw::prelude::*;

use crate::window::Ui;

const SHOWN: usize = 8;

pub fn build(ui: &Rc<Ui>, index: usize) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Similar Strings")
        .visible(false)
        .build();
    let draft = ui.state.draft.borrow();
    let firsts: Vec<&str> = (0..draft.entries.len())
        .map(|i| draft.texts(i).first().map_or("", String::as_str))
        .collect();
    let found = breve_strings::similar::similar(&firsts, index, SHOWN);
    for other in &found {
        let entry = &draft.entries[*other];
        let place = entry
            .references
            .first()
            .map(|r| format!("{}:{}", r.file, r.line))
            .unwrap_or_default();
        let row = adw::ActionRow::builder()
            .use_markup(false)
            .title(firsts[*other].lines().next().unwrap_or_default())
            .subtitle(place)
            .activatable(true)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let weak = Rc::downgrade(ui);
        let other = *other;
        row.connect_activated(move |_| {
            if let Some(ui) = weak.upgrade() {
                // The open page goes with the reveal; it runs after the click.
                gtk::glib::idle_add_local_once(move || {
                    ui.reveal(other);
                    ui.focus_field();
                });
            }
        });
        group.add(&row);
    }
    group.set_visible(!found.is_empty());
    group
}
