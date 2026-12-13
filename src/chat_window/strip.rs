//! Tab strip of a window that holds conversations, with overview search, density and a tab menu.
//! Shared by the chat window and the docked single-window pane.

use super::*;
use crate::support::widgets::SetClass;

/// Follows a change of the "Filter open tabs" setting while the window is open.
pub(crate) fn bind_tab_search(overview: &adw::TabOverview) {
    overview.set_enable_search(crate::settings::layout_toggles().tab_filter);
    // Tied to the overview's lifetime. Each chat window runs this, and windows close.
    crate::support::widgets::settings_listener_for(
        overview,
        "tab-search",
        crate::settings::TAB_FILTER_KEYS,
        weak!(overview, move |_| overview.set_enable_search(
            crate::settings::layout_toggles().tab_filter
        )),
    );
}

/// Shrinks `bar` with one CSS class (`.tabs-tiny`) while more than `tab-tiny-after` rooms are
/// open. A class change stays off the path that rebuilds the tabs.
pub(crate) fn install_tab_density(bar: &adw::TabBar, view: &adw::TabView) {
    let apply = |bar: &adw::TabBar, n: i32| {
        let threshold = crate::settings::tab_tiny_after();
        bar.set_class("tabs-tiny", threshold > 0 && n > threshold);
    };
    apply(bar, view.n_pages());
    view.connect_n_pages_notify(weak!(bar, move |view| apply(&bar, view.n_pages())));
    // The theme sets the default threshold, and a theme change applies it again.
    crate::support::widgets::settings_listener_for(
        bar,
        "tab-density",
        crate::settings::TAB_DENSITY_KEYS,
        glib::clone!(
            #[weak]
            bar,
            #[weak]
            view,
            move |_| apply(&bar, view.n_pages())
        ),
    );
}

// Home stays in its window. Close Others closes no pinned tab.
fn tab_menu_state(home: bool, unpinned: u32, pinned: bool) -> (bool, bool) {
    let others = if pinned {
        unpinned
    } else {
        unpinned.saturating_sub(1)
    };
    (!home, others > 0)
}

/// The actions live on `window`. `AdwTabView` puts the menu in the tab bar, outside the view.
/// `setup-menu` also sends `None` on close, before the action runs. Only a real page is kept,
/// and weakly, to let a closed tab die before the next menu.
pub(crate) fn install_tab_menu(view: &adw::TabView, window: &impl IsA<gtk::Widget>) -> TabMenu {
    let target: std::rc::Rc<std::cell::RefCell<glib::WeakRef<adw::TabPage>>> =
        std::rc::Rc::default();
    let actions = gio::SimpleActionGroup::new();
    view.connect_setup_menu(glib::clone!(
        #[strong]
        target,
        #[weak]
        actions,
        move |view, page| {
            if let Some(page) = page {
                target.replace(page.downgrade());
                let (own, others) = tab_menu_state(
                    page.child().is::<crate::home::HomeView>(),
                    u32::try_from(view.n_pages() - view.n_pinned_pages()).unwrap_or(0),
                    page.is_pinned(),
                );
                let room = page.child().is::<RoomTab>();
                for (name, enabled) in [
                    ("another-view", own && room),
                    ("detach", own),
                    ("close", own),
                    ("close-others", others),
                ] {
                    if let Some(action) = crate::support::actions::simple_action(&actions, name) {
                        action.set_enabled(enabled);
                    }
                }
            }
        }
    ));

    for name in ["another-view", "detach", "close-others", "close"] {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(glib::clone!(
            #[weak]
            view,
            #[strong]
            target,
            move |_, _| {
                let Some(page) = target.borrow().upgrade().or_else(|| view.selected_page()) else {
                    return;
                };
                // Home is pinned to its window. The menu must not move or close it.
                if page.child().is::<crate::home::HomeView>() {
                    return;
                }
                match name {
                    "another-view" => {
                        if let Ok(tab) = page.child().downcast::<RoomTab>() {
                            open_another_view_beside(&tab);
                        }
                    }
                    "detach" => detach_page(&view, &page),
                    "close-others" => view.close_other_pages(&page),
                    _ => view.close_page(&page),
                }
            }
        ));
        actions.add_action(&action);
    }
    window.insert_action_group("tab", Some(&actions));

    let menu = tab_menu_model();
    view.set_menu_model(Some(&menu));
    TabMenu {
        menu,
        actions,
        target,
    }
}

pub(crate) fn tab_menu_model() -> gio::Menu {
    let menu = gio::Menu::new();
    let moves = gio::Menu::new();
    moves.append(
        Some(&gettextrs::gettext("_Open Another View")),
        Some("tab.another-view"),
    );
    moves.append(
        Some(&gettextrs::gettext("_Move to New Window")),
        Some("tab.detach"),
    );
    menu.append_section(None, &moves);
    let closes = gio::Menu::new();
    let close = gio::MenuItem::new(Some(&gettextrs::gettext("_Close Tab")), Some("tab.close"));
    close.set_attribute_value("accel", Some(&"<Control>w".to_variant()));
    closes.append_item(&close);
    closes.append(
        Some(&gettextrs::gettext("C_lose Other Tabs")),
        Some("tab.close-others"),
    );
    menu.append_section(None, &closes);
    menu
}

pub(crate) struct TabMenu {
    pub(crate) menu: gio::Menu,
    pub(crate) actions: gio::SimpleActionGroup,
    pub(crate) target: std::rc::Rc<std::cell::RefCell<glib::WeakRef<adw::TabPage>>>,
}

#[cfg(test)]
mod tests {
    use super::tab_menu_state;

    #[test]
    fn tab_menu_actionable_items_only() {
        assert_eq!(tab_menu_state(false, 3, false), (true, true));
        assert_eq!(tab_menu_state(false, 1, false), (true, false), "one tab");
        assert_eq!(tab_menu_state(true, 2, true), (false, true), "Home");
        assert_eq!(tab_menu_state(true, 0, true), (false, false), "Home alone");
    }

    #[test]
    fn tab_menu_follows_menu_rules() {
        use crate::support::menu_case::rules;
        let read = rules::sections(&super::tab_menu_model());
        assert!(rules::faults(&read).is_empty());
        assert_eq!(
            rules::plain_labels(&read),
            [
                vec!["Open Another View", "Move to New Window"],
                vec!["Close Tab", "Close Other Tabs"],
            ]
        );
        assert_eq!(read[1][0].accel.as_deref(), Some("<Control>w"));
    }

    #[test]
    fn tab_menu_header_capitalization() {
        skip_without_gtk!();
        let view = adw::TabView::new();
        let window = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let _ = super::install_tab_menu(&view, &window);
        let menu = view.menu_model().expect("a menu");
        assert!(crate::support::menu_case::broken(&menu).is_empty());
    }
}
