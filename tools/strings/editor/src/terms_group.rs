// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Terms group of a page: each word in the edit that `docs/ste/terms.md` forbids, with its
//! approved term, a button that swaps it in this string and one that opens Find and Replace.

use std::cell::RefCell;
use std::rc::Weak;

use adw::prelude::*;

use breve_strings::checks;

use crate::window::Ui;

pub struct TermsGroup {
    pub group: adw::PreferencesGroup,
    rows: RefCell<Vec<adw::ActionRow>>,
}

impl TermsGroup {
    pub fn new() -> Self {
        let group = adw::PreferencesGroup::builder()
            .title("Terms")
            .visible(false)
            .build();
        Self {
            group,
            rows: RefCell::default(),
        }
    }

    pub fn refresh(&self, ui: &Weak<Ui>, fields: &[gtk::TextView]) {
        for row in self.rows.borrow_mut().drain(..) {
            self.group.remove(&row);
        }
        let Some(strong) = ui.upgrade() else {
            return;
        };
        let mut hits: Vec<(String, String)> = Vec::new();
        for field in fields {
            let buffer = field.buffer();
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            for (word, term) in checks::terms_in(&text, strong.state.terms()) {
                let hit = (word.to_owned(), term);
                if !hits.contains(&hit) {
                    hits.push(hit);
                }
            }
        }
        let rows: Vec<adw::ActionRow> = hits
            .into_iter()
            .map(|(word, term)| term_row(ui, fields, word, term))
            .collect();
        for row in &rows {
            self.group.add(row);
        }
        self.group.set_visible(!rows.is_empty());
        *self.rows.borrow_mut() = rows;
    }
}

fn term_row(ui: &Weak<Ui>, fields: &[gtk::TextView], word: String, term: String) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(format!("“{word}” → “{term}”"))
        .build();
    let here = gtk::Button::builder()
        .label("Replace")
        .tooltip_text("Replace the word in this string")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let buffers: Vec<gtk::TextBuffer> = fields.iter().map(|f| f.buffer()).collect();
    let (from, to) = (word.clone(), term.clone());
    let weak = ui.clone();
    here.connect_clicked(move |_| {
        if weak.upgrade().is_none_or(|ui| ui.refreshing()) {
            return;
        }
        // The change rebuilds this group; it runs after the click.
        let (buffers, from, to) = (buffers.clone(), from.clone(), to.clone());
        gtk::glib::idle_add_local_once(move || {
            for buffer in &buffers {
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                let swapped = checks::swap_term(&text, &from, &to);
                if swapped != text.as_str() {
                    buffer.set_text(&swapped);
                }
            }
        });
    });
    let everywhere = gtk::Button::builder()
        .icon_name("edit-find-replace-symbolic")
        .tooltip_text("Replace the word in all strings")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let weak = ui.clone();
    everywhere.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            crate::replace_dialog::present(&ui, &word, &term);
        }
    });
    row.add_suffix(&here);
    row.add_suffix(&everywhere);
    row
}
