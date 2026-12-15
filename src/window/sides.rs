//! The side of the window the buddy list is on, and the side of the list its icon strip is on.

use adw::prelude::*;
use adw::subclass::prelude::*;

impl super::MatrixClientWindow {
    pub(super) fn follow_sides(&self) {
        self.place_sides();
        crate::support::widgets::settings_listener_for(
            self,
            "window sides",
            crate::settings::SIDE_KEYS,
            weak!(self as window, move |_| window.place_sides()),
        );
        // The desktop can move the window buttons to the other side while Breve runs.
        let roster = self.roster_view();
        for controls in [
            roster.imp().header_start_controls.get(),
            roster.imp().header_end_controls.get(),
        ] {
            controls.connect_empty_notify(weak!(self as window, move |_| window.refresh_chrome()));
        }
    }

    // `Gtk.Paned` and `Gtk.Box` reverse their children by their own text direction, which the
    // children don't inherit. The divider position stays the width of the list.
    fn place_sides(&self) {
        let imp = self.imp();
        let language = gtk::Widget::default_direction();
        let on_right = crate::settings::ROSTER_ON_RIGHT.get();
        imp.session_split.set_direction(side(language, on_right));
        let strip = crate::settings::ICON_STRIP_ON_RIGHT.get();
        imp.roster_view
            .imp()
            .columns
            .set_direction(side(language, strip));
        let icon = if on_right {
            "sidebar-show-right-symbolic"
        } else {
            "sidebar-show-symbolic"
        };
        imp.show_roster_button.set_icon_name(icon);
        imp.roster_view.imp().sidebar_toggle.set_icon_name(icon);
        self.pack_session_header(on_right);
        self.refresh_chrome();
    }
}

