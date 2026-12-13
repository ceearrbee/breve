//! Live widget views, one per widget of an account in a room, so a widget has one driver.
//! A second open moves the view. The list holds weak references. The showing surface owns a view.

use std::rc::{Rc, Weak};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct HostKey {
    pub(crate) account: String,
    /// Empty for a page of no room (the integration manager); [`ACCOUNT_WIDGETS`] plus the room
    /// for an account widget. Neither equals the room widget of the same ID.
    pub(crate) room: String,
    pub(crate) widget: String,
}

// Room part of an account widget's key. Room IDs start with `!`. No room widget key matches this.
const ACCOUNT_WIDGETS: &str = "m.widgets";

impl HostKey {
    pub(crate) fn new(account: &str, room: &str, widget: &str) -> Self {
        Self {
            account: account.to_owned(),
            room: room.to_owned(),
            widget: widget.to_owned(),
        }
    }

    /// Key of the view of a widget, either a room widget (state key) or an account widget
    /// (`m.widgets` id), shown in `room`. Each room has its own view, and the driver acts in that
    /// room.
    pub(crate) fn for_widget(account: &str, room: &str, widget: &str, of_account: bool) -> Self {
        if of_account {
            Self::new(account, &format!("{ACCOUNT_WIDGETS}{room}"), widget)
        } else {
            Self::new(account, room, widget)
        }
    }
}

pub(crate) trait Hosted {
    fn key(&self) -> &HostKey;
    /// Ends the driver and the page. A stopped view is not found again.
    fn stop(&self);
}

pub(crate) struct Registry<H> {
    hosts: Vec<Weak<H>>,
}

impl<H> Default for Registry<H> {
    fn default() -> Self {
        Self { hosts: Vec::new() }
    }
}

impl<H: Hosted> Registry<H> {
    fn live(&mut self) -> Vec<Rc<H>> {
        self.hosts.retain(|weak| weak.strong_count() > 0);
        self.hosts.iter().filter_map(Weak::upgrade).collect()
    }

    pub(crate) fn find(&mut self, key: &HostKey) -> Option<Rc<H>> {
        self.live().into_iter().find(|host| host.key() == key)
    }

    /// Adds `host` and returns the live views of the same key that it replaces. The caller stops
    /// them outside any borrow. Two drivers of one widget would answer each request twice.
    #[must_use]
    pub(crate) fn add(&mut self, host: &Rc<H>) -> Vec<Rc<H>> {
        let replaced = self.take_where(|key| key == host.key());
        let replaced: Vec<Rc<H>> = replaced
            .into_iter()
            .filter(|old| !Rc::ptr_eq(old, host))
            .collect();
        self.hosts.push(Rc::downgrade(host));
        replaced
    }

    pub(crate) fn forget(&mut self, host: &Rc<H>) {
        self.hosts.retain(|weak| {
            weak.strong_count() > 0 && !std::ptr::eq(weak.as_ptr(), Rc::as_ptr(host))
        });
    }

    /// Cuts each view that `matches` from the list and returns it. The caller stops them outside
    /// any borrow. A stop can run a handler that reads the list.
    #[must_use]
    pub(crate) fn take_where(&mut self, matches: impl Fn(&HostKey) -> bool) -> Vec<Rc<H>> {
        let (taken, keep): (Vec<Rc<H>>, Vec<Rc<H>>) = self
            .live()
            .into_iter()
            .partition(|host| matches(host.key()));
        self.hosts = keep.iter().map(Rc::downgrade).collect();
        taken
    }
}

