//! Files and Widgets is one browser dialog per room, with a Files and a Widgets tab. Escape and
//! Ctrl+W close it. A tab reads the room the first time it shows.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{Action, FileTarget, RoomFilesView};
use crate::room_widgets::RoomWidgetsView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Files,
    Widgets,
}

impl Tab {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Widgets => "widgets",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [Self::Files, Self::Widgets]
            .into_iter()
            .find(|tab| tab.name() == name)
    }
}

// A tab reads once, on its first show. The Widgets tab then doesn't scan the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Loaded {
    files: bool,
    widgets: bool,
}

impl Loaded {
    fn first_show(&mut self, tab: Tab) -> bool {
        let seen = match tab {
            Tab::Files => &mut self.files,
            Tab::Widgets => &mut self.widgets,
        };
        !std::mem::replace(seen, true)
    }
}

/// `on_action` runs for a request to go back to the conversation from a file.
pub(crate) fn present(
    parent: &impl IsA<gtk::Widget>,
    room: matrix_sdk::Room,
    room_name: &str,
    on_action: impl Fn(Action, FileTarget) + 'static,
) {
    build(room, room_name, Tab::Files, on_action).present(Some(parent.as_ref()));
}

pub(crate) fn present_widgets(
    parent: &impl IsA<gtk::Widget>,
    room: matrix_sdk::Room,
    room_name: &str,
    on_action: impl Fn(Action, FileTarget) + 'static,
) {
    build(room, room_name, Tab::Widgets, on_action).present(Some(parent.as_ref()));
}

fn build(
    room: matrix_sdk::Room,
    room_name: &str,
    tab: Tab,
    on_action: impl Fn(Action, FileTarget) + 'static,
) -> adw::Dialog {
    let files = RoomFilesView::default();
    let widgets = RoomWidgetsView::default();
    let stack = adw::ViewStack::new();
    stack.add_titled_with_icon(
        &files,
        Some(Tab::Files.name()),
        &gettextrs::gettext("Files"),
        "folder-symbolic",
    );
    stack.add_titled_with_icon(
        &widgets,
        Some(Tab::Widgets.name()),
        &gettextrs::gettext("Widgets"),
        "view-grid-symbolic",
    );
    let switcher = adw::InlineViewSwitcher::builder().stack(&stack).build();
    switcher
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Files or widgets",
        ))]);
    let title = gettextrs::gettext("Files and Widgets");
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(&title, room_name)));
    header.pack_start(&switcher);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&stack));
    // A toast shows over the dialog instead of behind it on the chat window.
    let overlay = adw::ToastOverlay::new();
    overlay.set_child(Some(&toolbar));
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(crate::support::dialog::BROWSER_WIDTH)
        .content_height(660)
        .child(&overlay)
        .build();
    for breakpoint in files.narrow_breakpoints() {
        dialog.add_breakpoint(breakpoint);
    }
    dialog.add_breakpoint(icons_breakpoint(&switcher));
    files
        .imp()
        .on_action
        .replace(Some(Rc::new(closing(&dialog, on_action))));
    // Select the tab first, so that only the requested tab reads its room.
    stack.set_visible_child_name(tab.name());
    connect_tabs(&stack, &files, &widgets, room, room_name);
    connect_tips(&stack, &switcher);
    if tab == Tab::Files {
        dialog.set_focus(Some(&*files.imp().search_entry));
    }
    crate::support::dialog::close_on_ctrl_w(&dialog);
    dialog
}

// Each conversation action goes back to the chat and closes the dialog. The view lives inside the
// dialog, so a strong dialog reference here would be a cycle.
fn closing(
    dialog: &adw::Dialog,
    on_action: impl Fn(Action, FileTarget) + 'static,
) -> impl Fn(Action, FileTarget) + 'static {
    let dialog = dialog.downgrade();
    move |action, target| {
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
        on_action(action, target);
    }
}

fn connect_tabs(
    stack: &adw::ViewStack,
    files: &RoomFilesView,
    widgets: &RoomWidgetsView,
    room: matrix_sdk::Room,
    room_name: &str,
) {
    let loaded = Rc::new(Cell::new(Loaded::default()));
    let (files, widgets) = (files.downgrade(), widgets.downgrade());
    let room_name = room_name.to_owned();
    let load = move |tab: Tab| {
        let mut now = loaded.get();
        let first = now.first_show(tab);
        loaded.set(now);
        if !first {
            return;
        }
        match tab {
            Tab::Files => {
                if let Some(files) = files.upgrade() {
                    files.open(room.clone());
                }
            }
            Tab::Widgets => {
                if let Some(widgets) = widgets.upgrade() {
                    widgets.open(room.clone(), &room_name);
                }
            }
        }
    };
    let shown = move |stack: &adw::ViewStack| {
        if let Some(tab) = stack
            .visible_child_name()
            .as_deref()
            .and_then(Tab::from_name)
        {
            load(tab);
        }
    };
    shown(stack);
    stack.connect_visible_child_name_notify(shown);
}

fn tip_of(tab: Tab) -> Option<crate::onboarding::state::TipId> {
    match tab {
        Tab::Widgets => Some(crate::onboarding::state::TipId::WidgetsPanel),
        Tab::Files => None,
    }
}

fn connect_tips(stack: &adw::ViewStack, switcher: &adw::InlineViewSwitcher) {
    let switcher = switcher.downgrade();
    let shown = move |stack: &adw::ViewStack| {
        let tip = stack
            .visible_child_name()
            .as_deref()
            .and_then(Tab::from_name)
            .and_then(tip_of);
        if let (Some(tip), Some(switcher)) = (tip, switcher.upgrade()) {
            crate::onboarding::tips::maybe_show_on_map(tip, switcher.upcast_ref());
        }
    };
    shown(stack);
    stack.connect_visible_child_name_notify(shown);
}

// Below 500 sp the tabs show icons. The title keeps its room name.
fn icons_breakpoint(switcher: &adw::InlineViewSwitcher) -> adw::Breakpoint {
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        500.0,
        adw::LengthUnit::Sp,
    ));
    breakpoint.add_setter(
        switcher,
        "display-mode",
        Some(&adw::InlineViewSwitcherDisplayMode::Icons.to_value()),
    );
    breakpoint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_tab_shows_widgets_tip() {
        assert_eq!(
            tip_of(Tab::Widgets),
            Some(crate::onboarding::state::TipId::WidgetsPanel)
        );
        assert_eq!(tip_of(Tab::Files), None);
    }

    #[test]
    fn each_tab_found_by_name() {
        for tab in [Tab::Files, Tab::Widgets] {
            assert_eq!(Tab::from_name(tab.name()), Some(tab));
        }
    }

    #[test]
    fn unknown_page_name_no_tab() {
        assert_eq!(Tab::from_name(""), None);
        assert_eq!(Tab::from_name("Files"), None, "names are exact");
        assert_eq!(Tab::from_name("members"), None);
    }

    #[test]
    fn tab_loads_on_first_show() {
        let mut loaded = Loaded::default();
        assert!(loaded.first_show(Tab::Widgets));
        assert!(
            !loaded.first_show(Tab::Widgets),
            "second show reads nothing"
        );
        assert!(loaded.first_show(Tab::Files), "tabs load apart");
        assert!(!loaded.first_show(Tab::Files));
    }
}