fn side(language: gtk::TextDirection, mirrored: bool) -> gtk::TextDirection {
    use gtk::TextDirection::{Ltr, Rtl};
    if mirrored == (language == Rtl) {
        Ltr
    } else {
        Rtl
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::layout::Collapse;
    use crate::settings::{ICON_STRIP_ON_RIGHT, ROSTER_ON_RIGHT};
    use crate::test_support::pump;
    use crate::window::MatrixClientWindow;

    fn docked() -> MatrixClientWindow {
        crate::settings::MOTION_ENABLED.set(false);
        let window = MatrixClientWindow::new(&crate::test_support::test_app());
        window.show_session(0);
        window.set_default_size(1200, 800);
        window.present();
        pump();
        window.ensure_tab_view();
        pump();
        window
    }

    // A layout change shows in a later frame.
    fn next_frames() {
        crate::test_support::pump_for(std::time::Duration::from_millis(150));
    }

    fn set_sides(list: bool, strip: bool) {
        ROSTER_ON_RIGHT.set(list);
        ICON_STRIP_ON_RIGHT.set(strip);
        next_frames();
    }

    fn left_of(widget: &impl IsA<gtk::Widget>, window: &MatrixClientWindow) -> f64 {
        f64::from(widget.compute_bounds(window).expect("in the window").x())
    }

    // The list, the strip and the pane, from left to right.
    fn order(window: &MatrixClientWindow) -> Vec<&'static str> {
        let roster = window.roster_view();
        let mut at = [
            ("list", left_of(&*roster.imp().roster_list, window)),
            ("strip", left_of(&*roster.imp().icon_strip, window)),
            ("pane", left_of(&window.pane().expect("docked"), window)),
        ];
        at.sort_by(|a, b| a.1.total_cmp(&b.1));
        at.map(|(name, _)| name).to_vec()
    }

    fn buttons(window: &MatrixClientWindow) -> (bool, bool, Vec<(bool, bool)>) {
        let roster = window.roster_view();
        let panes = window
            .all_panes()
            .iter()
            .map(|parts| {
                (
                    parts.overview.shows_start_title_buttons(),
                    parts.overview.shows_end_title_buttons(),
                )
            })
            .collect();
        let imp = roster.imp();
        (
            imp.header_start_controls.is_visible(),
            imp.header_end_controls.is_visible(),
            panes,
        )
    }

    #[test]
    fn each_side_moves_alone() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let window = docked();
        assert_eq!(order(&window), ["strip", "list", "pane"]);
        set_sides(false, true);
        assert_eq!(order(&window), ["list", "strip", "pane"]);
        set_sides(true, false);
        assert_eq!(order(&window), ["pane", "strip", "list"]);
        set_sides(true, true);
        assert_eq!(order(&window), ["pane", "list", "strip"]);
        set_sides(false, false);
        assert_eq!(order(&window), ["strip", "list", "pane"]);
        window.destroy();
    }

    #[test]
    fn side_change_keeps_width_and_stage() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let window = docked();
        let roster = window.roster_view();
        let split = window.imp().session_split.get();
        for stage in [
            Collapse::List,
            Collapse::Names,
            Collapse::IconStrip,
            Collapse::Away,
        ] {
            roster.set_collapse(stage);
            next_frames();
            let width = split.position();
            set_sides(true, true);
            assert_eq!(roster.collapse(), stage);
            assert_eq!(split.position(), width, "{stage:?}");
            if stage != Collapse::Away {
                assert_eq!(roster.width(), width, "{stage:?} fills its side");
                let end = left_of(&roster, &window) + f64::from(roster.width());
                assert!(
                    (end - f64::from(window.width())).abs() <= 1.0,
                    "{stage:?} ends at {end}"
                );
            }
            set_sides(false, false);
            assert_eq!(split.position(), width, "{stage:?} back");
        }
        roster.set_collapse(Collapse::List);
        window.destroy();
    }

    // The title buttons go where the window's corner is.
    #[test]
    fn title_buttons_follow_the_list() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let settings = gtk::Settings::default().expect("settings");
        settings.set_gtk_decoration_layout(Some("close:minimize,maximize"));
        let window = docked();
        assert_eq!(buttons(&window), (true, false, vec![(false, true)]));
        set_sides(true, false);
        assert_eq!(buttons(&window), (false, true, vec![(true, false)]));
        for id in ["!a:example.org", "!b:example.org"] {
            let room = crate::test_support::room_object(id, id);
            window.open_room_embedded(&room, crate::chat_window::Raise::Now);
        }
        window.split_active(crate::window::panes::Side::Right);
        pump();
        assert_eq!(
            buttons(&window),
            (false, true, vec![(true, false), (false, false)])
        );
        window.roster_view().set_collapse(Collapse::IconStrip);
        pump();
        assert_eq!(
            buttons(&window),
            (false, false, vec![(false, false), (false, false)]),
            "window bar has them"
        );
        window.roster_view().set_collapse(Collapse::List);
        next_frames();
        set_sides(true, true);
        assert_eq!(
            buttons(&window),
            (false, false, vec![(false, false), (false, false)]),
            "icon strip has the corner"
        );
        assert!(window.imp().session_header.is_visible());
        set_sides(false, false);
        window.destroy();
    }

    // Each desktop layout, and a change of it while the window is open.
    #[test]
    fn one_close_button_in_each_layout() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let settings = gtk::Settings::default().expect("settings");
        settings.set_gtk_decoration_layout(Some("appmenu:close"));
        let window = docked();
        for (list, strip) in [(false, false), (false, true), (true, false), (true, true)] {
            set_sides(list, strip);
            for layout in [
                "appmenu:close",
                "close:",
                "close,minimize,maximize:",
                ":close",
            ] {
                settings.set_gtk_decoration_layout(Some(layout));
                next_frames();
                assert_eq!(
                    close_buttons(window.upcast_ref()),
                    1,
                    "{list} {strip} {layout}"
                );
            }
        }
        set_sides(false, false);
        window.destroy();
    }

    fn close_buttons(root: &gtk::Widget) -> usize {
        let mut found = usize::from(root.has_css_class("close") && root.is_mapped());
        let mut child = root.first_child();
        while let Some(widget) = child {
            found += close_buttons(&widget);
            child = widget.next_sibling();
        }
        found
    }

    #[test]
    fn hidden_list_button_changes_side() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        let window = docked();
        window.roster_view().set_collapse(Collapse::Away);
        pump();
        let button = window.imp().show_roster_button.get();
        let middle = f64::from(window.width()) / 2.0;
        assert!(left_of(&button, &window) < middle);
        set_sides(true, false);
        assert!(button.is_visible() && left_of(&button, &window) > middle);
        let menu = window.imp().main_menu_button.get();
        assert!(left_of(&button, &window) > left_of(&menu, &window));
        // The menu moves to the list and back.
        window.roster_view().set_collapse(Collapse::List);
        next_frames();
        window.roster_view().set_collapse(Collapse::Away);
        next_frames();
        assert!(left_of(&button, &window) > left_of(&menu, &window));
        set_sides(false, false);
        assert!(left_of(&button, &window) < middle);
        window.roster_view().set_collapse(Collapse::List);
        window.destroy();
    }

    #[test]
    fn mirrored_is_opposite_of_language() {
        use gtk::TextDirection::{Ltr, Rtl};
        assert_eq!(side(Ltr, false), Ltr);
        assert_eq!(side(Ltr, true), Rtl);
        assert_eq!(side(Rtl, false), Rtl);
        assert_eq!(side(Rtl, true), Ltr);
    }
}
