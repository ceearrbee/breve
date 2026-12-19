//! Header bar of a pane, with the buddy list button and the tabs or one name in the middle.
//! The selected room tab lends it its tools.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::domain::masthead::{self, Title};
use crate::room_tab::RoomTab;

const TABS: &str = "tabs";
const NAME: &str = "name";

#[derive(Debug)]
pub(crate) struct PaneHeader {
    slot: adw::Bin,
    bar: adw::HeaderBar,
    row: gtk::Box,
    title: adw::WindowTitle,
    middle: gtk::Stack,
    tabs_slot: adw::Bin,
    tools: adw::Bin,
    lent: RefCell<glib::WeakRef<RoomTab>>,
    look: RefCell<Option<(glib::WeakRef<RoomTab>, glib::SignalHandlerId)>>,
    name_binding: RefCell<Option<glib::Binding>>,
    home: Cell<bool>,
    cover_title: RefCell<Option<String>>,
    view: glib::WeakRef<adw::TabView>,
    strip: glib::WeakRef<adw::TabBar>,
}

impl PaneHeader {
    pub(crate) fn follow(view: &adw::TabView) -> Rc<Self> {
        let title = adw::WindowTitle::new(&gettextrs::gettext("Breve"), "");
        let tabs_slot = adw::Bin::new();
        tabs_slot.set_hexpand(true);
        let middle = gtk::Stack::new();
        middle.set_hhomogeneous(false);
        middle.set_hexpand(true);
        middle.add_named(&title, Some(NAME));
        middle.add_named(&tabs_slot, Some(TABS));
        let tools = adw::Bin::new();
        // A bar centers its title between its two sides and a button on one side takes its width
        // twice. Use one title across the whole width and let the sides hold only the window
        // controls.
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.set_hexpand(true);
        row.append(&middle);
        row.append(&tools);
        let bar = adw::HeaderBar::new();
        bar.add_css_class("focus-region");
        bar.set_title_widget(Some(&row));
        let slot = adw::Bin::new();
        slot.add_css_class("pane-header");
        slot.set_child(Some(&bar));
        let header = Rc::new(Self {
            slot,
            bar,
            row,
            title,
            middle,
            tabs_slot,
            tools,
            lent: RefCell::new(glib::WeakRef::new()),
            look: RefCell::new(None),
            name_binding: RefCell::new(None),
            home: Cell::new(false),
            cover_title: RefCell::new(None),
            view: view.downgrade(),
            strip: glib::WeakRef::new(),
        });
        // This reference is weak: the window holds the bar, and the view must not.
        let follower = Rc::downgrade(&header);
        view.connect_selected_page_notify(move |view| {
            if let Some(header) = follower.upgrade() {
                header.show(view);
            }
        });
        header.show(view);
        header
    }

    pub(crate) fn add_status(&self, status: &impl IsA<gtk::Widget>) {
        self.row.append(status);
    }

    pub(crate) fn widget(&self) -> &adw::Bin {
        &self.slot
    }

    pub(crate) fn set_window_buttons(&self, start: bool, end: bool) {
        self.bar.set_show_start_title_buttons(start);
        self.bar.set_show_end_title_buttons(end);
    }

    /// Only a window of conversations offers the button, while the pane docked beside the list
    /// doesn't.
    pub(crate) fn offer_buddy_list(&self) {
        let label = gettextrs::gettext("Show Buddy List");
        let (content, badge) = crate::shell::count_badge::counted_icon("sidebar-show-symbolic");
        let button = gtk::Button::builder()
            .child(&content)
            .action_name("app.show-roster")
            .tooltip_text(&label)
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        let shown = button.downgrade();
        let show = move || {
            if let Some(button) = shown.upgrade() {
                crate::shell::count_badge::show(
                    &badge,
                    &button,
                    crate::application::unread_total(),
                );
            }
        };
        show();
        crate::application::listen(&button, crate::application::Signal::Unread, show);
        self.row.prepend(&button);
    }

