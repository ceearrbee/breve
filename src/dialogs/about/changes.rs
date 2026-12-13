//! Changes page: one release at a time, with a contents list, collapsed fixes and a search.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use super::{boxed_list, bullets, column, group, paragraph, scrolled};
use crate::domain::changelog::{self, Entry, Kind};

const RELEASES_SHOWN: usize = 12;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct View {
    /// A `None` title means changes under no area.
    pub groups: Vec<(Option<String>, Vec<String>)>,
    pub fixed: Vec<String>,
    /// Shown only when no search is active and there is more than one group.
    pub contents: bool,
}

pub(super) fn view(entry: &Entry, query: &str) -> View {
    let needle = crate::support::casefold::key(query);
    let hit = |item: &&String| crate::support::casefold::contains(item, &needle);
    let mut groups: Vec<(Option<String>, Vec<String>)> = Vec::new();
    for section in entry.sections.iter().filter(|s| s.kind == Kind::New) {
        let items: Vec<String> = section.items.iter().filter(hit).cloned().collect();
        if items.is_empty() {
            continue;
        }
        match groups.iter_mut().find(|(area, _)| *area == section.area) {
            Some((_, held)) => held.extend(items),
            None => groups.push((section.area.clone(), items)),
        }
    }
    let fixed: Vec<String> = entry.fixed_items().filter(hit).cloned().collect();
    let places = groups.len() + usize::from(!fixed.is_empty());
    View {
        contents: needle.is_empty() && places > 1,
        groups,
        fixed,
    }
}

fn area_icon(area: Option<&str>) -> &'static str {
    match area {
        Some("Windows and tabs") => "view-grid-symbolic",
        Some("Conversations") => "breve-conversation-symbolic",
        Some("Composer and media") => "image-x-generic-symbolic",
        Some("Buddy list and Home") => "user-home-symbolic",
        Some("People and rooms") => "system-users-symbolic",
        Some("Look and size") => "preferences-desktop-appearance-symbolic",
        Some("Keyboard and screen readers") => "input-keyboard-symbolic",
        Some("Security and privacy") => "channel-secure-symbolic",
        Some("Notifications") => "preferences-system-notifications-symbolic",
        Some("Moderation") => "security-high-symbolic",
        Some("Widgets and calls") => "call-start-symbolic",
        Some("Platforms and updates") => "software-update-available-symbolic",
        Some("Help and About") => "help-browser-symbolic",
        _ => "view-list-symbolic",
    }
}

struct State {
    entries: Vec<Entry>,
    shown: Cell<usize>,
    query: RefCell<String>,
    fixed_open: Cell<bool>,
    body: gtk::Box,
    scroller: gtk::ScrolledWindow,
}

pub(super) fn page() -> gtk::Box {
    page_from(changelog::entries())
}

fn page_from(entries: Vec<Entry>) -> gtk::Box {
    let entries: Vec<Entry> = entries.into_iter().take(RELEASES_SHOWN).collect();
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    if entries.is_empty() {
        let empty = adw::StatusPage::builder()
            .icon_name("view-list-symbolic")
            .title(gettextrs::gettext("No Release Notes"))
            .description(gettextrs::gettext("This build has no release notes."))
            .vexpand(true)
            .build();
        page.append(&empty);
        return page;
    }

    let body = column();
    let scroller = scrolled(&body);
    let state = Rc::new(State {
        entries,
        shown: Cell::new(0),
        query: RefCell::new(String::new()),
        fixed_open: Cell::new(false),
        body,
        scroller,
    });
    page.append(&tools(&state));
    page.append(&state.scroller);
    draw(&state);
    page
}

