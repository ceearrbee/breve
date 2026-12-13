//! Widgets in a tab show above the timeline (pinned), beside it and as a side panel page. Without
//! `web-embed` the surfaces stay hidden and a widget opens in the browser.

#[cfg(feature = "web-embed")]
mod dock;
#[cfg(feature = "web-embed")]
mod strip;

#[cfg(feature = "web-embed")]
use std::cell::RefCell;

use super::*;

/// Side panel page of a docked widget, visible only while a widget is docked.
#[cfg(feature = "web-embed")]
pub(super) const PAGE: &str = "widgets";

#[cfg(feature = "web-embed")]
#[derive(Default)]
pub(crate) struct Docks {
    strip: std::cell::OnceCell<std::rc::Rc<strip::Strip>>,
    pane: std::cell::OnceCell<std::rc::Rc<dock::Dock>>,
    side: std::cell::OnceCell<(std::rc::Rc<dock::Dock>, adw::ViewStackPage)>,
    watch: RefCell<Option<glib::JoinHandle<()>>>,
    // Set while code moves the divider above the timeline, to tell it from a user drag.
    placing: std::cell::Cell<bool>,
    save_height: RefCell<Option<glib::SourceId>>,
    room_height: std::cell::Cell<Option<u32>>,
}

impl RoomTab {
    #[cfg_attr(
        not(feature = "web-embed"),
        expect(clippy::unused_self, reason = "no web view in this build")
    )]
    pub(super) fn setup_widget_surfaces(&self) {
        #[cfg(feature = "web-embed")]
        self.build_widget_surfaces();
    }

    /// Reads the pinned widgets of `room`, and again whenever its widget state changes.
    #[cfg_attr(
        not(feature = "web-embed"),
        expect(clippy::unused_self, reason = "no web view in this build")
    )]
    pub(super) fn watch_widgets(&self, room: &RoomObject) {
        #[cfg(feature = "web-embed")]
        if let Some(room) = room.room() {
            self.follow_widget_state(room);
        }
        #[cfg(not(feature = "web-embed"))]
        let _ = room;
    }

    /// Called when the tab closes or shows another room. Ends each docked view.
    #[cfg_attr(
        not(feature = "web-embed"),
        expect(clippy::unused_self, reason = "no web view in this build")
    )]
    pub(super) fn stop_widgets(&self) {
        #[cfg(feature = "web-embed")]
        {
            let docks = &self.imp().widget_docks;
            if let Some(watch) = docks.watch.take() {
                watch.abort();
            }
            if let Some(strip) = docks.strip.get() {
                strip.end();
            }
            if let Some(pane) = docks.pane.get() {
                pane.end();
            }
            if let Some((side, _)) = docks.side.get() {
                side.end();
            }
        }
    }
}

#[cfg(feature = "web-embed")]
impl RoomTab {
    fn build_widget_surfaces(&self) {
        let imp = self.imp();
        let docks = &imp.widget_docks;
        let strip = strip::Strip::new(&imp.widget_strip);
        strip.on_change(weak!(self as tab, move |any| tab.show_strip(any)));
        let _ = docks.strip.set(strip);
        imp.widget_strip.connect_map(weak!(self as tab, move |_| {
            glib::idle_add_local_once(move || tab.place_strip());
        }));

        let pane = dock::Dock::new();
        imp.widget_pane.append(pane.widget());
        pane.on_empty(weak!(self as tab, move || tab
            .imp()
            .widget_pane
            .set_visible(false)));
        let _ = docks.pane.set(pane);

        let side = dock::Dock::new();
        let side_page = imp.side_stack.add_titled_with_icon(
            side.widget(),
            Some(PAGE),
            &gettextrs::gettext("Widgets"),
            "application-x-addon-symbolic",
        );
        side_page.set_visible(false);
        side.on_empty(weak!(self as tab, move || tab.hide_side_widget()));
        let _ = docks.side.set((side, side_page));

        imp.widget_strip_split
            .connect_position_notify(weak!(self as tab, move |_| tab.keep_strip_height()));
    }

