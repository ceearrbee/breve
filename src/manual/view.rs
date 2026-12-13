//! The widgets of the manual window: the sidebar, the search, and one page.

use std::cell::RefCell;

use adw::prelude::*;

use super::pages;
use super::parse::{Block, Page};

pub(super) const MEASURE: i32 = 720;

fn groups() -> [(&'static str, String); 3] {
    [
        ("first", gettextrs::gettext("Start here")),
        ("daily", gettextrs::gettext("Use Breve")),
        ("care", gettextrs::gettext("Your account and this device")),
    ]
}

struct View {
    split: adw::NavigationSplitView,
    list: gtk::ListBox,
    content: adw::NavigationPage,
    scroller: gtk::ScrolledWindow,
}

// The open window's parts, held weakly so a closed window frees the page and its image textures.
struct WeakView {
    split: glib::WeakRef<adw::NavigationSplitView>,
    list: glib::WeakRef<gtk::ListBox>,
    content: glib::WeakRef<adw::NavigationPage>,
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
}

impl WeakView {
    fn of(view: &View) -> Self {
        Self {
            split: view.split.downgrade(),
            list: view.list.downgrade(),
            content: view.content.downgrade(),
            scroller: view.scroller.downgrade(),
        }
    }

    fn upgrade(&self) -> Option<View> {
        Some(View {
            split: self.split.upgrade()?,
            list: self.list.upgrade()?,
            content: self.content.upgrade()?,
            scroller: self.scroller.upgrade()?,
        })
    }
}

thread_local! {
    static VIEW: RefCell<Option<WeakView>> = const { RefCell::new(None) };
}

fn live_view() -> Option<View> {
    VIEW.with(|view| view.borrow().as_ref().and_then(WeakView::upgrade))
}

fn sidebar_list() -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.set_header_func(|row, before| {
        let group = row.widget_name();
        let changed = before.is_none_or(|before| before.widget_name() != group);
        let heading = groups()
            .into_iter()
            .find(|(id, _)| group == *id)
            .map(|(_, heading)| heading);
        row.set_header(
            match (changed, heading) {
                (true, Some(heading)) => {
                    let label = crate::support::widgets::heading_label(&heading, 2);
                    label.set_xalign(0.0);
                    label.add_css_class("heading");
                    label.set_margin_top(12);
                    label.set_margin_start(12);
                    label.set_margin_bottom(4);
                    Some(label)
                }
                _ => None,
            }
            .as_ref(),
        );
    });
    list.append(&sidebar_row(&super::learn::title(), "top"));
    for page in sidebar_order() {
        list.append(&sidebar_row(
            &page.title,
            page.group.as_deref().unwrap_or("top"),
        ));
    }
    list
}

fn sidebar_row(title: &str, group: &str) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    let label = gtk::Label::new(Some(title));
    label.set_xalign(0.0);
    label.set_wrap(true);
    row.set_child(Some(&label));
    row.set_widget_name(group);
    row
}

// Filters `list` as the user types in `search`. With no match the `no_results` page replaces
// `scroll`. Enter opens the first page.
fn connect_search(
    search: &gtk::SearchEntry,
    list: &gtk::ListBox,
    scroll: &gtk::ScrolledWindow,
    no_results: &adw::StatusPage,
) {
    let (filter_list, filter_scroll, no_results) =
        (list.clone(), scroll.clone(), no_results.clone());
    search.connect_search_changed(move |entry| {
        let any = filter(&filter_list, &entry.text());
        filter_scroll.set_visible(any);
        no_results.set_visible(!any);
        if !any {
            crate::support::announce::announce(
                entry,
                &gettextrs::gettext("No Results"),
                gtk::AccessibleAnnouncementPriority::Medium,
            );
        }
    });
    let first_list = list.clone();
    search.connect_activate(move |entry| {
        let shown = shown_rows(&entry.text());
        if let Some(row) = shown
            .iter()
            .position(|shown| *shown)
            .and_then(|index| i32::try_from(index).ok())
            .and_then(|index| first_list.row_at_index(index))
        {
            row.emit_activate();
        }
    });
}