fn tools(state: &Rc<State>) -> adw::Clamp {
    // The list shows bare version numbers so it stays narrow at large text sizes. The heading
    // shows the full version and marks this build.
    let names: Vec<String> = state
        .entries
        .iter()
        .map(|entry| entry.version.clone())
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let versions = gtk::DropDown::from_strings(&names);
    versions.set_tooltip_text(Some(&gettextrs::gettext("Version")));
    versions.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Version",
    ))]);
    // The state doesn't hold the controls and the closures create no reference cycle.
    let held = Rc::clone(state);
    versions.connect_selected_notify(move |versions| {
        held.shown
            .set(usize::try_from(versions.selected()).unwrap_or(0));
        held.fixed_open.set(false);
        draw(&held);
        held.scroller.vadjustment().set_value(0.0);
    });

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search the changes"))
        .hexpand(true)
        .build();
    search.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Search the changes",
    ))]);
    let held = Rc::clone(state);
    search.connect_search_changed(move |search| {
        held.query.replace(search.text().to_string());
        draw(&held);
    });

    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.set_margin_top(6);
    bar.set_margin_bottom(6);
    bar.set_margin_start(12);
    bar.set_margin_end(12);
    bar.append(&versions);
    bar.append(&search);
    adw::Clamp::builder()
        .maximum_size(640)
        .tightening_threshold(480)
        .child(&bar)
        .build()
}

fn draw(state: &Rc<State>) {
    crate::support::widgets::empty_box(&state.body);
    let Some(entry) = state.entries.get(state.shown.get()) else {
        return;
    };
    state.body.append(&heading(entry));
    let query = state.query.borrow().clone();
    let view = view(entry, &query);
    if view.groups.is_empty() && view.fixed.is_empty() {
        let text = if query.trim().is_empty() {
            gettextrs::gettext("No changes are listed for this version yet.")
        } else {
            gettextrs::gettext("No changes match “{word}”.").replace("{word}", query.trim())
        };
        let none = paragraph(&text, "dimmed");
        none.set_xalign(0.5);
        none.set_margin_top(24);
        state.body.append(&none);
        return;
    }
    let mut targets: Vec<(Option<String>, usize, gtk::Widget)> = Vec::new();
    for (area, items) in &view.groups {
        let title = area
            .clone()
            .unwrap_or_else(|| gettextrs::gettext("Changes"));
        let block = group(&title);
        block.set_header_suffix(Some(&count(items.len())));
        let card = bullets(items, false);
        card.add_css_class("card");
        block.add(&card);
        targets.push((area.clone(), items.len(), block.clone().upcast()));
    }
    let fixed =
        (!view.fixed.is_empty()).then(|| fixes(state, &view.fixed, !query.trim().is_empty()));
    if view.contents {
        state
            .body
            .append(&contents(state, &targets, fixed.clone(), view.fixed.len()));
    }
    for (_, _, block) in &targets {
        state.body.append(block);
    }
    if let Some((block, _)) = fixed {
        state.body.append(&block);
    }
}

fn heading(entry: &Entry) -> gtk::Box {
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let title = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let version = gtk::Label::new(Some(
        &gettextrs::gettext("Version {version}").replace("{version}", &entry.version),
    ));
    version.add_css_class("title-2");
    version.set_xalign(0.0);
    // Wrap: at large text sizes the label and the pill don't fit side by side.
    version.set_wrap(true);
    title.append(&version);
    if entry.version == crate::config::VERSION {
        let this = gtk::Label::new(Some(&gettextrs::gettext("This Build")));
        this.add_css_class("about-pill");
        this.set_valign(gtk::Align::Center);
        title.append(&this);
    }
    head.append(&title);
    let mut facts = vec![
        changelog::display_date(&entry.date),
        super::overview::counts(entry),
    ];
    facts.retain(|fact| !fact.is_empty());
    let meta = paragraph(&facts.join(" · "), "dimmed");
    meta.add_css_class("caption");
    head.append(&meta);
    if !entry.summary.is_empty() {
        head.append(&paragraph(&entry.summary, "about-lead"));
    }
    head
}

fn count(n: usize) -> gtk::Label {
    let label = gtk::Label::new(Some(&n.to_string()));
    label.add_css_class("dimmed");
    label.add_css_class("numeric");
    label.set_valign(gtk::Align::Center);
    label
}

