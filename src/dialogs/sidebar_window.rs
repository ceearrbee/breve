//! Shared Settings window with a page sidebar, used by Settings, Room Settings, profiles and About.
//! A surface with markup declares the same shell in Blueprint and takes behavior from here.

use adw::prelude::*;

pub(crate) const WIDTH: i32 = 960;
pub(crate) const HEIGHT: i32 = 720;

// Below this width the split collapses and the sidebar becomes a page you navigate back to.
const BREAK_WIDTH: f64 = 700.0;

pub(crate) struct SidebarWindow {
    pub window: adw::Window,
    pub split: adw::NavigationSplitView,
    pub sidebar_list: gtk::ListBox,
    pub stack: adw::ViewStack,
    /// The "?" button in the sidebar header. Hidden until a tour needs it.
    pub walk_button: gtk::Button,
}

/// Builds the shell for a surface without markup. Add pages with [`SidebarWindow::add_page`], then
/// call [`SidebarWindow::refresh_sidebar`].
pub(crate) fn build(title: &str) -> SidebarWindow {
    let stack = adw::ViewStack::new();
    let sidebar_list = gtk::ListBox::new();
    sidebar_list.set_selection_mode(gtk::SelectionMode::Single);
    sidebar_list.add_css_class("navigation-sidebar");

    let sidebar_scroller = gtk::ScrolledWindow::new();
    sidebar_scroller.set_hscrollbar_policy(gtk::PolicyType::Never);
    sidebar_scroller.set_child(Some(&sidebar_list));
    let walk_button = gtk::Button::builder()
        .icon_name("dialog-question-symbolic")
        .tooltip_text(gettextrs::gettext("Walkthrough of this window"))
        .visible(false)
        .build();
    walk_button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Walkthrough of this window",
    ))]);
    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.pack_end(&walk_button);
    let sidebar_bar = adw::ToolbarView::new();
    sidebar_bar.add_top_bar(&sidebar_header);
    sidebar_bar.set_content(Some(&sidebar_scroller));
    let sidebar = adw::NavigationPage::new(&sidebar_bar, title);

    let content_bar = adw::ToolbarView::new();
    content_bar.add_top_bar(&adw::HeaderBar::new());
    content_bar.set_content(Some(&stack));
    let content_page = adw::NavigationPage::new(&content_bar, title);

    let split = adw::NavigationSplitView::new();
    split.set_sidebar_width_fraction(0.22);
    split.set_min_sidebar_width(180.0);
    split.set_max_sidebar_width(260.0);
    split.set_sidebar(Some(&sidebar));
    split.set_content(Some(&content_page));

    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&split));

    let window = adw::Window::builder()
        .title(title)
        .default_width(WIDTH)
        .default_height(HEIGHT)
        .content(&toasts)
        .build();
    window.add_breakpoint(collapse_breakpoint(&split));
    crate::support::widgets::close_on_ctrl_w(&window);
    crate::support::widgets::close_on_escape(&window);

    connect_sidebar(&sidebar_list, &stack, &content_page, &split);
    SidebarWindow {
        window,
        split,
        sidebar_list,
        stack,
        walk_button,
    }
}

// The same breakpoint that the markup declares.
fn collapse_breakpoint(split: &adw::NavigationSplitView) -> adw::Breakpoint {
    let condition = adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        BREAK_WIDTH,
        adw::LengthUnit::Sp,
    );
    let breakpoint = adw::Breakpoint::new(condition);
    breakpoint.add_setter(split, "collapsed", Some(&true.to_value()));
    breakpoint
}

impl SidebarWindow {
    /// Also sets the title and icon that its sidebar row shows.
    pub(crate) fn add_page(
        &self,
        child: &impl IsA<gtk::Widget>,
        title: &str,
        icon: &str,
    ) -> adw::ViewStackPage {
        let page = self.stack.add_titled(child, None, title);
        page.set_icon_name(Some(icon));
        page
    }

