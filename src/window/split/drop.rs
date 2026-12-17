//! A tab dragged onto a pane. Near an edge it creates a new pane on that side, and in the middle
//! it joins the pane.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk;

use super::{MatrixClientWindow, PaneParts, Side};

const EDGE: f64 = 0.25;

pub(super) fn drop_side(x: f64, y: f64, width: f64, height: f64) -> Option<Side> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let (fx, fy) = (x / width, y / height);
    [
        (fx, Side::Left),
        (1.0 - fx, Side::Right),
        (fy, Side::Up),
        (1.0 - fy, Side::Down),
    ]
    .into_iter()
    .filter(|(distance, _)| *distance < EDGE)
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(_, side)| side)
}

// The panes and the hint mirror in right-to-left text, so `Side::Left` is the start side there.
fn side_at(area: &impl IsA<gtk::Widget>, x: f64, y: f64) -> Option<Side> {
    let area = area.as_ref();
    let width = f64::from(area.width());
    let x = if area.direction() == gtk::TextDirection::Rtl {
        width - x
    } else {
        x
    };
    drop_side(x, y, width, f64::from(area.height()))
}

impl MatrixClientWindow {
    pub(super) fn accept_tab_drops(&self, parts: &Rc<PaneParts>) {
        let id = parts.id;
        let target = gtk::DropTarget::new(adw::TabPage::static_type(), gdk::DragAction::MOVE);
        // Before the tab view's drop target, which takes only the middle.
        target.set_propagation_phase(gtk::PropagationPhase::Capture);
        let hint = parts.hint.downgrade();
        let area = parts.overlay.downgrade();
        target.connect_motion(move |_, x, y| {
            if let (Some(hint), Some(area)) = (hint.upgrade(), area.upgrade()) {
                show_hint(&hint, side_at(&area, x, y));
            }
            gdk::DragAction::MOVE
        });
        let hint = parts.hint.downgrade();
        target.connect_leave(move |_| {
            if let Some(hint) = hint.upgrade() {
                hint.set_visible(false);
            }
        });
        target.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |target, value, x, y| {
                let Some(parts) = window.pane_parts(id) else {
                    return false;
                };
                parts.hint.set_visible(false);
                if value.get::<adw::TabPage>().is_err() {
                    target.reject();
                    return false;
                }
                let side = side_at(&parts.overlay, x, y);
                window.imp().drop_intent.set(Some((id, side)));
                true
            }
        ));
        parts.overlay.add_controller(target);
    }

    /// Tab view of the pane a tab was dropped on, adding a pane for a side drop. Chat windows call
    /// this too. The tab bar keeps the page out of every view during the drag, and a drop on a
    /// widget that isn't a tab view makes it ask its view for a window (`create-window`). The drop
    /// target records where the tab goes and this returns the pane's view instead of a new window.
    pub(crate) fn claim_dropped_tab(&self) -> Option<adw::TabView> {
        let (id, side) = self.imp().drop_intent.take()?;
        self.settle_panes_later();
        match side {
            None => {
                self.focus_pane(id);
                // A drop on a pane that shows Home shows the tab, not Home.
                self.show_tabs();
                self.pane_parts(id).map(|parts| parts.view.clone())
            }
            Some(side) => self.add_pane(id, side).map(|parts| parts.view.clone()),
        }
    }

    pub(super) fn dropped_tab_view(&self) -> Option<adw::TabView> {
        if let Some(view) = self.claim_dropped_tab() {
            return Some(view);
        }
        self.settle_panes_later();
        let app = self.application()?;
        let torn = crate::chat_window::ChatWindow::new(&app);
        torn.present();
        Some(torn.imp().tab_view.get())
    }
}

fn show_hint(hint: &gtk::Box, side: Option<Side>) {
    let (halign, valign) = match side {
        Some(Side::Left) => (gtk::Align::Start, gtk::Align::Fill),
        Some(Side::Right) => (gtk::Align::End, gtk::Align::Fill),
        Some(Side::Up) => (gtk::Align::Fill, gtk::Align::Start),
        Some(Side::Down) => (gtk::Align::Fill, gtk::Align::End),
        None => (gtk::Align::Fill, gtk::Align::Fill),
    };
    hint.set_halign(halign);
    hint.set_valign(valign);
    let parent = hint.parent();
    let (width, height) = parent.map_or((0, 0), |area| (area.width(), area.height()));
    match side {
        Some(Side::Left | Side::Right) => hint.set_size_request(width / 2, -1),
        Some(Side::Up | Side::Down) => hint.set_size_request(-1, height / 2),
        None => hint.set_size_request(-1, -1),
    }
    hint.set_visible(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_near_edge_names_side() {
        assert_eq!(drop_side(5.0, 50.0, 100.0, 100.0), Some(Side::Left));
        assert_eq!(drop_side(95.0, 50.0, 100.0, 100.0), Some(Side::Right));
        assert_eq!(drop_side(50.0, 5.0, 100.0, 100.0), Some(Side::Up));
        assert_eq!(drop_side(50.0, 95.0, 100.0, 100.0), Some(Side::Down));
    }

    #[test]
    fn drop_side_mirrors_in_rtl() {
        skip_without_gtk!();
        let area = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        area.allocate(100, 100, -1, None);
        area.set_direction(gtk::TextDirection::Ltr);
        assert_eq!(side_at(&area, 5.0, 50.0), Some(Side::Left));
        area.set_direction(gtk::TextDirection::Rtl);
        assert_eq!(side_at(&area, 5.0, 50.0), Some(Side::Right));
        assert_eq!(side_at(&area, 50.0, 5.0), Some(Side::Up));
    }

    #[test]
    fn drop_in_middle_joins_pane() {
        assert_eq!(drop_side(50.0, 50.0, 100.0, 100.0), None);
        assert_eq!(
            drop_side(25.0, 50.0, 100.0, 100.0),
            None,
            "band ends at 25%"
        );
    }

    #[test]
    fn in_corner_nearer_edge_wins() {
        assert_eq!(drop_side(2.0, 10.0, 100.0, 100.0), Some(Side::Left));
        assert_eq!(drop_side(10.0, 2.0, 100.0, 100.0), Some(Side::Up));
    }

    #[test]
    fn zero_size_pane_no_side() {
        assert_eq!(drop_side(0.0, 0.0, 0.0, 100.0), None);
        assert_eq!(drop_side(0.0, 0.0, 100.0, -1.0), None);
    }
}
