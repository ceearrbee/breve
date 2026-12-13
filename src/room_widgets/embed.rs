//! Runs a widget in Breve, from URL and host question to the surface (`domain::widget_surface`).
//! Only the user ID and device ID fill personal placeholders, after the user allowed them.

use gtk::prelude::*;
use url::Url;

use crate::domain::widget_surface::{widget_surface, Surface};
use crate::matrix::{RoomWidget, UrlProblem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Question {
    /// The user asked for the widget, so ask about a host they haven't allowed.
    Ask,
    /// There is no user action, so load only from a host the user allowed.
    OnlyAllowed,
    /// The user allowed this widget before in this run.
    Answered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Load {
    Now,
    AskFirst,
    Not,
}

pub(crate) fn load_for(question: Question, host_allowed: bool) -> Load {
    match (question, host_allowed) {
        (_, true) | (Question::Answered, _) => Load::Now,
        (Question::Ask, false) => Load::AskFirst,
        (Question::OnlyAllowed, false) => Load::Not,
    }
}

pub(crate) fn embed_url(room: &matrix_sdk::Room, widget: &RoomWidget) -> Result<Url, UrlProblem> {
    let mut fields = super::link::fields(widget, room.room_id().as_str());
    let key = crate::widgets_embed::consent::memory::key_of(room, widget);
    if crate::widgets_embed::consent::memory::load(&key).is_some_and(|grant| grant.personal) {
        let client = room.client();
        let user = client
            .user_id()
            .map(ToString::to_string)
            .unwrap_or_default();
        let device = client
            .device_id()
            .map(ToString::to_string)
            .unwrap_or_default();
        fields = fields.with_user(&user, "", "", &device);
    }
    super::resolved_url(widget, &fields)
}

/// Runs `open` with the URL of `widget` after the host question that `question` calls for.
/// Nothing opens while widgets are off in the settings.
pub(crate) fn with_embed_url(
    parent: &impl glib::prelude::IsA<gtk::Widget>,
    room: &matrix_sdk::Room,
    widget: &RoomWidget,
    encrypted: bool,
    question: Question,
    open: impl Fn(&gtk::Widget, &Url) + 'static,
) {
    if !crate::settings::WIDGET_OPEN_EXTERNAL.get() {
        return;
    }
    let url = match embed_url(room, widget) {
        Ok(url) => url,
        Err(problem) => {
            if question == Question::Ask {
                crate::support::widgets::toast_near(parent, &gettextrs::gettext(problem.message()));
            }
            return;
        }
    };
    let allowed = crate::settings::widget_host_is_allowed(url.host_str().unwrap_or_default());
    match load_for(question, allowed) {
        Load::Now => open(parent.as_ref(), &url),
        Load::AskFirst => {
            let name = widget.title.clone().unwrap_or_else(|| widget.name.clone());
            let shown = url.clone();
            super::open::open_here(parent, &name, &url, encrypted, move |parent| {
                open(parent, &shown);
            });
        }
        Load::Not => {}
    }
}

/// Opens on the surface that `chosen`, the `widget-surface` key or the rule gives (room tab, else a
/// window). `of_account` marks an `m.widgets` widget, which gets its own view and kept answers.
pub(crate) fn open_in_breve(
    parent: &impl glib::prelude::IsA<gtk::Widget>,
    room: &matrix_sdk::Room,
    widget: &RoomWidget,
    encrypted: bool,
    chosen: Option<Surface>,
    of_account: bool,
) {
    let (room, shown) = (room.clone(), widget.clone());
    with_embed_url(
        parent,
        &room.clone(),
        widget,
        encrypted,
        Question::Ask,
        move |parent, url| place(parent, &room, &shown, url, (chosen, of_account)),
    );
}

fn place(
    parent: &gtk::Widget,
    room: &matrix_sdk::Room,
    widget: &RoomWidget,
    url: &Url,
    (chosen, of_account): (Option<Surface>, bool),
) {
    let chosen = chosen.or_else(|| Surface::from_key(&crate::settings::WIDGET_SURFACE.get()));
    let tab = room_tab(room.room_id().as_str());
    let surface = tab.as_ref().map_or(Surface::Window, |tab| {
        let px = f64::from(tab.width());
        let sp = px / adw::LengthUnit::Sp.to_px(1.0, None).max(f64::EPSILON);
        widget_surface(crate::onboarding::layouts::widget_layout(), sp, chosen)
    });
    match tab {
        Some(tab) if surface != Surface::Window => {
            let host = if of_account {
                crate::widgets_embed::account_widget_host(parent, room, widget, url)
            } else {
                crate::widgets_embed::widget_host(parent, room, widget, url)
            };
            if let Some(host) = host {
                tab.dock_widget(surface, widget, &host);
            }
        }
        _ => crate::widgets_embed::present(parent, room, widget, url, of_account),
    }
}

// The room's tab, in any window. A thread tab isn't its room's tab.
fn room_tab(room_id: &str) -> Option<crate::room_tab::RoomTab> {
    let windows = gtk::gio::Application::default()
        .and_downcast::<gtk::Application>()
        .map(|app| app.windows())
        .unwrap_or_default();
    crate::chat_window::room_tab_anywhere(&windows, room_id, None).map(|(_, tab)| tab)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_host_loads_others_ask() {
        assert_eq!(load_for(Question::Ask, true), Load::Now);
        assert_eq!(load_for(Question::OnlyAllowed, true), Load::Now);
        assert_eq!(load_for(Question::Answered, true), Load::Now);
        assert_eq!(load_for(Question::Ask, false), Load::AskFirst);
        assert_eq!(load_for(Question::OnlyAllowed, false), Load::Not);
        assert_eq!(load_for(Question::Answered, false), Load::Now);
    }
}
