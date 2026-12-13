//! The widgets of one pane are a tab view with its strip and bars.
//! A stack shows Home over the tabs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::super::{home_page, MatrixClientWindow};
use crate::window::panes::PaneId;

pub(super) const ACTIVE: &str = "pane-active";

#[derive(Debug)]
pub(crate) struct PaneParts {
    pub(crate) id: PaneId,
    pub(crate) view: adw::TabView,
    pub(crate) bar: adw::TabBar,
    pub(crate) overview: adw::TabOverview,
    pub(crate) stack: gtk::Stack,
    pub(super) overlay: gtk::Overlay,
    pub(super) hint: gtk::Box,
    pub(crate) header: Option<Rc<crate::chat_window::header::PaneHeader>>,
    /// The page that left the view last, and whether it was closed. A page that left without
    /// closing and has no window is being dragged.
    pub(super) last_detached: RefCell<Option<(glib::WeakRef<adw::TabPage>, bool)>>,
    pub(super) closing: Cell<bool>,
}

impl PaneParts {
    pub(crate) fn is_showing_home(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some(home_page::HOME)
    }

    /// Home or a space page covers the tabs and the tab strip is hidden.
    pub(crate) fn covers_tabs(&self) -> bool {
        self.stack.visible_child_name().as_deref() != Some(home_page::TABS)
    }

    pub(super) fn page_in_drag(&self) -> Option<adw::TabPage> {
        let held = self.last_detached.borrow().clone();
        let (page, closed) = held?;
        let page = page.upgrade()?;
        (!closed && page.child().root().is_none()).then_some(page)
    }
}