pub(super) fn build() -> adw::Window {
    let list = sidebar_list();

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search the manual"))
        .margin_start(8)
        .margin_end(8)
        .margin_bottom(6)
        .build();
    let no_results = adw::StatusPage::builder()
        .icon_name("edit-find-symbolic")
        .title(gettextrs::gettext("No Results"))
        .description(gettextrs::gettext("No manual pages match your search."))
        .vexpand(true)
        .visible(false)
        .css_classes(["compact"])
        .build();
    let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_box.append(&search);
    sidebar_box.append(&no_results);
    let sidebar_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    sidebar_box.append(&sidebar_scroll);
    let sidebar_view = adw::ToolbarView::new();
    sidebar_view.add_top_bar(&adw::HeaderBar::new());
    sidebar_view.set_content(Some(&sidebar_box));
    let sidebar = adw::NavigationPage::builder()
        .title(gettextrs::gettext("Breve Help"))
        .child(&sidebar_view)
        .build();

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let content_view = adw::ToolbarView::new();
    content_view.add_top_bar(&adw::HeaderBar::new());
    content_view.set_content(Some(&scroller));
    let content = adw::NavigationPage::builder()
        .title(gettextrs::gettext("Breve Help"))
        .child(&content_view)
        .build();

    let split = adw::NavigationSplitView::builder()
        .sidebar(&sidebar)
        .content(&content)
        .sidebar_width_fraction(0.26)
        .min_sidebar_width(200.0)
        .max_sidebar_width(300.0)
        .build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&split));
    let window = adw::Window::builder()
        .title(gettextrs::gettext("Breve Help"))
        .default_width(960)
        .default_height(720)
        .content(&toasts)
        .build();
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        700.0,
        adw::LengthUnit::Sp,
    ));
    breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(breakpoint);
    crate::support::widgets::close_on_ctrl_w(&window);

    list.connect_row_activated(|_, row| {
        if let Some(id) = row_id(row) {
            open(&id);
        }
    });
    connect_search(&search, &list, &sidebar_scroll, &no_results);

    let view = View {
        split,
        list,
        content,
        scroller,
    };
    VIEW.with(|slot| slot.replace(Some(WeakView::of(&view))));
    window
}

fn row_id(row: &gtk::ListBoxRow) -> Option<String> {
    entry_id(usize::try_from(row.index()).ok()?)
}

fn entry_id(index: usize) -> Option<String> {
    match index.checked_sub(1) {
        None => Some(super::learn::ID.to_owned()),
        Some(page) => sidebar_order().get(page).map(|page| page.id.clone()),
    }
}

fn sidebar_order() -> Vec<&'static Page> {
    let all = pages::all();
    let mut order: Vec<&Page> = all.iter().filter(|page| page.id == "index").collect();
    for (group, _) in groups() {
        order.extend(
            all.iter()
                .filter(|page| page.group.as_deref() == Some(group)),
        );
    }
    let rest: Vec<&Page> = all
        .iter()
        .filter(|page| page.id != "index" && !order.iter().any(|seen| seen.id == page.id))
        .collect();
    order.extend(rest);
    order
}

// Whether each sidebar row's page holds `query`, in order: Learn Breve first. Case doesn't count.
fn shown_rows(query: &str) -> Vec<bool> {
    let query = crate::support::casefold::key(query);
    let holds = |text: &str| crate::support::casefold::contains(text, &query);
    std::iter::once(holds(&super::learn::search_words()))
        .chain(sidebar_order().iter().map(|page| holds(&page.plain_text())))
        .collect()
}

// Shows only the pages whose text contains `query` and returns whether any row is shown.
fn filter(list: &gtk::ListBox, query: &str) -> bool {
    let shown = shown_rows(query);
    let mut index = 0;
    while let Some(row) = list.row_at_index(index) {
        let visible = usize::try_from(index)
            .ok()
            .and_then(|at| shown.get(at))
            .copied()
            .unwrap_or(false);
        row.set_visible(visible);
        index += 1;
    }
    shown.contains(&true)
}

pub(super) fn show(_window: &adw::Window, target: &str) {
    open(target);
}

