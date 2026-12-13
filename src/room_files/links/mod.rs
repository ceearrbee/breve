//! The Links chip of the files browser lists one row per URL the room's messages sent, with the
//! cached preview image. Only the selected link's details pane asks the homeserver for a preview.

mod detail;
mod factory;
mod item;
mod view;

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::{days, RoomFilesView};
use crate::matrix::{FileSort, LinkIndex, RoomLink};
pub(crate) use item::LinkObject;
pub(super) use view::sort_label;

// Link filter inputs: sender and search text.
type Criteria = (Option<String>, String);

#[derive(Debug)]
pub(super) struct LinkList {
    store: gio::ListStore,
    pub(super) filtered: gtk::FilterListModel,
    filter: gtk::CustomFilter,
    sections: gtk::SortListModel,
    pub(super) index: RefCell<LinkIndex>,
    criteria: Rc<RefCell<Criteria>>,
}

impl LinkList {
    pub(super) fn new(view: &RoomFilesView) -> Self {
        let store = gio::ListStore::new::<LinkObject>();
        let criteria: Rc<RefCell<Criteria>> = Rc::default();
        let read = Rc::clone(&criteria);
        let filter = gtk::CustomFilter::new(move |item| {
            let Some(link) = item.downcast_ref::<LinkObject>() else {
                return true;
            };
            matches_criteria(&read.borrow(), link.link())
        });
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let sections = gtk::SortListModel::new(Some(filtered.clone()), None::<gtk::Sorter>);
        let list = &view.imp().links_list;
        list.set_model(Some(&gtk::NoSelection::new(Some(sections.clone()))));
        list.set_header_factory(Some(&days::day_header_factory()));
        list.set_factory(Some(&factory::list(view)));
        list.connect_activate(weak!(view, move |list, position| select(
            &view,
            list.model().as_ref(),
            position
        )));
        Self {
            store,
            filtered,
            filter,
            sections,
            index: RefCell::default(),
            criteria,
        }
    }

    pub(super) fn clear(&self) {
        self.index.replace(LinkIndex::default());
        self.store.remove_all();
    }

    /// Each sender once, as `(user ID, name)`.
    pub(super) fn senders(&self) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = Vec::new();
        for link in self.index.borrow().links() {
            for share in &link.shares {
                if !found.iter().any(|(id, _)| *id == share.sender_id) {
                    found.push((share.sender_id.clone(), share.sender.clone()));
                }
            }
        }
        found
    }

    pub(super) fn is_empty(&self) -> bool {
        self.index.borrow().links().is_empty()
    }

    /// Touches the store only if the links or their order changed. Returns the URLs now shown.
    pub(super) fn refilter(
        &self,
        sort: FileSort,
        sender: Option<String>,
        query: String,
    ) -> Vec<String> {
        self.criteria.replace((sender, query));
        let mut all = self.index.borrow().links().to_vec();
        crate::matrix::sort_links(&mut all, sort);
        self.sections
            .set_section_sorter(days::day_sorter(sort).as_ref());
        if !store_matches_links(&self.store, &all) {
            let objects = reuse_objects(&self.store, all);
            self.store.splice(0, self.store.n_items(), &objects);
        }
        self.filter.changed(gtk::FilterChange::Different);
        crate::support::list_model::items::<LinkObject>(&self.filtered)
            .map(|link| link.link().url.clone())
            .collect()
    }
}

fn matches_criteria(criteria: &Criteria, link: &RoomLink) -> bool {
    let (sender, query) = criteria;
    sender.as_ref().is_none_or(|id| link.sent_by(id))
        && crate::matrix::link_matches_query(link, query)
}

fn reuse_objects(store: &gio::ListStore, links: Vec<RoomLink>) -> Vec<LinkObject> {
    let mut held: std::collections::HashMap<String, LinkObject> = store
        .iter::<LinkObject>()
        .filter_map(Result::ok)
        .map(|object| (object.link().url.clone(), object))
        .collect();
    links
        .into_iter()
        .map(|link| match held.remove(&link.url) {
            Some(object) if *object.link() == link => object,
            _ => LinkObject::new(link),
        })
        .collect()
}

fn store_matches_links(store: &gio::ListStore, links: &[RoomLink]) -> bool {
    usize::try_from(store.n_items()).is_ok_and(|n| n == links.len())
        && links.iter().enumerate().all(|(i, link)| {
            store
                .item(u32::try_from(i).unwrap_or(u32::MAX))
                .and_downcast::<LinkObject>()
                .is_some_and(|object| object.link() == link)
        })
}

fn select(view: &RoomFilesView, model: Option<&gtk::SelectionModel>, position: u32) {
    let Some(item) = model
        .and_then(|model| model.item(position))
        .and_downcast::<LinkObject>()
    else {
        return;
    };
    detail::show(view, &item);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matrix::{FoundLinks, LinkShare};

    fn sent(event_id: &str, sender: &str, ts: u64, url: &str) -> FoundLinks {
        FoundLinks::Sent {
            share: LinkShare {
                event_id: event_id.to_owned(),
                sender: sender.to_owned(),
                sender_id: format!("@{}:example.org", sender.to_lowercase()),
                timestamp_ms: ts,
                body: format!("look at {url}"),
            },
            urls: vec![url.to_owned()],
        }
    }

    #[test]
    fn resent_link_gets_new_object() {
        let store = gio::ListStore::new::<LinkObject>();
        let mut index = LinkIndex::default();
        index.add(vec![
            sent("$2", "Alice", 2, "https://a.example/"),
            sent("$1", "Alice", 1, "https://b.example/"),
        ]);
        let first = reuse_objects(&store, index.links().to_vec());
        store.splice(0, 0, &first);
        assert!(store_matches_links(&store, index.links()));
        index.add(vec![sent("$0", "Bob", 0, "https://a.example/")]);
        let again = reuse_objects(&store, index.links().to_vec());
        assert_ne!(again[0], first[0], "a.example has new message");
        assert_eq!(again[1], first[1], "b.example did not change");
        assert!(
            !store_matches_links(&store, index.links()),
            "store holds older a.example"
        );
    }

    #[test]
    fn link_filter_sender_or_search() {
        let mut index = LinkIndex::default();
        index.add(vec![
            sent("$2", "Alice", 2, "https://a.example/"),
            sent("$1", "Bob", 1, "https://b.example/"),
        ]);
        let [a, b] = [&index.links()[0], &index.links()[1]];
        let only_bob = (Some("@bob:example.org".to_owned()), String::new());
        assert!(!matches_criteria(&only_bob, a) && matches_criteria(&only_bob, b));
        let search = (None, "A.EXAMPLE".to_owned());
        assert!(matches_criteria(&search, a) && !matches_criteria(&search, b));
    }
}
