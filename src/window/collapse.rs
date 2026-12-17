//! Buddy list collapse stages, driven by the narrow breakpoint, divider drags, window-edge
//! resizes and the icon strip toggle. See `crate::roster::collapse`.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{MatrixClientWindow, NARROW_WIDTH};
use crate::domain::layout::Collapse;

const COLLAPSE_GLIDE_MS: u32 = 200;

impl MatrixClientWindow {
    /// Below `NARROW_WIDTH` the buddy list collapses to the icon strip, and a wider window restores
    /// the user's choice. It never keeps a collapse. Reads `auto-scale-to-window` when it fires.
    pub(super) fn install_narrow_breakpoint(&self) {
        let condition = adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            f64::from(NARROW_WIDTH),
            adw::LengthUnit::Sp,
        );
        let breakpoint = adw::Breakpoint::new(condition);
        breakpoint.connect_apply(weak!(self as window, move |_| window.apply_narrow(true)));
        breakpoint.connect_unapply(weak!(self as window, move |_| window.apply_narrow(false)));
        self.add_breakpoint(breakpoint);
    }

    /// Lets the window shrink to the icon strip by giving a hidden buddy list no minimum size.
    /// With no pane docked, dragging the window edge acts as the drag, on the same ranges. The
    /// icon strip is the minimum width there. Only a docked conversation can remove the buddy
    /// list.
    pub(super) fn offer_the_icon_dock(&self) {
        let roster = self.imp().roster_view.get();
        roster.set_list_collapse_available(true);
        // A saved Away comes back when a pane docks.
        roster.set_collapse_transient(crate::settings::roster_collapse().at_least_icon_strip());
        self.connect_default_width_notify(MatrixClientWindow::snap_roster_edge);
    }

    // Never writes or undoes the user's choice. Does nothing while a pane is docked.
    fn snap_roster_edge(&self) {
        let imp = self.imp();
        if imp.panes.borrow().is_some() {
            return;
        }
        // Before the first allocation the width is zero, which is inside every range.
        let width = self.width();
        if width <= 0 || !self.is_mapped() {
            return;
        }
        let roster = imp.roster_view.get();
        let collapse = roster.collapse();
        let wanted =
            crate::domain::layout::snap_collapse(width, roster.collapse_widths(), collapse)
                .at_least_icon_strip();
        if wanted == collapse
            || (wanted == Collapse::List && crate::settings::SIDEBAR_COLLAPSED.get())
        {
            return;
        }
        roster.set_collapse_transient(wanted);
    }

    /// Onboarding pointers don't run here. Their targets collapse away.
    pub(crate) fn narrow(&self) -> bool {
        self.imp().narrow.get()
    }

    pub(super) fn apply_narrow(&self, narrow: bool) {
        self.imp().narrow.set(narrow);
        let auto_scale = crate::settings::layout_toggles().auto_scale;
        let mut collapse = crate::domain::layout::collapse_for_width(
            crate::settings::roster_collapse(),
            narrow,
            auto_scale,
        );
        // With no pane docked, a hidden buddy list leaves the window empty.
        if self.pane().is_none() {
            collapse = collapse.at_least_icon_strip();
        }
        self.imp().roster_view.set_collapse_transient(collapse);
    }

    pub(super) fn setup_split_collapse(&self) {
        let imp = self.imp();
        let roster = imp.roster_view.get();
        imp.session_split
            .set_position(crate::settings::ROSTER_WIDTH.get());
        if !imp.split_collapse_wired.replace(true) {
            self.connect_the_split_collapse();
        }
        roster.set_list_collapse_available(true);
        roster.set_collapse(crate::settings::roster_collapse());
    }

    fn connect_the_split_collapse(&self) {
        let imp = self.imp();
        let roster = imp.roster_view.get();
        // Move the divider with the collapse to give the pane the free width. Show the way back
        // to the buddy list when no other control is on screen.
        roster.connect_collapse(weak!(self as window, move |collapse| window
            .follow_the_collapse(collapse)));
        // Debounced write of the width, built once and run once per burst. See
        // `snap_roster_split`.
        let keep_width = crate::support::debounce::coalesce_kept(
            250,
            weak!(self as window, move || {
                let wanted = window.imp().pending_roster_width.get();
                if let Some(width) = width_to_keep(wanted, crate::settings::ROSTER_WIDTH.get()) {
                    crate::settings::ROSTER_WIDTH.set(width);
                }
            }),
        );
        imp.session_split
            .connect_position_notify(weak!(self as window, move |split| window
                .snap_roster_split(split.position(), &keep_width)));
        // `Gtk.Paned` emits no signal at the start or end of a drag. A capture-phase controller
        // reads the press and the release.
        let pointer = gtk::EventControllerLegacy::new();
        pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
        pointer.connect_event(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, event| {
                use gtk::gdk::EventType;
                match event.event_type() {
                    EventType::ButtonPress | EventType::TouchBegin => window.pointer_pressed(),
                    EventType::ButtonRelease | EventType::TouchEnd | EventType::TouchCancel => {
                        window.pointer_released();
                    }
                    // A drag and drop takes the release. The first motion with no button held
                    // ends the press.
                    EventType::MotionNotify
                        if press_was_lost(
                            window.imp().pointer_down.get(),
                            event.modifier_state(),
                        ) =>
                    {
                        window.pointer_released();
                    }
                    _ => {}
                }
                glib::Propagation::Proceed
            }
        ));
        imp.session_split.add_controller(pointer);
    }

    pub(super) fn pointer_pressed(&self) {
        let imp = self.imp();
        imp.pointer_down.set(true);
        if imp.roster_view.get().collapse() == Collapse::IconStrip {
            imp.session_split.set_shrink_start_child(true);
        }
    }

    pub(super) fn pointer_released(&self) {
        self.imp().pointer_down.set(false);
        self.settle_the_drag();
    }

    /// The avatars, which followed the pointer out, glide back to their width. The list and the
    /// names stay where the pointer left them.
    pub(super) fn settle_the_drag(&self) {
        let imp = self.imp();
        let roster = imp.roster_view.get();
        if roster.collapse() != Collapse::IconStrip || self.gliding() {
            return;
        }
        let rest =
            crate::domain::layout::divider_for(Collapse::IconStrip, roster.collapse_widths(), 0);
        if imp.session_split.position() == rest {
            imp.session_split.set_shrink_start_child(false);
        } else {
            self.follow_the_collapse(Collapse::IconStrip);
        }
    }

    // After a toggle the divider glides (a jump looks like a flicker). It jumps with animations
    // off or reduced motion on. After a drag it stops under the pointer.
    fn follow_the_collapse(&self, collapse: Collapse) {
        let imp = self.imp();
        let roster = imp.roster_view.get();
        let widths = roster.collapse_widths();
        imp.show_roster_button
            .set_visible(collapse == Collapse::Away);
        self.refresh_chrome();
        if let Some(previous) = imp.collapse_animation.take() {
            previous.pause();
        }
        // The drag already controls the divider, and a glide would trail the pointer.
        if let Some(pointer) = imp.drag_landing.take() {
            self.land_the_collapse(
                collapse,
                crate::domain::layout::drag_divider(collapse, widths, pointer),
            );
            return;
        }
        let position = crate::domain::layout::divider_for(
            collapse,
            widths,
            crate::settings::ROSTER_WIDTH.get(),
        );
        let from = imp.session_split.position();
        // A pane that is off screen has no distance to animate and no frame clock.
        if !crate::appearance::motion_allowed()
            || !imp.session_split.is_mapped()
            || (position - from).abs() < 1
        {
            self.land_the_collapse(collapse, position);
            return;
        }
        // During the glide, a buddy list narrower than its minimum must be free to shrink. The
        // stage sets the shrink flag again after the divider stops.
        imp.session_split.set_shrink_start_child(true);
        let target = adw::CallbackAnimationTarget::new(weak!(self as window, move |value| {
            #[expect(clippy::cast_possible_truncation)]
            window
                .imp()
                .session_split
                .set_position(value.round() as i32);
        }));
        let animation = adw::TimedAnimation::new(
            &imp.session_split.get(),
            f64::from(from),
            f64::from(position),
            COLLAPSE_GLIDE_MS,
            target,
        );
        animation.set_easing(adw::Easing::EaseOutCubic);
        animation.connect_done(weak!(self as window, move |_| {
            window.imp().collapse_animation.replace(None);
            window.land_the_collapse(collapse, position);
        }));
        imp.collapse_animation.replace(Some(animation.clone()));
        animation.play();
    }

    fn gliding(&self) -> bool {
        self.imp()
            .collapse_animation
            .borrow()
            .as_ref()
            .is_some_and(|animation| animation.state() == adw::AnimationState::Playing)
    }

    // The reveal comes last. A visible column at icon strip width is below its minimum and GTK
    // logs a warning.
    fn land_the_collapse(&self, collapse: Collapse, position: i32) {
        let imp = self.imp();
        imp.snapping.set(true);
        imp.session_split.set_position(position);
        // `Gtk.Paned` stops a drag at a non-shrinking child's minimum. The avatars shrink only
        // while a pointer is down, which lets a drag follow past the icon strip. At rest they keep
        // their minimum, or the pane would push them off the window start.
        let shrink = match collapse {
            Collapse::Away => true,
            Collapse::IconStrip => imp.pointer_down.get(),
            Collapse::List | Collapse::Names => false,
        };
        imp.session_split.set_shrink_start_child(shrink);
        // The reveal moves the divider and runs inside the guard too. Reading it as a drag would
        // collapse the list again.
        imp.roster_view.get().reveal_the_list();
        imp.snapping.set(false);
    }

    /// A drag is the user's choice and persists. `keep_width` is the debounced write of
    /// `roster-width`, 250 ms after a burst starts. A drag fires this handler once a frame.
    pub(super) fn snap_roster_split(&self, position: i32, keep_width: &impl Fn()) {
        let imp = self.imp();
        // The snap and the glide both move the divider, and neither is a drag. The glide is read
        // from the animation, which means a glide that never ends blocks nothing.
        if imp.snapping.get() || self.gliding() {
            return;
        }
        let roster = imp.roster_view.get();
        if !roster.list_collapse_available() {
            return;
        }
        let collapse = roster.collapse();
        let widths = roster.collapse_widths();
        let wanted = crate::domain::layout::snap_collapse(position, widths, collapse);
        if wanted != collapse {
            imp.drag_landing.set(Some(position));
            roster.set_collapse(wanted);
            imp.drag_landing.set(None);
        }
        // A `Gtk.Paned` takes its position from the pointer on each motion event. The list and the
        // names follow it. The avatars and away keep their position, or the pointer would stretch
        // them open. The release ranges bring the list back.
        match roster.collapse() {
            Collapse::List => {
                imp.pending_roster_width.set(position);
                keep_width();
            }
            Collapse::Names => {}
            Collapse::IconStrip | Collapse::Away => self.hold_the_divider(
                position,
                crate::domain::layout::drag_divider(roster.collapse(), widths, position),
            ),
        }
    }

    // A `position` that is already set stays, which settles the divider and avoids a loop. A
    // window too narrow for the mark gets the widest position the pane allows, or the pane
    // moves the divider back on each frame.
    fn hold_the_divider(&self, position: i32, held: i32) {
        let imp = self.imp();
        let held = held.min(imp.session_split.max_position());
        if position == held || (held <= 0 && position <= 0) {
            return;
        }
        imp.snapping.set(true);
        imp.session_split.set_position(held);
        imp.snapping.set(false);
    }
}

