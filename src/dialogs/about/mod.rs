//! About window: a sidebar with four pages. `app.release-notes` opens it on the Changes page.

mod changes;
mod features;
mod license;
mod overview;

use adw::prelude::*;

use crate::dialogs::sidebar_window;
use crate::support::widgets::boxed_list;

pub(crate) fn present(parent: &impl IsA<gtk::Widget>) {
    open(parent, Landing::About);
}

pub(crate) fn present_release_notes(parent: &impl IsA<gtk::Widget>) {
    open(parent, Landing::Changes);
}

#[derive(Clone, Copy)]
enum Landing {
    About,
    Changes,
}

const KEY: &str = "about";

type Lander = Box<dyn Fn(Landing)>;

thread_local! {
    static LAND: std::cell::RefCell<Option<Lander>> =
        const { std::cell::RefCell::new(None) };
}

fn open(parent: &impl IsA<gtk::Widget>, landing: Landing) {
    if crate::support::one_window::raise::<adw::Window>(KEY).is_some() {
        LAND.with(|land| {
            if let Some(land) = land.borrow().as_ref() {
                land(landing);
            }
        });
        return;
    }
    let (shell, land) = build_with_landing(parent, landing);
    LAND.with(|slot| slot.replace(Some(Box::new(land))));
    shell.present_for(parent);
    crate::support::one_window::remember(KEY, &shell.window);
}

#[cfg(test)]
fn build(parent: &impl IsA<gtk::Widget>, landing: Landing) -> sidebar_window::SidebarWindow {
    build_with_landing(parent, landing).0
}

// Also returns a closure that switches to a landing page. It holds only weak references.
fn build_with_landing(
    parent: &impl IsA<gtk::Widget>,
    landing: Landing,
) -> (sidebar_window::SidebarWindow, impl Fn(Landing) + 'static) {
    let shell = sidebar_window::build(&gettextrs::gettext("About Breve"));
    let changes = changes::page();
    // The All Changes button on the About page selects the Changes row.
    let show_changes = {
        let list = shell.sidebar_list.downgrade();
        let stack = shell.stack.downgrade();
        let changes = changes.downgrade();
        move || {
            if let (Some(list), Some(stack), Some(changes)) =
                (list.upgrade(), stack.upgrade(), changes.upgrade())
            {
                sidebar_window::select_page(&list, &stack, &changes);
            }
        }
    };
    let about = overview::page(parent, show_changes);
    shell.add_page(&about, &gettextrs::gettext("About"), "help-about-symbolic");
    shell.add_page(
        &changes,
        &gettextrs::gettext("Changes"),
        "view-list-symbolic",
    );
    shell.add_page(
        &features::page(parent),
        &gettextrs::gettext("Features"),
        "checkbox-checked-symbolic",
    );
    shell.add_page(
        &license::page(),
        &gettextrs::gettext("Credits and License"),
        "channel-secure-symbolic",
    );
    match landing {
        Landing::About => shell.refresh_sidebar_on(&about),
        Landing::Changes => shell.refresh_sidebar_on(&changes),
    }
    let land = {
        let list = shell.sidebar_list.downgrade();
        let stack = shell.stack.downgrade();
        let about = about.upcast_ref::<gtk::Widget>().downgrade();
        let changes = changes.upcast_ref::<gtk::Widget>().downgrade();
        move |landing| {
            let page = match landing {
                Landing::About => about.upgrade(),
                Landing::Changes => changes.upgrade(),
            };
            if let (Some(list), Some(stack), Some(page)) = (list.upgrade(), stack.upgrade(), page) {
                sidebar_window::select_page(&list, &stack, &page);
            }
        }
    };
    (shell, land)
}

#[cfg(test)]
pub(crate) fn window(parent: &impl IsA<gtk::Widget>) -> adw::Window {
    build(parent, Landing::About).window
}

// Puts `content` in a clamp and a scroller to keep lines at a readable width.
fn scrolled(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder()
        .maximum_size(640)
        .tightening_threshold(480)
        .child(content)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build()
}

fn column() -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 24);
    column.set_margin_top(18);
    column.set_margin_bottom(36);
    column.set_margin_start(12);
    column.set_margin_end(12);
    column
}

fn paragraph(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .xalign(0.0)
        .use_markup(false)
        .build();
    if !class.is_empty() {
        label.add_css_class(class);
    }
    label
}

fn bullets<'a>(items: impl IntoIterator<Item = &'a String>, fixed: bool) -> gtk::Box {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("about-bullets");
    if fixed {
        list.add_css_class("fixed");
    }
    for item in items {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        line.add_css_class("about-bullet");
        let dot = gtk::Label::new(Some("•"));
        dot.add_css_class("about-dot");
        dot.set_valign(gtk::Align::Start);
        dot.set_accessible_role(gtk::AccessibleRole::Presentation);
        line.append(&dot);
        let text = paragraph(item, "");
        text.set_hexpand(true);
        line.append(&text);
        list.append(&line);
    }
    list
}

