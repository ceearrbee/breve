use adw::prelude::*;

use crate::domain::window_title::window_title;
use crate::window::MatrixClientWindow;

use super::ChatWindow;

/// With Home or no tab selected, the title shows the unread-conversation count instead.
pub(crate) fn retitle(window: &gtk::Window) {
    let (tab, unread) = if let Some(chat) = window.downcast_ref::<ChatWindow>() {
        (chat.selected_tab(), 0)
    } else if let Some(main) = window.downcast_ref::<MatrixClientWindow>() {
        (main.selected_tab(), main.roster_view().unread_rooms())
    } else {
        return;
    };
    let title = window_title(tab.map(|tab| tab.title()).as_deref(), unread);
    if window.title().as_deref() != Some(title.as_str()) {
        window.set_title(Some(&title));
    }
}
