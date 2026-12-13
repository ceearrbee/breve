use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::MatrixClientWindow;

impl MatrixClientWindow {
    pub(super) fn dock_pane(&self, overview: &impl IsA<gtk::Widget>) {
        let imp = self.imp();
        imp.session_split.set_end_child(Some(overview));
        imp.session_split.set_resize_end_child(true);
        self.refresh_chrome();
    }

    pub(super) fn undock_pane(&self) {
        let imp = self.imp();
        imp.session_split.set_end_child(None::<&gtk::Widget>);
        imp.session_split.set_resize_end_child(false);
        self.refresh_chrome();
    }

    pub(super) fn pane(&self) -> Option<gtk::Widget> {
        self.imp().session_split.end_child()
    }
}
