use adw::prelude::*;

use super::item::FileObject;
use super::links::LinkObject;
use crate::matrix::{FileSort, RoomFile};

// Of a file, or of a link's newest message.
fn time_of(item: &glib::Object) -> Option<u64> {
    if let Some(file) = item.downcast_ref::<FileObject>() {
        return Some(file.file().timestamp_ms);
    }
    item.downcast_ref::<LinkObject>()
        .and_then(|link| link.link().newest().map(|share| share.timestamp_ms))
}

/// Each sender once, as `(user ID, name)`, in the order of the files.
pub(super) fn senders(files: &[RoomFile]) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for file in files {
        if !found.iter().any(|(id, _)| *id == file.sender_id) {
            found.push((file.sender_id.clone(), file.sender.clone()));
        }
    }
    found
}

pub(super) fn has_days(sort: FileSort) -> bool {
    matches!(sort, FileSort::Newest | FileSort::Oldest)
}

/// One section per day, in the order of the sort. `None` where the sort has no days.
pub(super) fn day_sorter(sort: FileSort) -> Option<gtk::CustomSorter> {
    if !has_days(sort) {
        return None;
    }
    let newest_first = sort == FileSort::Newest;
    Some(gtk::CustomSorter::new(move |a, b| {
        let day = |item: &glib::Object| {
            time_of(item)
                .map(crate::support::time::day_key)
                .unwrap_or_default()
        };
        let order = day(a).cmp(&day(b));
        if newest_first { order.reverse() } else { order }.into()
    }))
}

pub(super) fn day_header_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(header) = item.downcast_ref::<gtk::ListHeader>() else {
            return;
        };
        let label = gtk::Label::builder().xalign(0.0).build();
        label.add_css_class("heading");
        label.set_margin_start(12);
        label.set_margin_top(12);
        label.set_margin_bottom(4);
        header.set_child(Some(&label));
    });
    factory.connect_bind(|_, item| {
        let Some(header) = item.downcast_ref::<gtk::ListHeader>() else {
            return;
        };
        let (Some(label), Some(time)) = (
            header.child().and_downcast::<gtk::Label>(),
            header.item().as_ref().and_then(time_of),
        ) else {
            return;
        };
        label.set_label(&crate::support::time::day_heading(time));
    });
    factory
}

#[cfg(test)]
mod tests {
    use super::{has_days, senders};
    use crate::matrix::{FileKind, FileSort, RoomFile};

    fn file(sender_id: &str, sender: &str) -> RoomFile {
        RoomFile {
            event_id: None,
            sender: sender.to_owned(),
            sender_id: sender_id.to_owned(),
            timestamp_ms: 0,
            kind: FileKind::Image,
            file_name: String::new(),
            mime: None,
            size: None,
            caption: None,
            source: matrix_sdk::ruma::events::room::MediaSource::Plain(
                matrix_sdk::ruma::mxc_uri!("mxc://hs/x").to_owned(),
            ),
            thumbnail_source: None,
            dimensions: None,
            duration: None,
            voice: false,
            sticker: false,
        }
    }

    #[test]
    fn each_sender_is_offered_once() {
        let found = senders(&[
            file("@alice:example.org", "Ana"),
            file("@bob:example.org", "Bo"),
            file("@alice:example.org", "Ana"),
        ]);
        assert_eq!(
            found,
            [
                ("@alice:example.org".to_owned(), "Ana".to_owned()),
                ("@bob:example.org".to_owned(), "Bo".to_owned())
            ]
        );
    }

    #[test]
    fn only_time_sort_has_days() {
        assert!(has_days(FileSort::Newest));
        assert!(has_days(FileSort::Oldest));
        assert!(!has_days(FileSort::Name));
        assert!(!has_days(FileSort::Largest));
    }
}