pub(crate) fn stop_each<H: Hosted>(hosts: Vec<Rc<H>>) {
    for host in hosts {
        host.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    struct Fake {
        key: HostKey,
        stopped: Cell<u32>,
    }

    impl Hosted for Fake {
        fn key(&self) -> &HostKey {
            &self.key
        }
        fn stop(&self) {
            self.stopped.set(self.stopped.get() + 1);
        }
    }

    fn fake(account: &str, room: &str, widget: &str) -> Rc<Fake> {
        Rc::new(Fake {
            key: HostKey::new(account, room, widget),
            stopped: Cell::new(0),
        })
    }

    #[test]
    fn account_widget_differs_from_room() {
        let room = HostKey::for_widget("@alice:example.org", "!r:example.org", "w", false);
        let account = HostKey::for_widget("@alice:example.org", "!r:example.org", "w", true);
        assert_ne!(room, account);
        assert_ne!(
            account,
            HostKey::new("@alice:example.org", "", "w"),
            "no-room page"
        );
        assert_ne!(
            account,
            HostKey::for_widget("@alice:example.org", "!s:example.org", "w", true),
            "one view per room"
        );
        assert_ne!(
            account,
            HostKey::new("@alice:example.org", "m.widgets", "w")
        );
    }

    #[test]
    fn second_open_finds_live_view() {
        let mut hosts = Registry::default();
        let one = fake("@alice:example.org", "!r:example.org", "w");
        stop_each(hosts.add(&one));
        let found = hosts
            .find(&HostKey::new("@alice:example.org", "!r:example.org", "w"))
            .expect("found");
        assert!(Rc::ptr_eq(&found, &one));
        assert!(
            hosts
                .find(&HostKey::new("@bob:example.org", "!r:example.org", "w"))
                .is_none(),
            "another account"
        );
        assert!(
            hosts
                .find(&HostKey::new("@alice:example.org", "!s:example.org", "w"))
                .is_none(),
            "another room"
        );
    }

    #[test]
    fn new_view_stops_old_once() {
        let mut hosts = Registry::default();
        let old = fake("@alice:example.org", "!r:example.org", "w");
        let new = fake("@alice:example.org", "!r:example.org", "w");
        stop_each(hosts.add(&old));
        stop_each(hosts.add(&new));
        assert_eq!(old.stopped.get(), 1);
        assert_eq!(new.stopped.get(), 0);
        let found = hosts.find(&new.key).expect("found");
        assert!(Rc::ptr_eq(&found, &new));
        stop_each(hosts.add(&new));
        assert_eq!(new.stopped.get(), 0, "same view stops nothing");
    }

    #[test]
    fn session_end_stops_views_once() {
        let mut hosts = Registry::default();
        let one = fake("@alice:example.org", "!r:example.org", "w");
        let two = fake("@bob:example.org", "", "picker");
        stop_each(hosts.add(&one));
        stop_each(hosts.add(&two));
        stop_each(hosts.take_where(|_| true));
        stop_each(hosts.take_where(|_| true));
        assert_eq!((one.stopped.get(), two.stopped.get()), (1, 1));
        assert!(hosts.find(&one.key).is_none());
    }

    #[test]
    fn sign_out_stops_account_views() {
        let mut hosts = Registry::default();
        let mine = fake("@alice:example.org", "!r:example.org", "w");
        let other = fake("@bob:example.org", "!r:example.org", "w");
        stop_each(hosts.add(&mine));
        stop_each(hosts.add(&other));
        stop_each(hosts.take_where(|key| key.account == "@alice:example.org"));
        assert_eq!((mine.stopped.get(), other.stopped.get()), (1, 0));
        assert!(hosts.find(&other.key).is_some());
    }

    #[test]
    fn closed_room_stops_its_views() {
        let mut hosts = Registry::default();
        let here = fake("@alice:example.org", "!r:example.org", "w");
        let there = fake("@alice:example.org", "!s:example.org", "w");
        let account = fake("@alice:example.org", "", "picker");
        for host in [&here, &there, &account] {
            stop_each(hosts.add(host));
        }
        stop_each(
            hosts.take_where(|key| {
                key.account == "@alice:example.org" && key.room == "!r:example.org"
            }),
        );
        assert_eq!(
            (
                here.stopped.get(),
                there.stopped.get(),
                account.stopped.get()
            ),
            (1, 0, 0)
        );
    }

    #[test]
    fn dropped_view_leaves_list() {
        let mut hosts = Registry::default();
        let gone = fake("@alice:example.org", "!r:example.org", "w");
        stop_each(hosts.add(&gone));
        let key = gone.key.clone();
        drop(gone);
        assert!(hosts.find(&key).is_none());
        assert!(hosts.hosts.is_empty());
    }

    #[test]
    fn forget_hides_view_no_stop() {
        let mut hosts = Registry::default();
        let one = fake("@alice:example.org", "!r:example.org", "w");
        stop_each(hosts.add(&one));
        hosts.forget(&one);
        assert!(hosts.take_where(|_| true).is_empty());
        assert!(hosts.find(&one.key).is_none());
        assert_eq!(one.stopped.get(), 0);
    }
}