// Each row scrolls to its group. The Fixed row also expands the list of fixes.
fn contents(
    state: &Rc<State>,
    targets: &[(Option<String>, usize, gtk::Widget)],
    fixed: Option<(gtk::Widget, adw::ExpanderRow)>,
    fixed_count: usize,
) -> adw::PreferencesGroup {
    let block = group(&gettextrs::gettext("Contents"));
    let list = boxed_list();
    let mut rows: Vec<(Option<String>, usize, gtk::Widget)> = targets.to_vec();
    let expander = fixed.as_ref().map(|(_, expander)| expander.downgrade());
    if let Some((fixed, _)) = fixed {
        rows.push((Some(gettextrs::gettext("Fixed")), fixed_count, fixed));
    }
    for (index, (area, n, target)) in rows.into_iter().enumerate() {
        let is_fixed = index == targets.len();
        let title = area
            .clone()
            .unwrap_or_else(|| gettextrs::gettext("Changes"));
        let row = adw::ActionRow::builder()
            .title(&title)
            .activatable(true)
            .build();
        row.add_css_class("about-index");
        let icon = if is_fixed {
            "object-select-symbolic"
        } else {
            area_icon(area.as_deref())
        };
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        row.add_suffix(&count(n));
        let weak = Rc::downgrade(state);
        let target = target.downgrade();
        let expander = expander.clone();
        row.connect_activated(move |_| {
            let (Some(state), Some(target)) = (weak.upgrade(), target.upgrade()) else {
                return;
            };
            let unfolds = expander
                .as_ref()
                .filter(|_| is_fixed)
                .and_then(glib::WeakRef::upgrade)
                .is_some_and(|expander| {
                    let closed = !expander.is_expanded();
                    expander.set_expanded(true);
                    closed
                });
            scroll_to(&state, &target, unfolds);
        });
        list.append(&row);
    }
    block.add(&list);
    block
}

// Scrolls `target` to the top. After expanding the fixes, waits for the expander animation, which
// changes the scrollable height.
fn scroll_to(state: &Rc<State>, target: &gtk::Widget, unfolds: bool) {
    let scroller = state.scroller.downgrade();
    let target = target.downgrade();
    let delay = std::time::Duration::from_millis(if unfolds { 300 } else { 0 });
    glib::timeout_add_local_once(delay, move || {
        let (Some(scroller), Some(target)) = (scroller.upgrade(), target.upgrade()) else {
            return;
        };
        // Measure from the viewport's child. The viewport moves with the scroll and points in it
        // keep changing.
        let Some(content) = scroller
            .child()
            .map(|child| match child.downcast::<gtk::Viewport>() {
                Ok(viewport) => viewport.child().unwrap_or_else(|| viewport.upcast()),
                Err(child) => child,
            })
        else {
            return;
        };
        if let Some(point) = target.compute_point(&content, &gtk::graphene::Point::new(0.0, 0.0)) {
            scroller
                .vadjustment()
                .set_value(f64::from(point.y()) - 12.0);
        }
    });
}

