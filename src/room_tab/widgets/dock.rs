//! One slot of a tab for a live widget: a name bar with pop-out and close buttons above the view.
//! The view ends when the slot unmaps (tab switch or closed panel). Pop-out moves it to a window.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::support::widgets::icon_button;
use crate::widgets_embed::WidgetHost;

pub(super) struct Dock {
    root: gtk::Box,
    title: gtk::Label,
    slot: adw::Bin,
    host: RefCell<Option<Rc<WidgetHost>>>,
    // Runs when the view leaves, whether by close, pop-out or end.
    on_empty: RefCell<Option<Box<dyn Fn()>>>,
}

impl Dock {
    pub(super) fn new() -> Rc<Self> {
        let title = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        title.add_css_class("caption-heading");
        let pop_out = icon_button(
            "window-new-symbolic",
            &gettextrs::gettext("Show in a Separate Window"),
        );
        let close = icon_button("window-close-symbolic", &gettextrs::gettext("Close Widget"));
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bar.set_margin_start(8);
        bar.set_margin_end(4);
        bar.set_margin_top(2);
        bar.set_margin_bottom(2);
        bar.append(&title);
        bar.append(&pop_out);
        bar.append(&close);
        let slot = adw::Bin::builder().hexpand(true).vexpand(true).build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("widget-dock");
        root.append(&bar);
        root.append(&slot);
        let dock = Rc::new(Self {
            root,
            title,
            slot,
            host: RefCell::default(),
            on_empty: RefCell::default(),
        });
        let weak = Rc::downgrade(&dock);
        dock.slot.connect_child_notify(move |slot| {
            if slot.child().is_some() {
                return;
            }
            if let Some(dock) = weak.upgrade() {
                dock.host.take();
                if let Some(on_empty) = dock.on_empty.borrow().as_ref() {
                    on_empty();
                }
            }
        });
        dock.root.connect_unmap(weak!(dock, move |_| {
            dock.end();
        }));
        let weak = Rc::downgrade(&dock);
        pop_out.connect_clicked(move |button| {
            let host = weak.upgrade().and_then(|dock| dock.host());
            if let Some(host) = host {
                crate::widgets_embed::host_in_window(button, &host);
            }
        });
        close.connect_clicked(weak!(dock, move |_| {
            dock.end();
        }));
        dock
    }

    pub(super) fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub(super) fn on_empty(&self, run: impl Fn() + 'static) {
        self.on_empty.replace(Some(Box::new(run)));
    }

    pub(super) fn host(&self) -> Option<Rc<WidgetHost>> {
        self.host.borrow().clone()
    }

    pub(super) fn show(&self, host: &Rc<WidgetHost>) {
        self.title.set_label(host.title());
        // There is no URL bar, so the name bar shows the host of the page.
        self.title.set_tooltip_text(Some(host.page_host()));
        host.show_in(&self.slot);
        self.host.replace(Some(Rc::clone(host)));
    }

    pub(super) fn end(&self) {
        let host = self.host.take();
        if let Some(host) = host.filter(|host| host.is_in(&self.slot)) {
            crate::widgets_embed::end(&host);
        }
    }
}