fn group(title: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder().title(title).build()
}

fn link_row(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    subtitle: &str,
    open: impl Fn(&gtk::Widget) + 'static,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    // Anchor to the window that opened About. These windows outlive it.
    let anchor = parent.as_ref().clone();
    row.connect_activated(move |_| open(&anchor));
    row
}

fn link_out(title: &str, subtitle: &str, address: String) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("adw-external-link-symbolic"));
    row.connect_activated(move |row| crate::support::uri::open_from(row, &address));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_open_reuses_open_window() {
        skip_without_gtk!();
        let parent = gtk::Window::new();
        open(&parent, Landing::About);
        let first = crate::support::one_window::find::<adw::Window>(KEY).expect("About is open");
        open(&parent, Landing::Changes);
        let second = crate::support::one_window::find::<adw::Window>(KEY).expect("About is open");
        assert_eq!(first, second, "no second window");
        let stack = first
            .content()
            .and_then(|content| crate::support::widgets::descendant::<adw::ViewStack>(&content))
            .expect("the pages");
        assert_eq!(
            stack.visible_child(),
            stack
                .pages()
                .item(1)
                .and_downcast::<adw::ViewStackPage>()
                .map(|page| page.child()),
            "shows Changes"
        );
        first.close();
    }

    #[test]
    fn metainfo_lists_app_addresses() {
        let metainfo = include_str!("../../../data/io.github.ceearrbee.Breve.metainfo.xml.in");
        for (kind, address) in [
            ("homepage", crate::config::WEBSITE),
            ("bugtracker", crate::config::ISSUES),
            ("vcs-browser", crate::config::REPOSITORY),
            ("contact", crate::config::SUPPORT_ROOM_URI),
        ] {
            let line = format!(r#"<url type="{kind}">{address}</url>"#);
            assert!(metainfo.contains(&line), "metainfo lacks {line}");
        }
    }

    fn content_title(shell: &sidebar_window::SidebarWindow) -> String {
        shell
            .split
            .content()
            .expect("a content page")
            .title()
            .to_string()
    }

    #[test]
    fn about_opens_requested_page() {
        skip_without_gtk!();
        let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let shell = build(&parent, Landing::Changes);
        assert_eq!(content_title(&shell), "Changes");
        let shell = build(&parent, Landing::About);
        assert_eq!(content_title(&shell), "About");
    }

    #[test]
    fn about_has_four_pages() {
        skip_without_gtk!();
        let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let shell = build(&parent, Landing::About);
        let titles: Vec<String> = sidebar_window::visible_pages(&shell.stack)
            .iter()
            .map(|page| page.title().unwrap_or_default().to_string())
            .collect();
        assert_eq!(
            titles,
            ["About", "Changes", "Features", "Credits and License"]
        );
    }

    // Renders each page in light and dark to PNG files for a visual check. Run it with
    // `cargo nextest run --run-ignored only -E 'test(about_figures)'`. `BREVE_FIGURE_DIR` sets
    // the output directory.
    #[test]
    #[ignore = "writes PNG files; run it to see the About pages"]
    fn about_figures() {
        skip_without_gtk!();
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        crate::home::figures::load_style();
        let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for (scheme, name) in [
            (adw::ColorScheme::ForceLight, "light"),
            (adw::ColorScheme::ForceDark, "dark"),
        ] {
            adw::StyleManager::default().set_color_scheme(scheme);
            let pages: [(&str, gtk::Widget); 4] = [
                ("about", overview::page(&parent, || {}).upcast()),
                ("changes", changes::page().upcast()),
                ("features", features::page(&parent).upcast()),
                ("license", license::page().upcast()),
            ];
            for (page, widget) in pages {
                // A page has no background of its own. The window paints it.
                let framed = adw::Bin::builder()
                    .child(&widget)
                    .css_classes(["background"])
                    .build();
                crate::home::figures::render(
                    &framed,
                    720,
                    1600,
                    &format!("{directory}/about-{page}-{name}.png"),
                );
            }
        }
    }

    #[test]
    fn about_names_no_person() {
        for source in [
            include_str!("mod.rs"),
            include_str!("overview.rs"),
            include_str!("changes.rs"),
            include_str!("features.rs"),
            include_str!("license.rs"),
        ] {
            let code = source.split("mod tests {").next().unwrap_or_default();
            let named = code
                .lines()
                .any(|line| line.contains(concat!("ceear", "rbee")));
            assert!(!named, "About names a person");
        }
    }
}