    /// Holds weak references only. A handler on a widget in this window must not keep it alive.
    pub(crate) fn refresher(&self) -> impl Fn() + 'static {
        let list = self.sidebar_list.downgrade();
        let stack = self.stack.downgrade();
        move || {
            if let (Some(list), Some(stack)) = (list.upgrade(), stack.upgrade()) {
                refresh_sidebar(&list, &stack, 0);
            }
        }
    }

    pub(crate) fn refresh_sidebar(&self) {
        refresh_sidebar(&self.sidebar_list, &self.stack, 0);
    }

    /// Falls back to the first row if `child` has no row. Selecting the row shows the page, which
    /// opens the window on that page.
    pub(crate) fn refresh_sidebar_on(&self, child: &impl IsA<gtk::Widget>) {
        self.sidebar_list.unselect_all();
        refresh_sidebar(
            &self.sidebar_list,
            &self.stack,
            row_of(&self.stack, child).unwrap_or(0),
        );
    }

    /// Shows the window as transient for `parent`, but not modal.
    pub(crate) fn present_for(&self, parent: &impl IsA<gtk::Widget>) {
        let root = parent.as_ref().root().and_downcast::<gtk::Window>();
        if let Some(root) = &root {
            self.window.set_transient_for(Some(root));
        }
        // The rows use `app.*` actions and the window must join the application. That call also
        // fits the window on screen.
        crate::support::platform::join_application(&self.window, root.as_ref());
        self.window.set_modal(false);
        self.window.present();
    }
}

