//! An `m.notice` is a dimmed body with a rule or outline, plus an icon and the word "Notice". The
//! icon and word sit in the content column: dimming alone is no cue, and the header can be hidden.

use super::*;
use crate::support::widgets::SetClass;

// Class on the notice body; `style/log.css` styles it.
const NOTICE_CLASS: &str = "notice";

impl ChatRow {
    /// Rows are recycled, so both branches set the class and the mark.
    pub(in crate::chat) fn show_notice(&self, notice: bool) {
        let imp = self.imp();
        imp.body_label.set_class(NOTICE_CLASS, notice);
        imp.notice_mark.set_visible(notice);
    }
}