fn open(target: &str) {
    let (id, section) = target.split_once('#').unwrap_or((target, ""));
    if id == super::learn::ID {
        open_learn();
        return;
    }
    let page = pages::find(id).or_else(|| pages::find("index"));
    let Some(page) = page else {
        return;
    };
    let Some(view) = live_view() else {
        return;
    };
    let body = render(page);
    view.scroller.set_child(Some(&body));
    // An image that can shrink has no minimum height. The page must have its natural height,
    // or an image gets none.
    if let Some(viewport) = view.scroller.child().and_downcast::<gtk::Viewport>() {
        viewport.set_vscroll_policy(gtk::ScrollablePolicy::Natural);
    }
    view.content.set_title(&page.title);
    view.split.set_show_content(true);
    let order = sidebar_order();
    if let Some(index) = order.iter().position(|entry| entry.id == page.id) {
        if let Some(row) = i32::try_from(index + 1)
            .ok()
            .and_then(|i| view.list.row_at_index(i))
        {
            view.list.select_row(Some(&row));
        }
    }
    scroll_to(&view.scroller, &body, section);
}

fn open_learn() {
    let Some(view) = live_view() else {
        return;
    };
    let body = super::learn::page();
    view.scroller.set_child(Some(&body));
    view.content.set_title(&super::learn::title());
    view.split.set_show_content(true);
    view.list.select_row(view.list.row_at_index(0).as_ref());
    scroll_to(&view.scroller, &body, "");
}

fn scroll_to(scroller: &gtk::ScrolledWindow, body: &gtk::Widget, section: &str) {
    let section = section.to_owned();
    let body = body.clone();
    // An idle can run before the first layout of a new page, where every heading is at the top. A
    // page that has a size is ready.
    let laid_out = body.clone();
    crate::support::laid_out::when_laid_out(
        scroller,
        move |_| crate::support::laid_out::has_size(&laid_out),
        move |scroller| {
            let adjustment = scroller.vadjustment();
            let target = (!section.is_empty())
                .then(|| find_named(&body, &section))
                .flatten()
                .and_then(|heading| heading.compute_point(&body, &gtk::graphene::Point::zero()))
                .map_or(0.0, |point| f64::from(point.y()));
            adjustment.set_value(target);
        },
    );
}