fn press_was_lost(pointer_down: bool, state: gtk::gdk::ModifierType) -> bool {
    use gtk::gdk::ModifierType;
    let buttons =
        ModifierType::BUTTON1_MASK | ModifierType::BUTTON2_MASK | ModifierType::BUTTON3_MASK;
    pointer_down && !state.intersects(buttons)
}

fn width_to_keep(wanted: i32, kept: i32) -> Option<i32> {
    (wanted > 0 && wanted != kept).then_some(wanted)
}

#[cfg(test)]
mod tests {
    #[test]
    fn motion_without_button_ends_press() {
        use gtk::gdk::ModifierType;
        assert!(super::press_was_lost(true, ModifierType::empty()));
        assert!(!super::press_was_lost(true, ModifierType::BUTTON1_MASK));
        assert!(!super::press_was_lost(false, ModifierType::empty()));
    }

    use adw::prelude::*;
    use adw::subclass::prelude::*;

    use super::MatrixClientWindow;
    use crate::domain::layout::Collapse;

    fn docked_window() -> MatrixClientWindow {
        let app = crate::test_support::test_app();
        crate::settings::MOTION_ENABLED.set(false);
        let window = MatrixClientWindow::new(&app);
        window.show_session(0);
        window.set_default_size(1200, 800);
        window.present();
        crate::test_support::pump();
        let model = window
            .roster_view()
            .imp()
            .roster
            .get()
            .expect("roster")
            .clone();
        for n in 0..4 {
            let room: crate::models::RoomObject = glib::Object::new();
            room.set_room_id(format!("!r{n}:example.org"));
            room.set_display_name(format!("Room {n}"));
            model.insert_synthetic(&room);
        }
        window.ensure_tab_view();
        crate::test_support::pump();
        window
    }

