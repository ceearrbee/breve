use gtk::gio;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use matrix_sdk_ui::eyeball_im::VectorDiff;

use super::reduce::reduce;
use crate::matrix::{ThreadCounts, ThreadInfo};

mod imp {
    use std::cell::{Cell, RefCell};

    use super::*;
    use glib::Properties;

    #[derive(Default, Properties)]
    #[properties(wrapper_type = super::ThreadObject)]
    pub struct ThreadObject {
        #[property(get, set)]
        pub root_event_id: RefCell<String>,
        #[property(get, set)]
        pub root_preview: RefCell<String>,
        #[property(get, set)]
        pub latest_preview: RefCell<String>,
        #[property(get, set)]
        pub updated: RefCell<String>,
        #[property(get, set)]
        pub reply_count: Cell<u32>,
        /// Delivered separately from [`ThreadInfo`]. A new row starts at zero.
        #[property(get, set)]
        pub unread_count: Cell<u32>,
        #[property(get, set)]
        pub mention_count: Cell<u32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ThreadObject {
        const NAME: &'static str = "ThreadObject";
        type Type = super::ThreadObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for ThreadObject {}

    impl std::fmt::Debug for ThreadObject {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("ThreadObject").finish_non_exhaustive()
        }
    }
}

glib::wrapper! {
    pub struct ThreadObject(ObjectSubclass<imp::ThreadObject>);
}

impl ThreadObject {
    pub(crate) fn from_info(info: &ThreadInfo) -> Self {
        let obj: Self = glib::Object::new();
        obj.set_root_event_id(info.root_event_id.as_str());
        obj.set_root_preview(info.root_preview.as_str());
        obj.set_latest_preview(info.latest_preview.as_str());
        obj.set_updated(info.updated.as_str());
        obj.set_reply_count(info.reply_count);
        obj
    }

    pub(crate) fn set_counts(&self, counts: ThreadCounts) {
        self.set_unread_count(counts.unread);
        self.set_mention_count(counts.mentions);
    }
}

/// Badge text of a thread row, or empty when nothing is unread.
pub(crate) fn unread_badge(unread: u32) -> String {
    crate::domain::unread::badge(unread).unwrap_or_default()
}

pub(crate) fn apply_thread_diffs(store: &gio::ListStore, diffs: Vec<VectorDiff<ThreadInfo>>) {
    reduce(store, diffs, |info| ThreadObject::from_info(&info).upcast());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_info_maps_every_field() {
        let info = ThreadInfo {
            root_event_id: "$root:example.org".to_owned(),
            root_preview: "the root".to_owned(),
            latest_preview: "the latest".to_owned(),
            updated: "09:30".to_owned(),
            reply_count: 4,
        };
        let obj = ThreadObject::from_info(&info);
        assert_eq!(obj.root_event_id(), "$root:example.org");
        assert_eq!(obj.root_preview(), "the root");
        assert_eq!(obj.latest_preview(), "the latest");
        assert_eq!(obj.updated(), "09:30");
        assert_eq!(obj.reply_count(), 4);
        assert_eq!(obj.unread_count(), 0, "counts arrive separately");
    }

    #[test]
    fn badge_caps_at_99_plus() {
        assert_eq!(unread_badge(0), "");
        assert_eq!(unread_badge(1), "1");
        assert_eq!(unread_badge(99), "99");
        assert_eq!(unread_badge(100), "99+");
    }

    #[test]
    fn counts_set_on_object() {
        let obj: ThreadObject = glib::Object::new();
        obj.set_counts(ThreadCounts {
            unread: 3,
            mentions: 1,
            notifications: 2,
        });
        assert_eq!(obj.unread_count(), 3);
        assert_eq!(obj.mention_count(), 1);
    }
}