fn find_named(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(current) = child {
        if let Some(found) = find_named(&current, name) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

// A label for `markup` whose links open a manual page or a web page.
fn prose(markup: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_markup(markup);
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.set_selectable(false);
    for class in classes {
        label.add_css_class(class);
    }
    label.connect_activate_link(|_, uri| {
        if has_scheme(uri) {
            return glib::Propagation::Proceed;
        }
        open(uri);
        glib::Propagation::Stop
    });
    label
}

// Whether `uri` names a scheme such as `https:` or `matrix:`, which the system opens.
fn has_scheme(uri: &str) -> bool {
    uri.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

fn render(page: &Page) -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 10);
    column.set_margin_top(24);
    column.set_margin_bottom(36);
    column.set_margin_start(24);
    column.set_margin_end(24);
    let title = crate::support::widgets::heading_label(&page.title, 1);
    title.add_css_class("title-1");
    title.set_xalign(0.0);
    title.set_wrap(true);
    column.append(&title);
    if !page.desc.is_empty() {
        column.append(&prose(&glib::markup_escape_text(&page.desc), &["dimmed"]));
    }
    for block in &page.blocks {
        column.append(&render_block(block));
    }
    adw::Clamp::builder()
        .maximum_size(MEASURE)
        .child(&column)
        .build()
        .upcast()
}

fn render_block(block: &Block) -> gtk::Widget {
    match block {
        Block::Heading { id, text } => {
            let label = crate::support::widgets::heading_label(text, 2);
            label.add_css_class("title-3");
            label.set_xalign(0.0);
            label.set_wrap(true);
            label.set_margin_top(14);
            label.set_widget_name(id);
            label.upcast()
        }
        Block::Para(markup) => prose(markup, &[]).upcast(),
        Block::Bullet(markup) => {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.set_margin_start(12);
            let dot = gtk::Label::new(Some("•"));
            dot.set_valign(gtk::Align::Start);
            row.append(&dot);
            let text = prose(markup, &[]);
            text.set_hexpand(true);
            row.append(&text);
            row.upcast()
        }
        Block::Term { term, meaning } => {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
            column.set_margin_start(12);
            column.append(&prose(term, &["heading"]));
            let text = prose(meaning, &[]);
            text.set_margin_start(12);
            column.append(&text);
            column.upcast()
        }
        Block::Links { group } => links(group).upcast(),
        Block::Figure { src, alt } => super::figure::picture(src, alt),
    }
}

fn links(group: &str) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    let members: Vec<&Page> = pages::all()
        .iter()
        .filter(|page| page.group.as_deref() == Some(group))
        .collect();
    for page in &members {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&page.title).as_str())
            .subtitle(glib::markup_escape_text(&page.desc).as_str())
            .activatable(true)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let id = page.id.clone();
        row.connect_activated(move |_| open(&id));
        list.append(&row);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_lists_pages_index_first() {
        let order = sidebar_order();
        assert_eq!(order.len(), pages::all().len());
        assert_eq!(order[0].id, "index");
        let mut ids: Vec<&str> = order.iter().map(|page| page.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), order.len());
    }

    #[test]
    fn search_filters_pages_by_words() {
        let all = shown_rows("");
        assert_eq!(all.len(), sidebar_order().len() + 1);
        assert!(all.iter().all(|shown| *shown));
        assert!(!shown_rows("zzqqxx-no-page-holds-this").contains(&true));
        assert_eq!(shown_rows("Breve"), shown_rows("breve"));
        assert!(shown_rows("  BREVE ").contains(&true));
    }

    #[test]
    fn learn_breve_matches_tour_tips() {
        for query in ["tour", "tips", "first steps", "walkthroughs"] {
            assert!(shown_rows(query)[0], "{query}");
        }
    }

    #[test]
    fn scheme_link_goes_to_system() {
        for uri in ["https://a.b", "mailto:a@b.c", "matrix:r/x:y", "help:breve"] {
            assert!(has_scheme(uri), "{uri}");
        }
        for uri in ["chat", "chat#composer", "index", "3d:x", ""] {
            assert!(!has_scheme(uri), "{uri}");
        }
    }

    #[gtk::test]
    fn filter_says_when_no_rows() {
        skip_without_gtk!();
        let list = sidebar_list();
        assert!(!filter(&list, "zzqqxx-no-page-holds-this"));
        assert!(list.row_at_index(0).is_some_and(|row| !row.is_visible()));
        assert!(filter(&list, ""));
        assert!(list.row_at_index(1).is_some_and(|row| row.is_visible()));
    }

    #[test]
    fn learn_breve_comes_first() {
        assert_eq!(entry_id(0).as_deref(), Some(super::super::learn::ID));
        assert_eq!(entry_id(1).as_deref(), Some("index"));
        let last = sidebar_order().len();
        assert!(entry_id(last).is_some());
        assert_eq!(entry_id(last + 1), None);
    }

    // The page holds the manual's image textures, and the open window is their only owner.
    #[test]
    fn closed_manual_frees_its_page() {
        skip_without_gtk!();
        let window = build();
        open("index");
        let scroller = live_view().expect("an open manual").scroller.downgrade();
        assert!(scroller.upgrade().is_some());
        window.destroy();
        drop(window);
        crate::test_support::pump();
        assert!(live_view().is_none(), "nothing held");
        assert!(scroller.upgrade().is_none(), "page freed with window");
        open("index");
    }

    #[gtk::test]
    fn every_page_renders() {
        skip_without_gtk!();
        for page in pages::all() {
            let widget = render(page);
            assert!(widget.first_child().is_some(), "{}", page.id);
        }
    }

    #[test]
    #[ignore = "writes a PNG file; run it to see the manual window"]
    fn render_manual() {
        skip_without_gtk!();
        crate::home::figures::load_style();
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        let window = build();
        open("home");
        crate::appearance::figures::shoot(window.upcast_ref(), &format!("{directory}/manual.png"));
    }
}
