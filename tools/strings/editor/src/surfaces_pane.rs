// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Surfaces dialog and Next Surface: open each surface of Breve in the Preview Breve, limit the
//! list to its strings, and mark it done.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

use crate::surfaces::{self, Answer, Surface};
use crate::window::Ui;

#[derive(Default)]
struct Walk {
    list: Vec<Surface>,
    current: Option<String>,
    done: BTreeSet<String>,
    loaded_done: bool,
    // While a surface opens, a second one waits.
    opening: bool,
}

// Drop guard that clears the opening mark, including on an early return.
struct Opening;

impl Drop for Opening {
    fn drop(&mut self) {
        WALK.with(|walk| walk.borrow_mut().opening = false);
    }
}

thread_local! {
    static WALK: RefCell<Walk> = RefCell::default();
}

async fn ask(request: String) -> Result<Answer, String> {
    gio::spawn_blocking(move || surfaces::ask(&request))
        .await
        .unwrap_or_else(|_| Err("The question to Breve stopped.".to_owned()))
}

// False when the marks file can't be read; the marks then stay unsaved.
fn load_done(ui: &Ui) -> bool {
    if WALK.with(|walk| walk.borrow().loaded_done) {
        return true;
    }
    match surfaces::read_done(&ui.state.root) {
        Ok(done) => {
            WALK.with(|walk| {
                let mut walk = walk.borrow_mut();
                walk.done = done;
                walk.loaded_done = true;
            });
            true
        }
        Err(error) => {
            ui.toast(&format!("Couldn't read the done marks: {error}"));
            false
        }
    }
}

async fn fetch_list(ui: &Rc<Ui>) -> Option<Vec<Surface>> {
    load_done(ui);
    match ask(surfaces::list_request()).await {
        Ok(Answer::List(list)) => {
            WALK.with(|walk| walk.borrow_mut().list = list.clone());
            Some(list)
        }
        Ok(_) => {
            ui.toast("Breve returned no list of surfaces.");
            None
        }
        Err(why) => {
            ui.toast(&why);
            None
        }
    }
}

pub fn open(ui: &Rc<Ui>, surface: Surface) {
    if WALK.with(|walk| std::mem::replace(&mut walk.borrow_mut().opening, true)) {
        ui.toast("Breve is opening a surface. Wait for it.");
        return;
    }
    let ui = ui.clone();
    gtk::glib::spawn_future_local(async move {
        let _done = Opening;
        ui.toast(&format!("Opening {}…", surface.title));
        match ask(surfaces::open_request(&surface.id)).await {
            Ok(Answer::Opened { texts, .. }) => {
                WALK.with(|walk| walk.borrow_mut().current = Some(surface.id.clone()));
                let count = ui.keep_to(Some((surface.title.clone(), texts.clone())));
                ui.toast(&format!(
                    "{}: {count} strings of {} texts. Ctrl+D marks it done.",
                    surface.title,
                    texts.len()
                ));
            }
            Ok(Answer::Failed { why, .. }) => {
                WALK.with(|walk| walk.borrow_mut().current = Some(surface.id.clone()));
                ui.toast(&format!("{} didn't open. {why}", surface.title));
            }
            Ok(Answer::Error(why)) | Err(why) => ui.toast(&why),
            Ok(Answer::List(_)) => ui.toast("Breve returned a list instead of the surface."),
        }
    });
}

pub fn next(ui: &Rc<Ui>) {
    let ui = ui.clone();
    gtk::glib::spawn_future_local(async move {
        let Some(list) = fetch_list(&ui).await else {
            return;
        };
        let next = WALK.with(|walk| {
            let walk = walk.borrow();
            surfaces::next_after(&list, walk.current.as_deref(), &walk.done).cloned()
        });
        match next {
            Some(surface) => open(&ui, surface),
            None => ui.toast("Every surface is done. Clear a mark in the Surfaces list."),
        }
    });
}

pub fn toggle_done(ui: &Rc<Ui>) {
    if !load_done(ui) {
        return;
    }
    let outcome = WALK.with(|walk| {
        let mut walk = walk.borrow_mut();
        let id = walk.current.clone()?;
        let done = if walk.done.remove(&id) {
            false
        } else {
            walk.done.insert(id.clone());
            true
        };
        Some((id, done, walk.done.clone()))
    });
    let Some((id, done, all)) = outcome else {
        ui.toast("Open a surface first.");
        return;
    };
    if let Err(error) = surfaces::write_done(&ui.state.root, &all) {
        ui.toast(&format!("Couldn't save the done marks: {error}"));
        return;
    }
    ui.toast(&if done {
        format!("{id} is done. Ctrl+. opens the next surface.")
    } else {
        format!("{id} is not done.")
    });
}

pub fn present(ui: &Rc<Ui>) {
    let ui = ui.clone();
    gtk::glib::spawn_future_local(async move {
        let Some(list) = fetch_list(&ui).await else {
            return;
        };
        let dialog = adw::Dialog::builder()
            .title("Surfaces")
            .content_width(520)
            .content_height(640)
            .build();
        let page = adw::PreferencesPage::new();
        let done = WALK.with(|walk| walk.borrow().done.clone());
        let mut group: Option<(String, adw::PreferencesGroup)> = None;
        for surface in list {
            if group.as_ref().map(|(name, _)| name) != Some(&surface.group) {
                let new = adw::PreferencesGroup::builder()
                    .title(surface.group.as_str())
                    .build();
                page.add(&new);
                group = Some((surface.group.clone(), new));
            }
            let row = surface_row(&ui, &dialog, &surface, done.contains(&surface.id));
            if let Some((_, group)) = &group {
                group.add(&row);
            }
        }
        let header = adw::HeaderBar::new();
        let next = gtk::Button::builder()
            .label("Next")
            .tooltip_text("Open the next surface that is not done (Ctrl+.)")
            .build();
        next.add_css_class("suggested-action");
        let weak = Rc::downgrade(&ui);
        let closing = dialog.downgrade();
        next.connect_clicked(move |_| {
            if let (Some(ui), Some(dialog)) = (weak.upgrade(), closing.upgrade()) {
                dialog.close();
                self::next(&ui);
            }
        });
        header.pack_start(&next);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        dialog.set_child(Some(&view));
        dialog.present(Some(&ui.window));
    });
}

fn surface_row(ui: &Rc<Ui>, dialog: &adw::Dialog, surface: &Surface, done: bool) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(surface.title.as_str())
        .subtitle(surface.id.as_str())
        .activatable(true)
        .build();
    if done {
        let mark = gtk::Image::from_icon_name("object-select-symbolic");
        mark.set_tooltip_text(Some("Done"));
        row.add_suffix(&mark);
    }
    let weak = Rc::downgrade(ui);
    let closing = dialog.downgrade();
    let surface = surface.clone();
    row.connect_activated(move |_| {
        if let (Some(ui), Some(dialog)) = (weak.upgrade(), closing.upgrade()) {
            dialog.close();
            open(&ui, surface.clone());
        }
    });
    row
}