thread_local! {
    // Set while [`refresh_sidebar`] rebuilds a list that had a selection. Restoring that selection
    // must not switch the view, so a collapsed window that shows its list stays on the list.
    static REBUILDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Call once per window, and call [`refresh_sidebar`] whenever a page shows or hides.
pub(crate) fn connect_sidebar(
    list: &gtk::ListBox,
    stack: &adw::ViewStack,
    content_page: &adw::NavigationPage,
    split: &adw::NavigationSplitView,
) {
    let show = glib::clone!(
        #[weak]
        stack,
        #[weak]
        content_page,
        #[weak]
        split,
        move |row: &gtk::ListBoxRow| {
            let index = usize::try_from(row.index().max(0)).unwrap_or(0);
            let Some(page) = visible_pages(&stack).into_iter().nth(index) else {
                return;
            };
            stack.set_visible_child(&page.child());
            content_page.set_title(&page.title().unwrap_or_default());
            if !REBUILDING.with(std::cell::Cell::get) {
                split.set_show_content(true);
            }
        }
    );
    let on_select = show.clone();
    list.connect_row_selected(move |_, row| {
        if let Some(row) = row {
            on_select(row);
        }
    });
    // When collapsed, clicking the row that's already selected shows its page again.
    list.connect_row_activated(move |_, row| show(row));
}

/// `initial` is the row to select, counted among the visible pages.
pub(crate) fn refresh_sidebar(list: &gtk::ListBox, stack: &adw::ViewStack, initial: i32) {
    let rebuild = list.selected_row().is_some();
    let selected = list.selected_row().map_or(initial, |row| row.index());
    // Keep the page across a rebuild, not the row index. A page that appears earlier shifts the
    // rows.
    let kept = stack
        .visible_child()
        .filter(|_| rebuild)
        .and_then(|child| row_of(stack, &child));
    list.remove_all();
    for row in sidebar_rows(stack) {
        list.append(&row);
    }
    // A page that disappeared takes its row with it. Clamp the index.
    let highest = i32::try_from(list.observe_children().n_items().saturating_sub(1)).unwrap_or(0);
    let wanted = kept.unwrap_or_else(|| selected.clamp(0, highest));
    if let Some(row) = list.row_at_index(wanted) {
        REBUILDING.with(|flag| flag.set(rebuild));
        list.select_row(Some(&row));
        REBUILDING.with(|flag| flag.set(false));
    }
}

pub(crate) fn visible_pages(stack: &adw::ViewStack) -> Vec<adw::ViewStackPage> {
    let pages = stack.pages();
    (0..pages.n_items())
        .filter_map(|index| pages.item(index))
        .filter_map(|page| page.downcast::<adw::ViewStackPage>().ok())
        // Either `AdwViewStackPage:visible` or the child's `GtkWidget:visible` can hide a page.
        // Read the properties directly. `is_visible()` also needs every ancestor to be visible and
        // is false before the window shows.
        .filter(|page| {
            page.property::<bool>("visible") && page.child().property::<bool>("visible")
        })
        .collect()
}

pub(crate) fn row_of(stack: &adw::ViewStack, child: &impl IsA<gtk::Widget>) -> Option<i32> {
    visible_pages(stack)
        .iter()
        .position(|page| page.child() == *child.as_ref())
        .and_then(|index| i32::try_from(index).ok())
}

pub(crate) fn select_page(
    list: &gtk::ListBox,
    stack: &adw::ViewStack,
    child: &impl IsA<gtk::Widget>,
) {
    if let Some(row) = row_of(stack, child).and_then(|index| list.row_at_index(index)) {
        list.select_row(Some(&row));
    }
}

pub(crate) fn page_index(stack: &adw::ViewStack, name: &str) -> Option<i32> {
    visible_pages(stack)
        .iter()
        .position(|page| page.name().as_deref() == Some(name))
        .and_then(|index| i32::try_from(index).ok())
}

fn sidebar_rows(stack: &adw::ViewStack) -> Vec<gtk::ListBoxRow> {
    visible_pages(stack)
        .into_iter()
        .map(|page| {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            line.set_margin_top(6);
            line.set_margin_bottom(6);
            line.set_margin_start(6);
            line.set_margin_end(6);
            line.append(&gtk::Image::from_icon_name(
                &page.icon_name().unwrap_or_default(),
            ));
            let title = gtk::Label::new(Some(&page.title().unwrap_or_default()));
            title.set_xalign(0.0);
            line.append(&title);
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&line));
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> SidebarWindow {
        let shell = build("Test");
        for (title, icon) in [
            ("One", "avatar-default-symbolic"),
            ("Two", "help-about-symbolic"),
            ("Three", "channel-secure-symbolic"),
        ] {
            shell.add_page(&adw::Bin::new(), title, icon);
        }
        shell
    }

    #[test]
    fn sidebar_lists_every_page() {
        skip_without_gtk!();
        let shell = shell();
        shell.refresh_sidebar();

        assert_eq!(shell.stack.pages().n_items(), 3);
        assert_eq!(sidebar_rows(&shell.stack).len(), 3);
        assert_eq!(shell.window.default_width(), WIDTH);
        assert_eq!(shell.window.default_height(), HEIGHT);
    }

    #[test]
    fn hidden_page_skips_row() {
        skip_without_gtk!();
        let shell = shell();
        // Hide the first page so a row index and a stack index differ.
        let first = shell
            .stack
            .pages()
            .item(0)
            .and_downcast::<adw::ViewStackPage>()
            .expect("the first page");
        first.child().set_visible(false);
        shell.refresh_sidebar();

        assert_eq!(
            sidebar_rows(&shell.stack).len(),
            2,
            "two pages are reachable"
        );
        let titles: Vec<String> = visible_pages(&shell.stack)
            .iter()
            .map(|page| page.title().unwrap_or_default().to_string())
            .collect();
        assert_eq!(titles, vec!["Two", "Three"]);

        // Row 1 must be "Three", not the stack's page 1 ("Two").
        let row = shell.sidebar_list.row_at_index(1).expect("a second row");
        shell.sidebar_list.select_row(Some(&row));
        let content = shell.split.content().expect("a content page");
        assert_eq!(content.title(), "Three");
    }

    // A rebuild keeps a collapsed window on its list, and the call that opens a page still
    // shows it.
    #[test]
    fn collapsed_rebuild_leaves_list_showing() {
        skip_without_gtk!();
        let shell = shell();
        shell.refresh_sidebar();
        shell.split.set_collapsed(true);
        shell.split.set_show_content(false);
        shell.refresh_sidebar();
        assert!(!shell.split.shows_content(), "rebuild keeps list");
        shell.sidebar_list.unselect_all();
        shell.refresh_sidebar_on(&adw::Bin::new());
        assert!(shell.split.shows_content(), "open shows page");
    }

    #[test]
    fn selection_survives_rebuild() {
        skip_without_gtk!();
        let shell = shell();
        let first = shell
            .stack
            .pages()
            .item(0)
            .and_downcast::<adw::ViewStackPage>()
            .expect("the first page");
        first.child().set_visible(false);
        shell.refresh_sidebar();
        let row = shell
            .sidebar_list
            .row_at_index(1)
            .expect("the row of Three");
        shell.sidebar_list.select_row(Some(&row));
        first.child().set_visible(true);
        shell.refresh_sidebar();
        assert_eq!(shell.split.content().expect("content").title(), "Three");
    }

    #[test]
    fn refresh_adds_no_handlers() {
        skip_without_gtk!();
        let stack = adw::ViewStack::new();
        for title in ["One", "Two"] {
            stack.add_titled(&adw::Bin::new(), None, title);
        }
        let list = gtk::ListBox::new();
        let content_page = adw::NavigationPage::new(&adw::Bin::new(), "Before");
        refresh_sidebar(&list, &stack, 0);
        refresh_sidebar(&list, &stack, 0);
        list.select_row(list.row_at_index(1).as_ref());
        assert_eq!(content_page.title(), "Before", "nothing is wired yet");

        let split = adw::NavigationSplitView::new();
        connect_sidebar(&list, &stack, &content_page, &split);
        list.select_row(list.row_at_index(0).as_ref());
        assert_eq!(content_page.title(), "One");
    }

    #[test]
    fn selected_row_reopens_page() {
        skip_without_gtk!();
        let shell = shell();
        shell.refresh_sidebar();
        shell.split.set_collapsed(true);
        let row = shell.sidebar_list.row_at_index(0).expect("a row");
        shell.sidebar_list.select_row(Some(&row));
        assert!(shell.split.shows_content());

        shell.split.set_show_content(false);
        row.activate();
        assert!(shell.split.shows_content(), "same row shows page");
    }

    #[test]
    fn window_opens_on_named_page() {
        skip_without_gtk!();
        let shell = build("Test");
        let pages: Vec<adw::Bin> = (0..3).map(|_| adw::Bin::new()).collect();
        for (page, title) in pages.iter().zip(["One", "Two", "Three"]) {
            shell.add_page(page, title, "help-about-symbolic");
        }
        shell.refresh_sidebar_on(&pages[1]);
        assert_eq!(
            shell.stack.visible_child().as_ref(),
            Some(pages[1].upcast_ref())
        );
        assert_eq!(shell.split.content().expect("content").title(), "Two");

        select_page(&shell.sidebar_list, &shell.stack, &pages[2]);
        assert_eq!(shell.split.content().expect("content").title(), "Three");

        shell.refresh_sidebar_on(&adw::Bin::new());
        assert_eq!(shell.split.content().expect("content").title(), "One");
    }

    #[test]
    fn returning_page_regains_its_row() {
        skip_without_gtk!();
        let shell = shell();
        let last = shell
            .stack
            .pages()
            .item(2)
            .and_downcast::<adw::ViewStackPage>()
            .expect("the third page");
        last.child().set_visible(false);
        shell.refresh_sidebar();
        assert_eq!(sidebar_rows(&shell.stack).len(), 2);

        last.child().set_visible(true);
        shell.refresh_sidebar();
        assert_eq!(sidebar_rows(&shell.stack).len(), 3);
    }
}