    /// Offers the main menu at the end of the bar. A window of conversations has no other way to
    /// reach it.
    pub(crate) fn offer_main_menu(&self, menu: &gtk::gio::MenuModel) {
        let label = gettextrs::gettext("Main menu");
        // Primary, so F10 opens it as the tooltip says.
        let button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(menu)
            .primary(true)
            .tooltip_text(gettextrs::gettext("Main menu (F10)"))
            .css_classes(["flat"])
            .build();
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
        crate::window::follow_updates(&button);
        self.row.append(&button);
    }

    pub(crate) fn host_tabs(self: &Rc<Self>, toolbar: &adw::ToolbarView, strip: &adw::TabBar) {
        self.strip.set(Some(strip));
        self.place_strip(toolbar, strip, crate::settings::tab_position());
        for property in ["tabs-revealed", "visible"] {
            let header = Rc::downgrade(self);
            strip.connect_notify_local(Some(property), move |_, _| {
                if let Some(header) = header.upgrade() {
                    header.show_middle();
                }
            });
        }
        let header = Rc::downgrade(self);
        crate::support::widgets::settings_listener_for(
            strip,
            "tab-position",
            crate::settings::TAB_POSITION_KEYS,
            glib::clone!(
                #[weak]
                toolbar,
                #[weak]
                strip,
                move |_| {
                    if let Some(header) = header.upgrade() {
                        header.place_strip(&toolbar, &strip, crate::settings::tab_position());
                    }
                }
            ),
        );
    }

    fn place_strip(
        &self,
        toolbar: &adw::ToolbarView,
        strip: &adw::TabBar,
        position: crate::settings::TabPosition,
    ) {
        let top = position == crate::settings::TabPosition::Top;
        if top {
            if strip.parent().as_ref() != Some(self.tabs_slot.upcast_ref()) {
                crate::room_tab::release(strip);
                self.tabs_slot.set_child(Some(strip));
            }
            strip.add_css_class("inline");
        } else {
            if strip.parent().as_ref() == Some(self.tabs_slot.upcast_ref()) {
                self.tabs_slot.set_child(None::<&gtk::Widget>);
            }
            strip.remove_css_class("inline");
            place_tab_bar(toolbar, strip, crate::settings::TabPosition::Bottom);
        }
        self.show_middle();
    }

    fn show_middle(&self) {
        let strip = self.strip.upgrade();
        let top = strip
            .as_ref()
            .is_some_and(|strip| strip.parent().as_ref() == Some(self.tabs_slot.upcast_ref()));
        let shown = strip
            .as_ref()
            .is_some_and(|strip| strip.is_visible() && strip.is_tabs_revealed());
        let page = match masthead::title(top, shown, self.home.get()) {
            Title::Tabs => TABS,
            Title::Name => NAME,
        };
        self.middle.set_visible_child_name(page);
    }

    /// A page over the tabs. The bar shows its title and lends none of the hidden tab's tools.
    pub(crate) fn set_cover(&self, title: Option<String>) {
        self.home.set(title.is_some());
        self.cover_title.replace(title);
        if let Some(view) = self.view.upgrade() {
            self.show(&view);
        }
    }

    fn show(&self, view: &adw::TabView) {
        let page = view.selected_page().filter(|_| !self.home.get());
        let next = page
            .as_ref()
            .and_then(|page| page.child().downcast::<RoomTab>().ok());
        let previous = self.lent.borrow().upgrade();
        if let Some(previous) = previous.filter(|tab| Some(tab) != next.as_ref()) {
            self.give_back(&previous);
        }
        if let Some(binding) = self.name_binding.take() {
            binding.unbind();
        }
        match &page {
            Some(page) => {
                let binding = page
                    .bind_property("title", &self.title, "title")
                    .sync_create()
                    .build();
                self.name_binding.replace(Some(binding));
            }
            None if self.home.get() => self
                .title
                .set_title(self.cover_title.borrow().as_deref().unwrap_or_default()),
            None => self.title.set_title(&gettextrs::gettext("Breve")),
        }
        if let Some(tab) = &next {
            if self.lent.borrow().upgrade().as_ref() != Some(tab) {
                self.tools.set_child(Some(&tab.lend_tools()));
                self.lent.replace(tab.downgrade());
            }
            self.watch_look(tab);
            self.bar.add_css_class("room-header");
        } else {
            self.lent.replace(glib::WeakRef::new());
            self.unwatch_look();
            self.mirror_look(&[]);
            self.bar.remove_css_class("room-header");
        }
        self.show_middle();
    }

