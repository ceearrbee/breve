use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};

use super::catalog::{Step, Surface};
use super::texts;

// How long a step gets to show its window or popover.
const SETTLE: Duration = Duration::from_millis(450);

pub(super) async fn open(surface: &Surface) -> Result<Vec<String>, String> {
    let before = texts::Snapshot::take();
    let windows_before = texts::toplevels();
    for step in surface.steps {
        run(*step, &windows_before)?;
        glib::timeout_future(SETTLE).await;
    }
    something_new(before.new_texts())
}

/// Allows one request at a time: snapshots of two at once would mix.
pub(super) struct Busy(());

thread_local! {
    static BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Busy {
    pub(super) fn begin() -> Option<Self> {
        (!BUSY.with(|busy| busy.replace(true))).then_some(Self(()))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.with(|busy| busy.set(false));
    }
}

// The new texts, or an error when there are none. An action with no session, or a surface
// that was already open, shows nothing new.
fn something_new(added: Vec<String>) -> Result<Vec<String>, String> {
    if added.is_empty() {
        Err(
            "Nothing new appeared. The surface is already open, or it needs a signed-in session."
                .to_owned(),
        )
    } else {
        Ok(added)
    }
}

/// `windows_before` are the windows present before the surface began to open.
pub(super) fn run(step: Step, windows_before: &[gtk::Window]) -> Result<(), String> {
    match step {
        Step::App(name) => app_action(name, None),
        Step::AppWith(name, target) => app_action(name, Some(&target.to_variant())),
        Step::Room(name) => {
            let tab = front_tab().ok_or("Open a conversation first.")?;
            tab.activate_action(&format!("room.{name}"), None)
                .map_err(|_| {
                    format!("The frontmost conversation has no room.{name} action right now.")
                })
        }
        Step::Message(name) => {
            let tab = front_tab().ok_or("Open a conversation first.")?;
            crate::chat::run_newest_message_action(tab.upcast_ref(), name)
        }
        Step::Menu(id) => {
            let button = windows_in_front(windows_before)
                .iter()
                .find_map(|window| find::<gtk::MenuButton>(window.upcast_ref(), id))
                .ok_or_else(|| format!("No window has the menu button {id} right now."))?;
            button.popup();
            Ok(())
        }
        Step::Page(kind, icon) => windows_in_front(windows_before)
            .iter()
            .filter(|window| window.type_().name() == kind)
            .find_map(|window| show_page(window, icon))
            .ok_or_else(|| format!("No {kind} has this page right now.")),
    }
}

fn app_action(name: &str, target: Option<&glib::Variant>) -> Result<(), String> {
    let app = gio::Application::default().ok_or("Breve has no running application.")?;
    if app.lookup_action(name).is_none() {
        return Err(format!(
            "Breve has no app.{name} action right now. Sign in and open the main window first."
        ));
    }
    app.activate_action(name, target);
    Ok(())
}

// Windows on screen: a new one first, then the active one, then the rest.
fn windows_in_front(windows_before: &[gtk::Window]) -> Vec<gtk::Window> {
    let mut windows: Vec<gtk::Window> = texts::toplevels()
        .into_iter()
        .filter(WidgetExt::is_mapped)
        .collect();
    windows.sort_by_key(|window| {
        let new = !windows_before.contains(window);
        (!new, !window.is_active())
    });
    windows
}

fn front_tab() -> Option<crate::room_tab::RoomTab> {
    windows_in_front(&[])
        .iter()
        .find_map(crate::chat_window::selected_room_tab)
}

fn find<W: IsA<gtk::Widget>>(root: &gtk::Widget, id: &str) -> Option<W> {
    if !root.is_mapped() {
        return None;
    }
    if root.buildable_id().as_deref() == Some(id) {
        if let Some(found) = root.downcast_ref::<W>() {
            return Some(found.clone());
        }
    }
    let mut child = root.first_child();
    while let Some(at) = child {
        if let Some(found) = find(&at, id) {
            return Some(found);
        }
        child = at.next_sibling();
    }
    None
}

fn all<W: IsA<gtk::Widget>>(root: &gtk::Widget, found: &mut Vec<W>) {
    if let Some(widget) = root.downcast_ref::<W>() {
        found.push(widget.clone());
    }
    let mut child = root.first_child();
    while let Some(at) = child {
        all(&at, found);
        child = at.next_sibling();
    }
}

fn show_page(window: &gtk::Window, icon: &str) -> Option<()> {
    let mut stacks: Vec<adw::ViewStack> = Vec::new();
    all(window.upcast_ref(), &mut stacks);
    let mut lists: Vec<gtk::ListBox> = Vec::new();
    all(window.upcast_ref(), &mut lists);
    let list = lists
        .into_iter()
        .find(|list| list.has_css_class("navigation-sidebar"))?;
    stacks.into_iter().find_map(|stack| {
        let index = crate::dialogs::sidebar_window::visible_pages(&stack)
            .iter()
            .position(|page| page.icon_name().as_deref() == Some(icon))?;
        let row = list.row_at_index(i32::try_from(index).ok()?)?;
        list.select_row(Some(&row));
        row.activate();
        Some(())
    })
}

#[cfg(test)]
mod tests;
