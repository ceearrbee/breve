//! `GObject` row for a [`RoomLink`], with its preview image when this run has cached one.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk;

use crate::matrix::RoomLink;

mod imp {
    use std::cell::{OnceCell, RefCell};

    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::LinkObject)]
    pub struct LinkObject {
        pub(crate) link: OnceCell<RoomLink>,
        #[property(get, set, nullable)]
        pub(crate) thumbnail: RefCell<Option<gdk::Paintable>>,
    }

    impl std::fmt::Debug for LinkObject {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("LinkObject").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LinkObject {
        const NAME: &'static str = "BreveLinkObject";
        type Type = super::LinkObject;
    }

    #[glib::derived_properties]
    impl ObjectImpl for LinkObject {}
}

glib::wrapper! {
    pub struct LinkObject(ObjectSubclass<imp::LinkObject>);
}

impl LinkObject {
    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(crate) fn new(link: RoomLink) -> Self {
        let obj: Self = glib::Object::new();
        obj.imp().link.set(link).expect("the link is set once");
        obj
    }

    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(crate) fn link(&self) -> &RoomLink {
        self.imp()
            .link
            .get()
            .expect("the link is set at construction")
    }

    /// Takes the cached preview image. It never requests one from the homeserver.
    pub(crate) fn find_thumbnail(&self) {
        if self.thumbnail().is_none() {
            if let Some(picture) = crate::models::cached_preview_image(&self.link().url) {
                self.set_thumbnail(Some(picture));
            }
        }
    }

    pub(crate) fn subtitle(&self) -> String {
        subtitle(self.link())
    }
}

pub(super) fn subtitle(link: &RoomLink) -> String {
    let mut parts = vec![link.host()];
    parts.extend(link.newest().map(|share| share.sender.clone()));
    let count = link.shares.len();
    if count > 1 {
        let n = u32::try_from(count).unwrap_or(u32::MAX);
        parts.push(
            gettextrs::ngettext("Sent {n} time", "Sent {n} times", n)
                .replace("{n}", &n.to_string()),
        );
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::LinkShare;

    fn link(senders: &[&str]) -> RoomLink {
        RoomLink {
            url: "https://www.docs.example/a".to_owned(),
            shares: senders
                .iter()
                .enumerate()
                .map(|(n, sender)| LinkShare {
                    event_id: format!("${n}"),
                    sender: (*sender).to_owned(),
                    sender_id: format!("@{sender}:hs"),
                    timestamp_ms: u64::try_from(n).unwrap_or_default(),
                    body: String::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn subtitle_names_site_sender_count() {
        assert_eq!(subtitle(&link(&["Ana"])), "docs.example · Ana");
        assert_eq!(
            subtitle(&link(&["Ana", "Bo", "Cy"])),
            "docs.example · Cy · Sent 3 times"
        );
    }

    #[test]
    fn row_takes_decoded_image() {
        crate::support::session_scope::end();
        let object = LinkObject::new(link(&["Ana"]));
        object.find_thumbnail();
        assert!(object.thumbnail().is_none(), "no request, no picture");
        crate::models::remember_preview_image(
            "https://www.docs.example/a",
            &gdk::Paintable::new_empty(1, 1),
        );
        object.find_thumbnail();
        assert!(object.thumbnail().is_some());
        crate::support::session_scope::end();
    }
}