    // Returns the tools of `tab`, unless another bar holds them now, such as when the tab moved to
    // another pane or window and its new bar selected it first.
    fn give_back(&self, tab: &RoomTab) {
        self.unwatch_look();
        let tools = tab.tools();
        let ours = self.tools.child().as_ref() == Some(tools.upcast_ref());
        if ours {
            self.tools.set_child(None::<&gtk::Widget>);
        }
        if ours || tools.parent().is_none() {
            tab.take_back_tools();
        }
        self.lent.replace(glib::WeakRef::new());
    }

    // Mirrors the room classes (tint, skin, background) onto the slot, which lets the room's
    // rules reach its bar. One watch at a time.
    fn watch_look(&self, tab: &RoomTab) {
        self.unwatch_look();
        self.mirror_look(&room_classes(tab));
        let slot = self.slot.downgrade();
        let id = tab.connect_notify_local(Some("css-classes"), move |tab, _| {
            if let Some(slot) = slot.upgrade() {
                set_room_classes(&slot, &room_classes(tab));
            }
        });
        self.look.replace(Some((tab.downgrade(), id)));
    }

    fn unwatch_look(&self) {
        if let Some((tab, id)) = self.look.take() {
            if let Some(tab) = tab.upgrade() {
                tab.disconnect(id);
            }
        }
    }

    fn mirror_look(&self, classes: &[String]) {
        set_room_classes(&self.slot, classes);
    }
}

fn place_tab_bar(
    toolbar: &adw::ToolbarView,
    bar: &adw::TabBar,
    position: crate::settings::TabPosition,
) {
    if bar.parent().is_some() {
        toolbar.remove(bar);
    }
    match position {
        crate::settings::TabPosition::Top => toolbar.add_top_bar(bar),
        crate::settings::TabPosition::Bottom => toolbar.add_bottom_bar(bar),
    }
}

fn room_classes(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    look_classes(&widget.css_classes())
}

fn look_classes(classes: &[glib::GString]) -> Vec<String> {
    classes
        .iter()
        .filter(|class| {
            ["room-tint-", "room-skin-", "room-bg-"]
                .iter()
                .any(|prefix| class.starts_with(prefix))
        })
        .map(ToString::to_string)
        .collect()
}

fn set_room_classes(slot: &adw::Bin, classes: &[String]) {
    for old in room_classes(slot) {
        slot.remove_css_class(&old);
    }
    for class in classes {
        slot.add_css_class(class);
    }
}

#[cfg(test)]
mod tests {
    use adw::subclass::prelude::*;

    use super::*;

    #[test]
    fn room_classes_only_reach_bar() {
        let classes: Vec<glib::GString> = [
            "room-tint-teal",
            "room-skin-aero",
            "room-bg-abc",
            "room-zoom-abc",
            "background",
        ]
        .into_iter()
        .map(glib::GString::from)
        .collect();
        assert_eq!(
            look_classes(&classes),
            ["room-tint-teal", "room-skin-aero", "room-bg-abc"]
        );
    }

