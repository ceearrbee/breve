//! Text zoom of one conversation, a multiplier on the app's text size. Ctrl+plus, Ctrl+minus,
//! Ctrl+0, pinch and Ctrl+scroll change it.

use std::cell::RefCell;
use std::collections::HashMap;

use super::*;

thread_local! {
    // How many times each room's zoom was set outside a step, by a reset or Room Settings. A step
    // in another view that began earlier neither applies nor saves.
    static RESETS: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new());
}

fn resets_of(room_id: &str) -> u64 {
    RESETS.with(|resets| resets.borrow().get(room_id).copied().unwrap_or(0))
}

fn count_reset(room_id: &str) -> u64 {
    RESETS.with(|resets| {
        let mut resets = resets.borrow_mut();
        let count = resets.entry(room_id.to_owned()).or_insert(0);
        *count += 1;
        *count
    })
}

impl RoomTab {
    fn zoom_step_is_stale(&self) -> bool {
        self.imp().zoom_epoch.get() != resets_of(&self.room_id())
    }

    fn drop_stale_zoom_step(&self) {
        let imp = self.imp();
        imp.pending_zoom.set(0.0);
        if let Some(id) = imp.zoom_timer.borrow_mut().take() {
            id.remove();
        }
        imp.zoom_epoch.set(resets_of(&self.room_id()));
        let scale = self.zoom_now();
        self.set_avatar_zoom(scale);
        self.show_zoom(scale);
    }

    // False after a reset outdated the step, which it drops before showing the stored zoom.
    fn live_zoom_step(&self) -> bool {
        let stale = self.zoom_step_is_stale();
        if stale {
            self.drop_stale_zoom_step();
        }
        !stale
    }