impl MatrixClientWindow {
    pub(super) fn build_pane(&self, id: PaneId) -> Rc<PaneParts> {
        let view = adw::TabView::new();
        view.set_vexpand(true);
        crate::chat_window::ask_before_closing_recording(&view);
        crate::chat_window::stop_detached_tabs(&view);
        crate::chat_window::remember_closed_tabs(&view);
        // Tabs take the width of their names and two docked rooms don't read as a split.
        let bar = adw::TabBar::builder()
            .view(&view)
            .expand_tabs(false)
            .build();
        bar.set_visible(super::super::bar_visible(
            crate::settings::chat_navigation(),
            0,
            false,
        ));
        // The docked strip is narrow and needs the shrink threshold too.
        crate::chat_window::install_tab_density(&bar, &view);
        // Buddy-list navigation hides only the strip. A pane is built and removed as rooms dock
        // and undock, so the listener lives on the strip.
        crate::support::widgets::settings_listener_for(
            &bar,
            "chat-navigation",
            crate::settings::CHAT_NAVIGATION_KEYS,
            weak!(self as window, move |_| {
                window.refresh_strip();
                window.mark_active_pane();
            }),
        );
        let overview = adw::TabOverview::new();
        bar.set_end_action_widget(Some(&crate::chat_window::tab_total::all_tabs_button(
            &view, &overview,
        )));
        let host = adw::ToolbarView::new();
        let header = crate::chat_window::header::PaneHeader::follow(&view);
        // The window bar is hidden while a conversation is docked and each pane shows the
        // connection state itself.
        header.add_status(&crate::shell::connection::chip());
        host.add_top_bar(header.widget());
        header.host_tabs(&host, &bar);
        let header = Some(header);
        let stack = gtk::Stack::new();
        stack.add_named(&view, Some(home_page::TABS));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&stack));
        let hint = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        hint.add_css_class("pane-drop-hint");
        hint.set_can_target(false);
        hint.set_visible(false);
        overlay.add_overlay(&hint);
        host.set_content(Some(&overlay));
        overview.set_view(Some(&view));
        overview.set_enable_new_tab(false);
        // The window bar has the window controls and the overview has none.
        overview.set_show_start_title_buttons(false);
        overview.set_show_end_title_buttons(false);
        crate::chat_window::bind_tab_search(&overview);
        overview.set_child(Some(&host));
        overview.add_css_class("split-pane");
        let parts = Rc::new(PaneParts {
            id,
            view,
            bar,
            overview,
            stack,
            overlay,
            hint,
            header,
            last_detached: RefCell::new(None),
            closing: Cell::new(false),
        });
        self.install_pane_menu(&parts);
        self.watch_pane_pages(&parts);
        self.follow_pane_focus(&parts);
        self.accept_tab_drops(&parts);
        parts
    }

    fn watch_pane_pages(&self, parts: &Rc<PaneParts>) {
        let id = parts.id;
        let view = &parts.view;
        view.connect_close_page(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _| {
                if let Some(parts) = window.pane_parts(id) {
                    parts.closing.set(true);
                }
                glib::Propagation::Proceed
            }
        ));
        view.connect_page_detached(weak!(self as window, move |_, page, _| {
            if let Some(parts) = window.pane_parts(id) {
                let closed = parts.closing.replace(false);
                parts
                    .last_detached
                    .replace(Some((page.downgrade(), closed)));
            }
        }));
        view.connect_page_attached(weak!(self as window, move |_, _, _| {
            // A dropped tab is selected after the signal, not by the user.
            crate::chat_window::hold_selects_to_idle();
            window.settle_panes_later();
        }));
        view.connect_n_pages_notify(weak!(self as window, move |view| window
            .pane_pages_changed(id, view)));
        // A selection behind Home stays behind it. Only raising a room shows the tabs.
        view.connect_selected_page_notify(weak!(self as window, move |view| {
            // A tab switch by the user counts as an open. A drag to another window doesn't.
            // A selection made by an open isn't a switch by the user.
            let by_reader = crate::support::generation::tab_switched(
                crate::support::generation::switch_counts(
                    view.selected_page().is_some(),
                    view.is_transferring_page(),
                ),
            );
            if let Some(tab) = view
                .selected_page()
                .and_then(|page| page.child().downcast::<crate::room_tab::RoomTab>().ok())
            {
                tab.on_shown();
                if by_reader {
                    tab.focus_composer_when_ready();
                }
            }
            crate::chat_window::notify_open_rooms_changed(&window);
            window.refresh_strip();
            window.refresh_pane_actions();
        }));
        // A torn-off tab goes to its own chat window, and a tab dropped on a pane goes to that pane
        // (`drop.rs`).
        view.connect_create_window(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            None,
            move |_| window.dropped_tab_view()
        ));
    }

    pub(super) fn pane_pages_changed(&self, id: PaneId, view: &adw::TabView) {
        // A pane that closes hands over its tabs after it has left the tree.
        let Some(parts) = self.pane_parts(id) else {
            return;
        };
        crate::chat_window::notify_open_rooms_changed(self);
        self.refresh_strip();
        self.refresh_pane_actions();
        if self.pane_count() > 1 {
            if view.n_pages() == 0 {
                self.settle_panes_later();
            }
            return;
        }
        // The sole tab in a drag. The drop decides and nothing collapses mid-drag.
        if view.n_pages() == 0 {
            if let Some(page) = parts.page_in_drag() {
                self.settle_after_drop(&page);
                return;
            }
        }
        let home_page =
            crate::settings::layout_toggles().home_surface && !self.imp().closing_session.get();
        match super::super::pane_action(home_page, crate::chat_window::tab_count_in(view)) {
            super::super::PaneAction::Stay => {}
            super::super::PaneAction::ShowHome => self.select_home(),
            super::super::PaneAction::Collapse => self.collapse_embedded_panel(),
        }
    }

    fn follow_pane_focus(&self, parts: &Rc<PaneParts>) {
        let id = parts.id;
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(weak!(self as window, move |_| window.focus_pane(id)));
        parts.overview.add_controller(focus);
        let click = gtk::GestureClick::new();
        click.set_button(0);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(weak!(self as window, move |_, _, _, _| window.focus_pane(id)));
        parts.overview.add_controller(click);
    }
}