    fn first_room_row(widget: &gtk::Widget) -> Option<crate::roster::row::RoomRow> {
        if let Some(row) = widget.downcast_ref::<crate::roster::row::RoomRow>() {
            return Some(row.clone());
        }
        let mut child = widget.first_child();
        while let Some(node) = child {
            if let Some(row) = first_room_row(&node) {
                return Some(row);
            }
            child = node.next_sibling();
        }
        None
    }

    #[test]
    fn new_window_keeps_saved_away() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        crate::settings::set_roster_collapse(Collapse::Away);
        let window = MatrixClientWindow::new(&app);
        crate::test_support::pump();
        assert_eq!(window.roster_view().collapse(), Collapse::IconStrip);
        assert_eq!(crate::settings::roster_collapse(), Collapse::Away);
        window.destroy();
        crate::settings::set_roster_collapse(Collapse::List);
    }

    // The list window of the Classic layout is narrow, so the breakpoint fires at every start.
    #[test]
    fn narrow_list_window_never_blank() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        crate::settings::MOTION_ENABLED.set(false);
        crate::settings::HOME_SURFACE.set(false);
        crate::settings::set_roster_collapse(Collapse::Away);
        let window = MatrixClientWindow::new(&app);
        window.show_session(0);
        window.set_default_size(420, 720);
        window.present();
        crate::test_support::pump_for(std::time::Duration::from_millis(150));
        assert!(window.narrow(), "breakpoint applied");
        let roster = window.roster_view();
        let started = (roster.collapse(), roster.imp().icon_strip.is_visible());
        window.destroy();

        let window = docked_window();
        window.roster_view().set_collapse(Collapse::Away);
        window.apply_narrow(true);
        let docked = window.roster_view().collapse();
        window.collapse_embedded_panel();
        window.apply_narrow(false);
        window.apply_narrow(true);
        let undocked = window.roster_view().collapse();
        let saved = crate::settings::roster_collapse();
        window.destroy();
        crate::settings::set_roster_collapse(Collapse::List);

        assert_eq!(started, (Collapse::IconStrip, true), "at start");
        assert_eq!(docked, Collapse::Away, "a docked pane allows it");
        assert_eq!(undocked, Collapse::IconStrip, "after the pane closes");
        assert_eq!(saved, Collapse::Away, "saved choice kept");
    }

    #[test]
    fn last_pane_close_leaves_saved_away() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        // Plain layout: with Home in the pane, closing the last tab shows Home instead.
        crate::settings::HOME_SURFACE.set(false);
        let window = docked_window();
        assert!(window.imp().home.borrow().is_none(), "Home in pane");
        window.roster_view().set_collapse(Collapse::Away);
        crate::test_support::pump();
        window.collapse_embedded_panel();
        crate::test_support::pump();
        assert_ne!(window.roster_view().collapse(), Collapse::Away);
        assert_eq!(crate::settings::roster_collapse(), Collapse::Away);
        window.destroy();
        crate::settings::set_roster_collapse(Collapse::List);
    }

    #[test]
    fn rebuilt_panes_add_no_wiring() {
        skip_without_gtk!();
        let window = docked_window();
        let split = window.imp().session_split.get();
        let controllers = split.observe_controllers().n_items();
        window.setup_split_collapse();
        window.setup_split_collapse();
        assert_eq!(split.observe_controllers().n_items(), controllers);
        window.destroy();
    }

    #[test]
    fn collapse_dresses_rows_it_has() {
        skip_without_gtk!();
        let window = docked_window();
        let roster = window.roster_view();
        let row = first_room_row(roster.upcast_ref()).expect("a room row");
        assert!(row.imp().avatar_frame.get_visible());

        roster.set_collapse(Collapse::Names);
        crate::test_support::pump();
        assert!(row.root().is_some(), "names stage rebuilt rows");
        assert!(!row.imp().avatar_frame.get_visible(), "names kept avatar");
        assert!(row.imp().name_label.get_visible());

        roster.set_collapse(Collapse::IconStrip);
        crate::test_support::pump();
        assert!(row.root().is_some(), "avatars stage rebuilt rows");
        assert!(row.imp().avatar_frame.get_visible());
        assert!(!row.imp().name_label.get_visible(), "avatars kept name");

        roster.set_collapse(Collapse::List);
        crate::test_support::pump();
        assert!(row.root().is_some(), "list rebuilt rows");
        assert!(row.imp().name_label.get_visible());
        assert!(row.imp().time_label.get_visible());
        window.destroy();
    }

    #[test]
    fn drag_collapses_to_names() {
        skip_without_gtk!();
        let window = docked_window();
        let roster = window.roster_view();
        let split = window.imp().session_split.get();
        let min_width = roster.collapse_widths().list_min_width;
        assert!(min_width > 0, "minimum width measured");

        split.set_position(min_width);
        crate::test_support::pump();
        assert_eq!(roster.collapse(), Collapse::Names, "drag didn't fold list");
        assert_eq!(split.position(), min_width, "divider left pointer");
        assert!(
            roster.imp().roster_list.is_visible(),
            "names stage lost column"
        );

        let names = roster.collapse_widths().names_min_width;
        for asked in [min_width - 10, names + 40, min_width + 10] {
            split.set_position(asked);
            crate::test_support::pump();
            assert_eq!(roster.collapse(), Collapse::Names, "{asked} left the names");
            assert_eq!(split.position(), asked, "no follow to {asked}");
        }

        split.set_position(min_width + 200);
        crate::test_support::pump();
        assert_eq!(roster.collapse(), Collapse::List, "list did not return");
        assert_eq!(split.position(), min_width + 200);
        window.destroy();
    }

    #[test]
    fn one_drag_walks_collapse_stages() {
        skip_without_gtk!();
        let window = docked_window();
        let roster = window.roster_view();
        let split = window.imp().session_split.get();
        let widths = roster.collapse_widths();
        assert!(widths.list_min_width > widths.icon_strip && widths.icon_strip > 0);

        split.set_position(widths.list_min_width);
        crate::test_support::pump();
        assert_eq!(roster.collapse(), Collapse::Names);

        let names = roster.collapse_widths().names_min_width;
        split.set_position(names);
        crate::test_support::pump();
        assert_eq!(
            roster.collapse(),
            Collapse::IconStrip,
            "drag stopped at names"
        );
        assert_eq!(split.position(), names, "avatars left pointer");
        let avatars = roster.collapse_widths().icons_min_width;
        assert!(avatars < names);
        assert!(
            !window.imp().show_roster_button.get_visible(),
            "rail has own control"
        );

        split.set_position(avatars - 20);
        crate::test_support::pump();
        assert_eq!(split.position(), avatars, "pointer squeezed avatars");
        assert_eq!(roster.collapse(), Collapse::IconStrip);

        split.set_position(avatars + 20);
        crate::test_support::pump();
        assert_eq!(split.position(), avatars + 20, "avatars did not follow");
        window.settle_the_drag();
        crate::test_support::pump();
        assert_eq!(split.position(), avatars, "release left avatars wide");

        window.settle_the_drag();
        crate::test_support::pump();
        assert_eq!(split.position(), avatars);

        // At rest the avatars hold their minimum and nothing they show pushes the icon strip off
        // the window. A press lets a drag take them past the icon strip.
        assert!(!split.shrinks_start_child(), "avatars lose minimum");
        window.pointer_pressed();
        assert!(split.shrinks_start_child(), "drag can't pass rail");
        window.pointer_released();
        assert!(!split.shrinks_start_child());

        split.set_position(0);
        crate::test_support::pump();
        assert_eq!(roster.collapse(), Collapse::Away);
        assert!(!roster.imp().icon_strip.get_visible(), "rail still shown");
        assert_eq!(split.position(), 0, "roster kept a column");
        assert!(window.imp().show_roster_button.get_visible(), "no way back");

        gtk::prelude::WidgetExt::activate_action(&window, "win.toggle-sidebar", None).unwrap();
        crate::test_support::pump();
        assert_eq!(roster.collapse(), Collapse::List);
        assert!(roster.imp().icon_strip.get_visible());
        assert!(!window.imp().show_roster_button.get_visible());
        assert!(
            roster.collapse_widths().icon_strip > 0,
            "rail measurement lost"
        );
        window.destroy();
    }

    #[test]
    fn collapsed_session_drags_open() {
        skip_without_gtk!();
        let window = docked_window();
        let roster = window.roster_view();
        roster.set_collapse(Collapse::IconStrip);
        crate::test_support::pump();
        assert!(
            roster.collapse_widths().list_min_width > 0,
            "list minimum width lost"
        );
        assert!(
            roster.collapse_widths().icon_strip > 0,
            "icon strip width lost"
        );

        let split = window.imp().session_split.get();
        let wide = roster.collapse_widths().list_min_width + 200;
        split.set_position(wide);
        crate::test_support::pump();
        assert_eq!(roster.collapse(), Collapse::List, "the drag out stalled");
        assert_eq!(split.position(), wide);
        window.destroy();
    }

    #[test]
    fn list_narrows_past_header() {
        skip_without_gtk!();
        let window = docked_window();
        let roster = window.roster_view();
        let widths = roster.collapse_widths();
        let header = roster.imp().identity_row.one_line_width();
        assert!(
            widths.list_min_width < widths.icon_strip + header,
            "list {} vs header {header}",
            widths.list_min_width
        );
        window.destroy();
    }

    #[test]
    fn icon_strip_width_not_kept() {
        assert_eq!(super::width_to_keep(0, 250), None);
        assert_eq!(super::width_to_keep(250, 250), None);
        assert_eq!(super::width_to_keep(300, 250), Some(300));
    }

    #[test]
    fn fold_leaves_no_pending_roster_width() {
        skip_without_gtk!();
        let window = docked_window();
        let roster = window.roster_view();
        let split = window.imp().session_split.get();
        split.set_position(roster.collapse_widths().list_min_width);
        crate::test_support::pump();
        split.set_position(0);
        crate::test_support::pump();
        assert_eq!(
            window.imp().pending_roster_width.get(),
            0,
            "fold offered width"
        );
        window.destroy();
    }

    // No assertion can test a look, so this draws each stage to a PNG file. `BREVE_FIGURE_DIR`
    // sets the output directory. Run it with `--ignored --nocapture`.
    #[test]
    #[ignore = "writes PNG files; run it to look at the stages"]
    fn render_collapse_stages() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        let window = docked_window();
        let roster = window.roster_view();
        let model = roster.imp().roster.get().expect("roster").clone();
        let now = u64::try_from(glib::real_time() / 1000).unwrap_or(0);
        for (n, minutes) in [(4, 2), (5, 40), (6, 150), (7, 300)] {
            let room: crate::models::RoomObject = glib::Object::new();
            room.set_room_id(format!("!r{n}:example.org"));
            room.set_display_name(format!("{minutes} minutes"));
            room.set_last_ts(now - minutes * 60_000);
            model.insert_synthetic(&room);
        }
        let content = window.content().expect("the window has content");
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        for (name, collapse) in [
            ("list", Collapse::List),
            ("narrow", Collapse::List),
            ("names", Collapse::Names),
            ("rail", Collapse::IconStrip),
            ("away", Collapse::Away),
        ] {
            roster.set_collapse(collapse);
            crate::test_support::pump();
            if name == "narrow" {
                let min_width = roster.collapse_widths().list_min_width;
                window.imp().session_split.set_position(min_width + 30);
                crate::test_support::pump();
            }
            crate::home::figures::render(
                &content,
                1200,
                800,
                &format!("{directory}/fold-{name}.png"),
            );
        }
        window.destroy();
    }
}