    pub(super) fn setup_zoom(&self) {
        let room_id = self.room_id();
        if room_id.is_empty() {
            return;
        }
        let class = crate::appearance::room_zoom_class(&room_id);
        self.imp().chat_view.add_css_class(&class);
        self.imp().thread_chat.add_css_class(&class);
        let scale = crate::settings::room_text_scale(&room_id).unwrap_or(1.0);
        crate::appearance::set_room_zoom(&class, scale);
        self.set_avatar_zoom(scale);
        self.show_zoom(scale);

        // The capture phase makes the shortcuts work in the composer too.
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        controller.connect_key_pressed(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                if !mods.contains(gtk::gdk::ModifierType::CONTROL_MASK) {
                    return glib::Propagation::Proceed;
                }
                match crate::appearance::zoom_key(key) {
                    Some(crate::appearance::ZoomKey::In) => {
                        tab.adjust_zoom(crate::appearance::ZOOM_STEP);
                    }
                    Some(crate::appearance::ZoomKey::Out) => {
                        tab.adjust_zoom(-crate::appearance::ZOOM_STEP);
                    }
                    // The room's zoom first. At 100% it is the size of the app.
                    Some(crate::appearance::ZoomKey::Reset) => {
                        if crate::appearance::zoom_actions(tab.zoom_now()).reset {
                            tab.reset_zoom();
                        } else {
                            crate::appearance::reset_app_text_scale();
                        }
                    }
                    None => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        self.add_controller(controller);

        // Outside the timeline, the window's handler zooms the whole app.
        self.install_zoom_scroll(&*self.imp().chat_view);
        self.install_zoom_scroll(&*self.imp().thread_chat);
        self.install_zoom_pinch(&*self.imp().chat_view);
        self.install_zoom_pinch(&*self.imp().thread_chat);
    }

    pub(super) fn install_zoom_pinch(&self, widget: &impl IsA<gtk::Widget>) {
        let gesture = gtk::GestureZoom::new();
        let start = std::rc::Rc::new(std::cell::Cell::new(1.0));
        gesture.connect_begin(glib::clone!(
            #[strong]
            start,
            #[weak(rename_to = tab)]
            self,
            move |_, _| start.set(tab.zoom_now())
        ));
        gesture.connect_scale_changed(glib::clone!(
            #[strong]
            start,
            #[weak(rename_to = tab)]
            self,
            move |_, scale| {
                let wanted = crate::appearance::clamp_room_scale(start.get() * scale);
                tab.adjust_zoom(wanted - tab.zoom_now());
            }
        ));
        widget.add_controller(gesture);
    }

    pub(super) fn zoom_now(&self) -> f64 {
        let pending = self.imp().pending_zoom.get();
        if pending > 0.0 && !self.zoom_step_is_stale() {
            return pending;
        }
        crate::settings::room_text_scale(&self.room_id()).unwrap_or(1.0)
    }

    /// Uses the bubble phase. A capture handler can claim the event sequence.
    pub(super) fn install_zoom_scroll(&self, widget: &impl IsA<gtk::Widget>) {
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        // A touchpad sends many small deltas, so add them to get one step per notch.
        let accum = std::rc::Rc::new(std::cell::Cell::new(0.0));
        scroll.connect_scroll(glib::clone!(
            #[weak(rename_to = tab)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, _dx, dy| {
                if !controller
                    .current_event_state()
                    .contains(gtk::gdk::ModifierType::CONTROL_MASK)
                {
                    return glib::Propagation::Proceed;
                }
                crate::appearance::accumulate_zoom_scroll(&accum, dy, controller.unit(), |delta| {
                    tab.adjust_zoom(delta);
                });
                glib::Propagation::Stop
            }
        ));
        widget.add_controller(scroll);
    }

    pub(super) fn adjust_zoom(&self, delta: f64) {
        // Drop a stale step first, so this one starts from the stored zoom.
        self.live_zoom_step();
        let imp = self.imp();
        let scale = crate::appearance::clamp_room_scale(self.zoom_now() + delta);
        imp.pending_zoom.set(scale);

        // Apply the style on the next idle, after the scroll event and before the next frame. This
        // prevents a re-entrant layout and gives one change per frame.
        if imp.zoom_timer.borrow().is_none() {
            let id =
                glib::idle_add_local_once(weak!(self as tab, move || tab.apply_pending_zoom()));
            imp.zoom_timer.replace(Some(id));
        }

        let persist = imp.zoom_persist.get_or_init(|| {
            let tab = self.downgrade();
            Box::new(crate::support::debounce::settle_kept(
                crate::appearance::ZOOM_SAVE_AFTER_MS,
                move || {
                    if let Some(tab) = tab.upgrade() {
                        tab.persist_zoom();
                    }
                },
            ))
        });
        persist();
    }

    fn apply_pending_zoom(&self) {
        let imp = self.imp();
        imp.zoom_timer.borrow_mut().take();
        if !self.live_zoom_step() {
            return;
        }
        let class = crate::appearance::room_zoom_class(&self.room_id());
        let focused = self
            .root()
            .and_downcast::<gtk::Window>()
            .and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
        crate::appearance::set_room_zoom(&class, imp.pending_zoom.get());
        self.show_zoom(imp.pending_zoom.get());
        if let Some(widget) = focused {
            widget.grab_focus();
        }
    }

    fn persist_zoom(&self) {
        if !self.live_zoom_step() {
            return;
        }
        let scale = self.imp().pending_zoom.get();
        if scale <= 0.0 {
            return;
        }
        crate::settings::set_room_text_scale(&self.room_id(), Some(scale));
        self.set_avatar_zoom(scale);
        // The setting stores it now. Another view of the room can change it, so the next step
        // starts from the stored value.
        if self.imp().zoom_timer.borrow().is_none() {
            self.imp().pending_zoom.set(0.0);
        }
    }

    pub(super) fn reset_zoom(&self) {
        let imp = self.imp();
        // Zero means no zoom is pending. A step waiting to apply or save then can't undo the
        // reset, and the next step doesn't start from that step's target.
        imp.pending_zoom.set(0.0);
        let timer = imp.zoom_timer.borrow_mut().take();
        if let Some(id) = timer {
            id.remove();
        }
        let room_id = self.room_id();
        imp.zoom_epoch.set(count_reset(&room_id));
        let class = crate::appearance::room_zoom_class(&room_id);
        crate::settings::set_room_text_scale(&room_id, None);
        crate::appearance::set_room_zoom(&class, 1.0);
        self.set_avatar_zoom(1.0);
        self.show_zoom(1.0);
    }

    /// The caller saved the scale, so this tab has no pending step.
    pub(crate) fn apply_zoom(&self, scale: f64) {
        let scale = crate::appearance::clamp_room_scale(scale);
        let room_id = self.room_id();
        self.imp().zoom_epoch.set(count_reset(&room_id));
        let class = crate::appearance::room_zoom_class(&room_id);
        crate::appearance::set_room_zoom(&class, scale);
        let timer = self.imp().zoom_timer.borrow_mut().take();
        if let Some(id) = timer {
            id.remove();
        }
        self.imp().pending_zoom.set(0.0);
        self.set_avatar_zoom(scale);
        self.show_zoom(scale);
    }

    pub(super) fn zoom_in(&self) {
        self.adjust_zoom(crate::appearance::ZOOM_STEP);
    }

    pub(super) fn zoom_out(&self) {
        self.adjust_zoom(-crate::appearance::ZOOM_STEP);
    }

    pub(super) fn build_zoom_row(&self) {
        let imp = self.imp();
        let Some(popover) = imp
            .header_overflow
            .popover()
            .and_downcast::<gtk::PopoverMenu>()
        else {
            return;
        };
        let step = |icon: &str, action: &str, label: &str| {
            let button = gtk::Button::builder()
                .icon_name(icon)
                .action_name(action)
                .tooltip_text(label)
                .css_classes(["flat"])
                .build();
            button.update_property(&[gtk::accessible::Property::Label(label)]);
            button
        };
        let reset = gtk::Button::builder()
            .label(crate::appearance::zoom_label(1.0))
            .action_name("room.zoom-reset")
            .tooltip_text(gettextrs::gettext("Reset zoom"))
            .hexpand(true)
            .css_classes(["flat", "numeric"])
            .build();
        let row = gtk::Box::builder()
            .spacing(12)
            .margin_start(18)
            .margin_end(18)
            .css_classes(["zoom-row"])
            .build();
        row.append(&step(
            "zoom-out-symbolic",
            "room.zoom-out",
            &gettextrs::gettext("Zoom out"),
        ));
        row.append(&reset);
        row.append(&step(
            "zoom-in-symbolic",
            "room.zoom-in",
            &gettextrs::gettext("Zoom in"),
        ));
        popover.add_child(&row, "zoom");
        let _ = imp.zoom_menu_label.set(reset);
        self.show_zoom(1.0);
    }

    pub(super) fn show_zoom(&self, zoom: f64) {
        let imp = self.imp();
        if let Some(label) = imp.zoom_menu_label.get() {
            let shown = crate::appearance::zoom_label(zoom);
            label.set_label(&shown);
            // The label is only the percentage. The name says what a press does.
            label.update_property(&[gtk::accessible::Property::Label(&reset_zoom_name(&shown))]);
        }
        let Some(actions) = imp.room_actions.get() else {
            return;
        };
        let enabled = crate::appearance::zoom_actions(zoom);
        for (name, on) in [
            ("zoom-out", enabled.zoom_out),
            ("zoom-reset", enabled.reset),
            ("zoom-in", enabled.zoom_in),
        ] {
            if let Some(action) = crate::support::actions::simple_action(actions, name) {
                action.set_enabled(on);
            }
        }
    }

    fn set_avatar_zoom(&self, zoom: f64) {
        self.imp().chat_view.set_avatar_zoom(zoom);
        self.imp().thread_chat.set_avatar_zoom(zoom);
    }
}
pub(super) fn reset_zoom_name(shown: &str) -> String {
    gettextrs::gettext("Reset zoom. The current zoom is {zoom}.").replace("{zoom}", shown)
}
