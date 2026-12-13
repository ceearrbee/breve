//! The search of Settings, through `dialogs::sidebar_search`.

use adw::subclass::prelude::*;

impl super::imp::Preferences {
    pub(super) fn connect_search(&self) {
        let parts = crate::dialogs::sidebar_search::Parts {
            entry: self.settings_search.get(),
            stack: self.stack.get(),
            pages: self.sidebar_list.get(),
            results: self.search_results.get(),
            empty: self.search_empty.get(),
        };
        let window = self.obj().downgrade();
        crate::dialogs::sidebar_search::connect_search(&parts, move |page| {
            let Some(window) = window.upgrade() else {
                return;
            };
            if let Some(name) = page.name() {
                window.show_page(&name);
            }
            // A narrow window shows the page also where it was selected.
            window.imp().split.set_show_content(true);
        });
    }
}
