//! Widget strip above the timeline: pinned widgets (`io.element.widgets.layout`, at most three) and
//! any the user added. A widget loads after the host question, or at once if its host was allowed.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;

use super::dock::Dock;
use crate::matrix::RoomWidget;

pub(super) const MAX_STRIP: usize = 3;

type OnChange = Box<dyn Fn(bool)>;

// Identity of a shown widget, its state key and URL. A changed URL counts as another widget.
type ShownKey = (String, String);

fn shown_key(widget: &RoomWidget) -> ShownKey {
    (widget.state_key.clone(), widget.url.clone())
}

fn shown_state_key(key: &ShownKey) -> &str {
    &key.0
}

struct Entry {
    widget: RoomWidget,
    stack: gtk::Stack,
    dock: Rc<Dock>,
    // The user added it, so it is not pinned in the room.
    local: bool,
}

#[derive(Default)]
struct Room {
    room: Option<matrix_sdk::Room>,
    encrypted: bool,
}

pub(super) struct Strip {
    root: gtk::Box,
    entries: RefCell<Vec<Entry>>,
    local: RefCell<Vec<RoomWidget>>,
    pinned: RefCell<Vec<RoomWidget>>,
    room: RefCell<Room>,
    // Widgets the user showed in this run. They load again without a question when the tab shows.
    shown: RefCell<HashSet<ShownKey>>,
    on_change: RefCell<Option<OnChange>>,
    // Set by `Self::end` until new widgets arrive. An answer or a rebuild does nothing meanwhile.
    ended: std::cell::Cell<bool>,
}

impl Strip {
    pub(super) fn new(root: &gtk::Box) -> Rc<Self> {
        let strip = Rc::new(Self {
            root: root.clone(),
            entries: RefCell::default(),
            local: RefCell::default(),
            pinned: RefCell::default(),
            room: RefCell::default(),
            shown: RefCell::default(),
            on_change: RefCell::default(),
            ended: std::cell::Cell::default(),
        });
        root.connect_map(weak!(strip, move |_| {
            strip.load_shown();
        }));
        strip
    }

    /// `run(true)` when the strip has a widget, `run(false)` when it has none.
    pub(super) fn on_change(&self, run: impl Fn(bool) + 'static) {
        self.on_change.replace(Some(Box::new(run)));
    }

    pub(super) fn set_pinned(
        self: &Rc<Self>,
        room: matrix_sdk::Room,
        encrypted: bool,
        pinned: Vec<RoomWidget>,
    ) {
        self.room.replace(Room {
            room: Some(room),
            encrypted,
        });
        self.pinned.replace(pinned);
        self.ended.set(false);
        self.rebuild();
    }