// This collapses into one row, and a search expands it.
fn fixes(state: &Rc<State>, items: &[String], searching: bool) -> (gtk::Widget, adw::ExpanderRow) {
    let n = u32::try_from(items.len()).unwrap_or(u32::MAX);
    let expander = adw::ExpanderRow::builder()
        .title(gettextrs::gettext("Fixed"))
        .subtitle(
            gettextrs::ngettext("{n} fix in this version", "{n} fixes in this version", n)
                .replace("{n}", &n.to_string()),
        )
        .expanded(searching || state.fixed_open.get())
        .build();
    let holder = gtk::ListBoxRow::builder()
        .activatable(false)
        .selectable(false)
        .build();
    holder.set_child(Some(&bullets(items, true)));
    expander.add_row(&holder);
    expander.connect_expanded_notify(weak!(state, move |expander| {
        state.fixed_open.set(expander.is_expanded());
    }));
    let list = boxed_list();
    list.append(&expander);
    let block = gtk::Box::new(gtk::Orientation::Vertical, 0);
    block.append(&list);
    (block.upcast(), expander)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        changelog::parse(
            "## 1 (2026-10-20)\n\nSum.\n\nFeat:\n### Conversations\n- A pin.\n- A thread.\n\n\
             ### Moderation\n- A ban with a reason.\n\nBug:\n- The pin shows.\n- A crash.\n",
        )
        .remove(0)
    }

    #[test]
    fn empty_search_lists_all_changes() {
        let view = view(&entry(), "");
        assert_eq!(view.groups.len(), 2);
        assert_eq!(view.groups[0].0.as_deref(), Some("Conversations"));
        assert_eq!(view.groups[0].1, vec!["A pin.", "A thread."]);
        assert_eq!(view.fixed, vec!["The pin shows.", "A crash."]);
        assert!(view.contents);
    }

    #[test]
    fn search_ignores_case() {
        let view = view(&entry(), "  PIN ");
        assert_eq!(
            view.groups,
            vec![(Some("Conversations".to_owned()), vec!["A pin.".to_owned()])]
        );
        assert_eq!(view.fixed, vec!["The pin shows."]);
        assert!(!view.contents, "search hides contents");
    }

    #[test]
    fn search_without_match_is_empty() {
        let view = view(&entry(), "zebra");
        assert!(view.groups.is_empty() && view.fixed.is_empty());
    }

    #[test]
    fn one_group_has_no_contents() {
        let entry = changelog::parse("## 1 (x)\n\nS.\n\n- One.\n- Two.\n").remove(0);
        let view = view(&entry, "");
        assert_eq!(
            view.groups,
            vec![(None, vec!["One.".to_owned(), "Two.".to_owned()])]
        );
        assert!(!view.contents);
    }

    #[test]
    fn duplicate_area_is_one_group() {
        let entry =
            changelog::parse("## 1 (x)\n\nS.\n\n### Moderation\n- A.\n\n### Notifications\n- B.\n\n### Moderation\n- C.\n")
                .remove(0);
        let view = view(&entry, "");
        assert_eq!(
            view.groups[0],
            (
                Some("Moderation".to_owned()),
                vec!["A.".to_owned(), "C.".to_owned()]
            )
        );
        assert_eq!(view.groups.len(), 2);
    }

    #[test]
    fn each_area_has_icon() {
        let icons: std::collections::BTreeSet<&str> = changelog::AREAS
            .iter()
            .map(|area| area_icon(Some(area)))
            .collect();
        assert_eq!(icons.len(), changelog::AREAS.len());
        assert!(!icons.contains("view-list-symbolic"));
    }

    fn heading_text(widget: &gtk::Widget) -> Option<String> {
        let mut stack = vec![widget.clone()];
        while let Some(widget) = stack.pop() {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                if label.has_css_class("title-2") {
                    return Some(label.label().to_string());
                }
            }
            let mut child = widget.last_child();
            while let Some(next) = child {
                child = next.prev_sibling();
                stack.push(next);
            }
        }
        None
    }

    fn find<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Option<T> {
        let mut stack = vec![widget.clone()];
        while let Some(widget) = stack.pop() {
            if let Ok(found) = widget.clone().downcast::<T>() {
                return Some(found);
            }
            let mut child = widget.last_child();
            while let Some(next) = child {
                child = next.prev_sibling();
                stack.push(next);
            }
        }
        None
    }

    // Two releases, each with every area, long enough to scroll.
    fn fixture() -> Vec<Entry> {
        use std::fmt::Write as _;
        let mut text = String::new();
        for version in ["0.3.0 (2026-12-20)", "0.2.0 (2026-12-13)"] {
            let _ = write!(text, "## {version}\n\nA summary.\n\nFeat:\n");
            for area in changelog::AREAS {
                let _ = writeln!(text, "### {area}");
                for n in 0..12 {
                    let _ = writeln!(text, "- Change {n} in {area}.");
                }
            }
        }
        changelog::parse(&text)
    }

    #[test]
    fn controls_work_after_build() {
        skip_without_gtk!();
        let page: gtk::Widget = page_from(fixture()).upcast();
        let first = heading_text(&page).expect("a heading");
        let versions: gtk::DropDown = find(&page).expect("the version list");
        versions.set_selected(1);
        let second = heading_text(&page).expect("a heading");
        assert_ne!(first, second, "page redrawn");

        // The version list has its own search entry. Use the page's.
        let mut stack = vec![page.clone()];
        let mut search = None;
        while let Some(widget) = stack.pop() {
            if let Some(entry) = widget.downcast_ref::<gtk::SearchEntry>() {
                if entry.placeholder_text().as_deref() == Some("Search the changes") {
                    search = Some(entry.clone());
                }
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        let search = search.expect("the search");
        search.set_text("zzzz-no-such-change");
        search.emit_by_name::<()>("search-changed", &[]);
        let mut stack = vec![page.clone()];
        let mut found = false;
        while let Some(widget) = stack.pop() {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                found |= label.label().contains("zzzz-no-such-change");
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        assert!(found, "empty message");
    }

    #[test]
    fn contents_row_scrolls_group() {
        skip_without_gtk!();
        let entries = fixture();
        let page = page_from(entries.clone());
        let window = gtk::Window::builder()
            .default_width(600)
            .default_height(500)
            .child(&page)
            .build();
        window.present();
        crate::test_support::pump_until(|| page.width() > 0);
        let root: gtk::Widget = page.clone().upcast();
        let wanted = entries
            .iter()
            .take(RELEASES_SHOWN)
            .position(|entry| {
                entry
                    .sections
                    .iter()
                    .any(|section| section.area.as_deref() == Some("Buddy list and Home"))
            })
            .expect("a release with the area");
        let versions = page
            .first_child()
            .and_then(|clamp| clamp.downcast::<adw::Clamp>().ok())
            .and_then(|clamp| clamp.child())
            .and_then(|bar| bar.first_child())
            .and_downcast::<gtk::DropDown>()
            .expect("the version list");
        versions.set_selected(u32::try_from(wanted).expect("a small index"));
        // The last child: the version list has a scroller of its own.
        let scroller = page
            .last_child()
            .and_downcast::<gtk::ScrolledWindow>()
            .expect("the scroller");
        crate::test_support::pump_until(|| scroller.vadjustment().upper() > 2000.0);
        let viewport = scroller.child().expect("the viewport");
        let groups: Vec<adw::PreferencesGroup> = {
            let mut found = Vec::new();
            let mut stack = vec![viewport];
            while let Some(widget) = stack.pop() {
                if let Ok(group) = widget.clone().downcast::<adw::PreferencesGroup>() {
                    found.push(group);
                    continue;
                }
                let mut child = widget.first_child();
                while let Some(next) = child {
                    child = next.next_sibling();
                    stack.push(next);
                }
            }
            found
        };
        // The fourth area, far enough down to need a scroll.
        let target = groups
            .iter()
            .find(|group| group.title() == "Buddy list and Home")
            .expect("an area group")
            .clone();
        scroller.vadjustment().set_value(300.0);
        crate::test_support::pump_until(|| (scroller.vadjustment().value() - 300.0).abs() < 1.0);
        // Wait for the new release's layout before activating the row.
        crate::test_support::settled(|| {
            target
                .compute_point(&scroller, &gtk::graphene::Point::new(0.0, 0.0))
                .map_or(f32::MAX, |point| point.y())
        });
        let mut rows = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(widget) = stack.pop() {
            if let Ok(row) = widget.clone().downcast::<adw::ActionRow>() {
                rows.push(row);
            }
            let mut child = widget.first_child();
            while let Some(next) = child {
                child = next.next_sibling();
                stack.push(next);
            }
        }
        let row = rows
            .into_iter()
            .find(|row| row.title() == "Buddy list and Home")
            .expect("the Contents row");
        row.emit_by_name::<()>("activated", &[]);
        let top = || {
            target
                .compute_point(&scroller, &gtk::graphene::Point::new(0.0, 0.0))
                .map_or(f32::MAX, |point| point.y())
        };
        crate::test_support::pump_until(|| (top() - 12.0).abs() < 2.0);
        let landed = top();
        window.destroy();
        assert!((landed - 12.0).abs() < 2.0, "group at {landed}px");
    }

    #[test]
    fn page_builds() {
        skip_without_gtk!();
        let page = page();
        assert!(page.first_child().is_some());
    }
}