    fn follow_widget_state(&self, room: matrix_sdk::Room) {
        let weak = self.downgrade();
        let watch = glib::spawn_future_local(async move {
            let (_guard, mut changes) = crate::matrix::watch_widget_state(&room);
            loop {
                let read = room.clone();
                let read = crate::support::runtime::spawn_tokio(async move {
                    let widgets = crate::matrix::load_room_widgets(&read).await;
                    let layout = crate::matrix::load_room_layout(&read).await;
                    let encrypted = crate::matrix::encryption_of(&read).await != Some(false);
                    (widgets, layout, encrypted)
                })
                .await;
                let Some(tab) = weak.upgrade() else {
                    return;
                };
                if let Ok((Ok(widgets), Ok(layout), encrypted)) = read {
                    tab.show_pinned(&room, encrypted, &widgets, &layout);
                }
                drop(tab);
                if changes.recv().await.is_none() {
                    return;
                }
            }
        });
        if let Some(old) = self.imp().widget_docks.watch.replace(Some(watch)) {
            old.abort();
        }
    }

    fn show_pinned(
        &self,
        room: &matrix_sdk::Room,
        encrypted: bool,
        widgets: &[crate::matrix::RoomWidget],
        layout: &crate::matrix::WidgetLayout,
    ) {
        let top = layout.top();
        let pinned: Vec<crate::matrix::RoomWidget> = top
            .iter()
            .filter_map(|key| widgets.iter().find(|widget| widget.state_key == *key))
            .take(strip::MAX_STRIP)
            .cloned()
            .collect();
        let docks = &self.imp().widget_docks;
        docks.room_height.set(layout.top_height());
        if let Some(strip) = docks.strip.get() {
            strip.set_pinned(room.clone(), encrypted, pinned);
        }
    }

    fn show_strip(&self, any: bool) {
        let imp = self.imp();
        let shown = any && crate::settings::WIDGET_OPEN_EXTERNAL.get();
        if imp.widget_strip.is_visible() == shown {
            return;
        }
        imp.widget_strip.set_visible(shown);
        if shown {
            self.place_strip();
        }
    }

    // Sets the strip height to the share the user kept, else the room's. Before the tab has a
    // height, the strip's map handler applies it.
    fn place_strip(&self) {
        let imp = self.imp();
        let tab_height = imp.widget_strip_split.height();
        if tab_height <= 0 {
            return;
        }
        let kept = crate::settings::widget_strip_height(&self.room_id());
        let height = crate::domain::widget_surface::strip_height(
            kept,
            imp.widget_docks.room_height.get(),
            tab_height,
        );
        imp.widget_docks.placing.set(true);
        imp.widget_strip_split.set_position(height);
        imp.widget_docks.placing.set(false);
    }

    fn keep_strip_height(&self) {
        let imp = self.imp();
        let docks = &imp.widget_docks;
        if docks.placing.get() || !imp.widget_strip.is_visible() || !imp.widget_strip.is_mapped() {
            return;
        }
        if let Some(old) = docks.save_height.take() {
            old.remove();
        }
        let source = glib::timeout_add_local_once(
            std::time::Duration::from_millis(500),
            weak!(self as tab, move || {
                let imp = tab.imp();
                imp.widget_docks.save_height.take();
                let split = &imp.widget_strip_split;
                if let Some(percent) =
                    crate::domain::widget_surface::strip_percent(split.position(), split.height())
                {
                    crate::settings::set_widget_strip_height(&tab.room_id(), percent);
                }
            }),
        );
        docks.save_height.replace(Some(source));
    }

    fn hide_side_widget(&self) {
        let imp = self.imp();
        let Some((_, page)) = imp.widget_docks.side.get() else {
            return;
        };
        page.set_visible(false);
        self.update_side_labels();
        if imp.side_stack.visible_child_name().as_deref() == Some(PAGE) {
            imp.side_stack.set_visible_child_name("participants");
            self.close_side_panel();
        }
    }

    pub(crate) fn dock_widget(
        &self,
        surface: crate::domain::widget_surface::Surface,
        widget: &crate::matrix::RoomWidget,
        host: &std::rc::Rc<crate::widgets_embed::WidgetHost>,
    ) {
        use crate::domain::widget_surface::Surface;
        let imp = self.imp();
        let docks = &imp.widget_docks;
        match surface {
            Surface::Strip => {
                if let Some(strip) = docks.strip.get() {
                    strip.add_local(widget, host);
                }
            }
            Surface::Pane => {
                if let Some(pane) = docks.pane.get() {
                    imp.widget_pane.set_visible(true);
                    pane.show(host);
                    let width = imp.widget_pane_split.width();
                    if width > 0 {
                        imp.widget_pane_split.set_position(width * 3 / 5);
                    }
                }
            }
            Surface::SideTab => {
                if let Some((side, page)) = docks.side.get() {
                    page.set_visible(true);
                    self.update_side_labels();
                    side.show(host);
                    self.open_side_panel_at(PAGE);
                }
            }
            Surface::Window => crate::widgets_embed::host_in_window(self, host),
        }
    }
}