    fn buddy_buttons(widget: &impl IsA<gtk::Widget>) -> usize {
        let mut found = 0;
        let mut stack = vec![widget.as_ref().clone()];
        while let Some(current) = stack.pop() {
            let raises = current
                .downcast_ref::<gtk::Button>()
                .and_then(gtk::Button::action_name)
                .is_some_and(|name| name == "app.show-roster");
            found += usize::from(raises);
            let mut child = current.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        found
    }

    fn menu_lines(source: &str) -> Vec<&str> {
        let start = source.find("menu primary_menu {").expect("a main menu");
        let block = &source[start..];
        let end = block.find("\n}\n").expect("the menu ends");
        block[..end]
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect()
    }

    #[test]
    fn windows_share_main_menu() {
        let chat = menu_lines(include_str!("../chat_window.blp"));
        let main = menu_lines(include_str!("../window.blp"));
        assert!(chat.len() > 10, "the menu was read");
        assert_eq!(chat, main);
    }

    fn main_menu_button(window: &crate::chat_window::ChatWindow) -> Option<gtk::MenuButton> {
        let header = window.imp().header.borrow().clone().expect("a bar");
        let mut stack = vec![header.widget().clone().upcast::<gtk::Widget>()];
        while let Some(current) = stack.pop() {
            if let Some(button) = current
                .downcast_ref::<gtk::MenuButton>()
                .filter(|button| button.menu_model().is_some() && button.is_primary())
            {
                return Some(button.clone());
            }
            let mut child = current.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        None
    }

    #[test]
    fn conversation_window_menu_button() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = crate::chat_window::ChatWindow::new(&app);
        assert!(main_menu_button(&window).is_some());
        window.destroy();
    }

    #[test]
    fn opened_menu_clears_other_windows() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        crate::settings::MAIN_MENU_SEEN.set("");
        let app = crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.set_default();
        let first = crate::chat_window::ChatWindow::new(&app);
        let second = crate::chat_window::ChatWindow::new(&app);
        let other = main_menu_button(&second).expect("a main menu");
        assert!(other.has_css_class("menu-news"), "first run");
        main_menu_button(&first)
            .expect("a main menu")
            .set_active(true);
        assert!(
            !other.has_css_class("menu-news"),
            "seen in the first window"
        );
        first.destroy();
        second.destroy();
    }