    pub(super) fn add_local(
        self: &Rc<Self>,
        widget: &RoomWidget,
        host: &Rc<crate::widgets_embed::WidgetHost>,
    ) {
        {
            let mut local = self.local.borrow_mut();
            if !local.iter().any(|kept| kept.state_key == widget.state_key) {
                local.push(widget.clone());
            }
        }
        self.shown.borrow_mut().insert(shown_key(widget));
        self.ended.set(false);
        self.rebuild();
        let entries = self.entries.borrow();
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.widget.state_key == widget.state_key)
        {
            entry.dock.show(host);
            entry.stack.set_visible_child_name("live");
        }
    }

    // The widgets in display order: pinned first, then the user's own, at most `MAX_STRIP`.
    fn wanted(&self) -> Vec<(RoomWidget, bool)> {
        let pinned = self.pinned.borrow();
        let local = self.local.borrow();
        let mut wanted: Vec<(RoomWidget, bool)> = pinned
            .iter()
            .map(|widget| (widget.clone(), false))
            .collect();
        for widget in local.iter() {
            if !wanted
                .iter()
                .any(|(kept, _)| kept.state_key == widget.state_key)
            {
                wanted.push((widget.clone(), true));
            }
        }
        wanted.truncate(MAX_STRIP);
        wanted
    }

    // Keeps the slot of a widget whose URL didn't change, so its live view keeps running.
    fn rebuild(self: &Rc<Self>) {
        let wanted = self.wanted();
        let mut old = self.entries.take();
        let mut entries = Vec::new();
        for (widget, local) in wanted {
            let kept = old.iter().position(|entry| {
                entry.widget.state_key == widget.state_key && entry.widget.url == widget.url
            });
            let entry = match kept {
                Some(at) => {
                    let mut entry = old.remove(at);
                    entry.local = local;
                    entry
                }
                None => self.entry(widget, local),
            };
            entries.push(entry);
        }
        for gone in old {
            gone.dock.end();
            self.root.remove(&gone.stack);
        }
        for entry in &entries {
            if entry.stack.parent().is_none() {
                self.root.append(&entry.stack);
            }
        }
        let mut previous: Option<gtk::Widget> = None;
        for entry in &entries {
            self.root
                .reorder_child_after(&entry.stack, previous.as_ref());
            previous = Some(entry.stack.clone().upcast());
        }
        let any = !entries.is_empty();
        self.entries.replace(entries);
        if let Some(run) = self.on_change.borrow().as_ref() {
            run(any);
        }
        if self.root.is_mapped() {
            self.load_shown();
        }
    }

    fn entry(self: &Rc<Self>, widget: RoomWidget, local: bool) -> Entry {
        let name = widget.title.clone().unwrap_or_else(|| widget.name.clone());
        let label = gtk::Label::builder()
            .label(&name)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        label.add_css_class("dim-label");
        let show = gtk::Button::with_label(&gettextrs::gettext("Show"));
        show.set_halign(gtk::Align::Center);
        show.add_css_class("pill");
        show.update_property(&[gtk::accessible::Property::Label(&format!(
            "{} {}",
            gettextrs::gettext("Show"),
            name
        ))]);
        let wait = gtk::Box::new(gtk::Orientation::Vertical, 8);
        wait.set_valign(gtk::Align::Center);
        wait.append(&label);
        wait.append(&show);
        let dock = Dock::new();
        let stack = gtk::Stack::builder().hexpand(true).vexpand(true).build();
        stack.add_named(&wait, Some("wait"));
        stack.add_named(dock.widget(), Some("live"));
        stack.set_visible_child_name("wait");
        let weak = Rc::downgrade(self);
        let key = widget.state_key.clone();
        dock.on_empty(weak!(stack, move || {
            stack.set_visible_child_name("wait");
            if let Some(strip) = weak.upgrade() {
                strip.closed(&key);
            }
        }));
        let weak = Rc::downgrade(self);
        let key = widget.state_key.clone();
        show.connect_clicked(move |_| {
            if let Some(strip) = weak.upgrade() {
                strip.load(&key, true);
            }
        });
        Entry {
            widget,
            stack,
            dock,
            local,
        }
    }

    fn closed(self: &Rc<Self>, key: &str) {
        // Ending on unmap isn't a close by the user, so the widget loads again when the tab shows.
        if !self.root.is_mapped() {
            return;
        }
        self.shown
            .borrow_mut()
            .retain(|shown| shown_state_key(shown) != key);
        let local = self
            .entries
            .borrow()
            .iter()
            .any(|entry| entry.widget.state_key == key && entry.local);
        if local {
            self.local
                .borrow_mut()
                .retain(|widget| widget.state_key != key);
            let strip = Rc::clone(self);
            glib::idle_add_local_once(move || {
                if !strip.ended.get() {
                    strip.rebuild();
                }
            });
        }
    }

    // Loads each widget the user showed in this run, and each whose host the user allowed.
    fn load_shown(self: &Rc<Self>) {
        if !crate::settings::WIDGET_OPEN_EXTERNAL.get() {
            return;
        }
        let keys: Vec<String> = self
            .entries
            .borrow()
            .iter()
            .filter(|entry| entry.dock.host().is_none())
            .map(|entry| entry.widget.state_key.clone())
            .collect();
        for key in keys {
            self.load(&key, false);
        }
    }

    // Sets the URL and loads the widget at `key`. With `asked` the user chose Show and the host
    // question can appear. Otherwise only a widget shown earlier or from an allowed host loads.
    fn load(self: &Rc<Self>, key: &str, asked: bool) {
        let Some(room) = self.room.borrow().room.clone() else {
            return;
        };
        let encrypted = self.room.borrow().encrypted;
        let found = self.entries.borrow().iter().find_map(|entry| {
            (entry.widget.state_key == key).then(|| {
                (
                    entry.widget.clone(),
                    entry.stack.clone(),
                    Rc::clone(&entry.dock),
                )
            })
        });
        let Some((widget, stack, dock)) = found else {
            return;
        };
        // A view that runs elsewhere, such as in a separate window, stays there.
        if !asked && crate::widgets_embed::live_host(&room, &widget).is_some() {
            return;
        }
        let question = if asked {
            crate::room_widgets::Question::Ask
        } else if self.shown.borrow().contains(&shown_key(&widget)) {
            crate::room_widgets::Question::Answered
        } else {
            crate::room_widgets::Question::OnlyAllowed
        };
        let (weak, weak_stack, weak_dock) =
            (Rc::downgrade(self), stack.downgrade(), Rc::downgrade(&dock));
        let shown = widget.clone();
        crate::room_widgets::with_embed_url(
            &stack,
            &room.clone(),
            &widget,
            encrypted,
            question,
            move |parent, url| {
                // The tab can close, or the strip refill, while the consent shows.
                let (Some(strip), Some(stack), Some(dock)) =
                    (weak.upgrade(), weak_stack.upgrade(), weak_dock.upgrade())
                else {
                    return;
                };
                if !strip.contains_dock(&dock) {
                    return;
                }
                let Some(host) = crate::widgets_embed::widget_host(parent, &room, &shown, url)
                else {
                    return;
                };
                dock.show(&host);
                stack.set_visible_child_name("live");
                strip.shown.borrow_mut().insert(shown_key(&shown));
            },
        );
    }

    fn contains_dock(&self, dock: &Rc<Dock>) -> bool {
        !self.ended.get()
            && self
                .entries
                .borrow()
                .iter()
                .any(|entry| Rc::ptr_eq(&entry.dock, dock))
    }

    pub(super) fn end(&self) {
        self.ended.set(true);
        for entry in self.entries.borrow().iter() {
            entry.dock.end();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room_widgets::test_widget;

    #[test]
    fn new_address_not_shown() {
        let first = test_widget("https://trusted.example/w", "W", "m.custom");
        let mut moved = first.clone();
        moved.url = "https://evil.example/w".to_owned();
        assert_eq!(shown_key(&first), shown_key(&first.clone()));
        assert_ne!(shown_key(&first), shown_key(&moved));
    }

    #[test]
    fn close_forgets_widget_addresses() {
        let first = test_widget("https://trusted.example/w", "W", "m.custom");
        assert_eq!(shown_state_key(&shown_key(&first)), "w1");
    }
}