    #[test]
    fn conversation_menu_shows_news() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        crate::settings::MAIN_MENU_SEEN.set("");
        let app = crate::test_support::test_app();
        let window = crate::chat_window::ChatWindow::new(&app);
        let button = main_menu_button(&window).expect("a main menu");
        assert!(button.has_css_class("menu-news"), "first run");
        button.set_active(true);
        button.set_active(false);
        assert!(!button.has_css_class("menu-news"), "opened");
        crate::window::show_update_on(&button, Some("9.9.9"));
        assert!(button.has_css_class("menu-news"), "an update");
        window.destroy();
    }

    #[test]
    fn bar_rejects_foreign_tools() {
        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let one = crate::chat_window::ChatWindow::new(&app);
        let two = crate::chat_window::ChatWindow::new(&app);
        let first = one.imp().header.borrow().clone().expect("a bar");
        let second = two.imp().header.borrow().clone().expect("a bar");
        let room = crate::test_support::room_object("!moved:example.org", "Moved");
        one.add_or_focus(&room, crate::chat_window::Raise::Now);
        crate::test_support::pump();
        let tab = one
            .imp()
            .tab_view
            .nth_page(0)
            .child()
            .downcast::<RoomTab>()
            .expect("a room tab");
        // The destination selects the tab before the source releases it.
        second.tools.set_child(Some(&tab.lend_tools()));
        second.lent.replace(tab.downgrade());
        first.give_back(&tab);
        assert_eq!(
            tab.tools().parent().as_ref(),
            Some(second.tools.upcast_ref())
        );
        assert!(!tab.imp().room_header.get_visible());
        one.destroy();
        two.destroy();
    }

    #[test]
    fn conversation_window_offers_buddy_list() {
        use crate::test_support::room_object as room;

        skip_without_gtk!();
        let app = crate::test_support::test_app();
        let window = crate::chat_window::ChatWindow::new(&app);
        let header = window.imp().header.borrow().clone().expect("a bar");
        assert_eq!(buddy_buttons(header.widget()), 1, "no tab yet");

        window.add_or_focus(
            &room("!first:example.org", "First"),
            crate::chat_window::Raise::Now,
        );
        crate::test_support::pump();
        let first_tab = window
            .imp()
            .tab_view
            .nth_page(0)
            .child()
            .downcast::<RoomTab>()
            .expect("a room tab");
        assert_eq!(
            header.tools.child().as_ref(),
            Some(first_tab.tools().upcast_ref())
        );
        assert!(!first_tab.imp().room_header.get_visible());

        window.add_or_focus(
            &room("!second:example.org", "Second"),
            crate::chat_window::Raise::Now,
        );
        crate::test_support::pump();
        assert_eq!(buddy_buttons(header.widget()), 1);
        assert_eq!(
            first_tab.tools().parent().as_ref(),
            Some(first_tab.imp().tools_home.upcast_ref())
        );
        assert!(first_tab.imp().room_header.get_visible());
        window.destroy();
    }

    #[test]
    fn top_tabs_sit_in_bar() {
        skip_without_gtk!();
        let view = adw::TabView::new();
        let header = PaneHeader::follow(&view);
        let toolbar = adw::ToolbarView::new();
        let strip = adw::TabBar::builder().view(&view).build();
        header.host_tabs(&toolbar, &strip);
        let top = crate::settings::tab_position() == crate::settings::TabPosition::Top;
        assert_eq!(
            strip.parent().as_ref() == Some(header.tabs_slot.upcast_ref()),
            top
        );
        assert_eq!(strip.has_css_class("inline"), top);
        assert_eq!(
            header.bar.title_widget().as_ref(),
            Some(header.row.upcast_ref())
        );
        assert_eq!(
            header.middle.visible_child_name().as_deref(),
            Some(NAME),
            "no tabs"
        );
    }

    #[test]
    fn bottom_tabs_keep_bar_name() {
        use crate::settings::TabPosition;

        skip_without_gtk!();
        let view = adw::TabView::new();
        let header = PaneHeader::follow(&view);
        let toolbar = adw::ToolbarView::new();
        let strip = adw::TabBar::builder().view(&view).build();
        header.host_tabs(&toolbar, &strip);
        header.place_strip(&toolbar, &strip, TabPosition::Bottom);
        assert_ne!(strip.parent().as_ref(), Some(header.tabs_slot.upcast_ref()));
        assert!(!strip.has_css_class("inline"));
        assert_eq!(header.middle.visible_child_name().as_deref(), Some(NAME));
        header.place_strip(&toolbar, &strip, TabPosition::Top);
        assert_eq!(strip.parent().as_ref(), Some(header.tabs_slot.upcast_ref()));
        assert!(strip.has_css_class("inline"));
    }

    #[test]
    fn view_holds_no_bar_strongly() {
        skip_without_gtk!();
        let view = adw::TabView::new();
        let header = PaneHeader::follow(&view);
        let toolbar = adw::ToolbarView::new();
        let strip = adw::TabBar::builder().view(&view).build();
        header.host_tabs(&toolbar, &strip);
        let weak = Rc::downgrade(&header);
        drop(header);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn docked_bar_no_buddy_button() {
        skip_without_gtk!();
        let view = adw::TabView::new();
        let header = PaneHeader::follow(&view);
        assert_eq!(buddy_buttons(header.widget()), 0);
    }

    #[test]
    fn home_replaces_tab_bar() {
        skip_without_gtk!();
        let view = adw::TabView::new();
        let page = view.append(&gtk::Label::new(None));
        page.set_title("Other");
        let header = PaneHeader::follow(&view);
        assert_eq!(header.title.title(), "Other");
        header.set_cover(Some("Home".to_owned()));
        assert_eq!(header.title.title(), "Home");
        assert!(header.tools.child().is_none());
        assert!(!header.bar.has_css_class("room-header"));
        header.set_cover(None);
        assert_eq!(header.title.title(), "Other");
        // A space page covers the tabs too, so the bar shows its name and none of the tab's tools.
        header.set_cover(Some("Games".to_owned()));
        assert_eq!(header.title.title(), "Games");
        assert!(header.tools.child().is_none());
    }
}
