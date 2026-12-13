//! Search for sidebar windows (Settings, Room Settings). Each page's rows are read at search time
//! and need no registration. Results replace the page list while the field has text.

use adw::prelude::*;

const MARK: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Clone)]
pub(crate) struct Parts {
    pub(crate) entry: gtk::SearchEntry,
    pub(crate) stack: adw::ViewStack,
    pub(crate) pages: gtk::ListBox,
    pub(crate) results: gtk::ListBox,
    pub(crate) empty: gtk::Label,
}

struct Found {
    page: adw::ViewStackPage,
    page_title: String,
    row: adw::PreferencesRow,
}

// [`Parts`] without the entry, held weakly so the entry's own handlers don't keep the window.
struct WeakParts {
    stack: glib::WeakRef<adw::ViewStack>,
    pages: glib::WeakRef<gtk::ListBox>,
    results: glib::WeakRef<gtk::ListBox>,
    empty: glib::WeakRef<gtk::Label>,
}

impl WeakParts {
    fn new(parts: &Parts) -> Self {
        Self {
            stack: parts.stack.downgrade(),
            pages: parts.pages.downgrade(),
            results: parts.results.downgrade(),
            empty: parts.empty.downgrade(),
        }
    }

    fn upgrade(&self, entry: &gtk::SearchEntry) -> Option<Parts> {
        Some(Parts {
            entry: entry.clone(),
            stack: self.stack.upgrade()?,
            pages: self.pages.upgrade()?,
            results: self.results.upgrade()?,
            empty: self.empty.upgrade()?,
        })
    }
}

/// `open` shows a page from the stack in the window.
pub(crate) fn connect_search(parts: &Parts, open: impl Fn(&adw::ViewStackPage) + Clone + 'static) {
    let (on_change, on_open) = (WeakParts::new(parts), open.clone());
    parts.entry.connect_search_changed(move |entry| {
        if let Some(parts) = on_change.upgrade(entry) {
            show_results(&parts, &entry.text(), on_open.clone());
        }
    });
    let on_activate = WeakParts::new(parts);
    parts.entry.connect_activate(move |entry| {
        let Some(parts) = on_activate.upgrade(entry) else {
            return;
        };
        // Update the results now, without waiting for the search entry's delay.
        show_results(&parts, &entry.text(), open.clone());
        if let Some(first) = parts.results.row_at_index(0) {
            first.activate();
        }
    });
}

fn searchable(stack: &adw::ViewStack) -> Vec<Found> {
    let mut found = Vec::new();
    let pages = stack.pages();
    for index in 0..pages.n_items() {
        let Some(page) = pages.item(index).and_downcast::<adw::ViewStackPage>() else {
            continue;
        };
        if !page.is_visible() {
            continue;
        }
        let title = page
            .title()
            .map(|title| title.to_string())
            .unwrap_or_default();
        collect_rows(&page.child(), &mut |row| {
            found.push(Found {
                page: page.clone(),
                page_title: title.clone(),
                row,
            });
        });
    }
    found
}

fn show_results(parts: &Parts, query: &str, open: impl Fn(&adw::ViewStackPage) + Clone + 'static) {
    let searching = !query.trim().is_empty();
    parts.pages.set_visible(!searching);
    parts.results.set_visible(searching);
    parts.results.remove_all();
    if !searching {
        parts.empty.set_visible(false);
        return;
    }
    let rows = searchable(&parts.stack);
    let texts: Vec<(String, String)> = rows
        .iter()
        .map(|found| (found.row.title().to_string(), subtitle_of(&found.row)))
        .collect();
    let ranked = crate::domain::settings_search::rank(query, &texts);
    parts.empty.set_visible(ranked.is_empty());
    for index in ranked {
        let found = &rows[index];
        let result = adw::ActionRow::builder()
            .title(found.row.title())
            .subtitle(glib::markup_escape_text(&found.page_title))
            .activatable(true)
            .build();
        let (page, target, open) = (found.page.clone(), found.row.downgrade(), open.clone());
        result.connect_activated(move |_| {
            if let Some(target) = target.upgrade() {
                open(&page);
                reveal(&target);
            }
        });
        parts.results.append(&result);
    }
}

fn subtitle_of(row: &adw::PreferencesRow) -> String {
    if let Some(action) = row.downcast_ref::<adw::ActionRow>() {
        return action
            .subtitle()
            .map(|text| text.to_string())
            .unwrap_or_default();
    }
    if let Some(expander) = row.downcast_ref::<adw::ExpanderRow>() {
        return expander.subtitle().to_string();
    }
    String::new()
}

fn collect_rows(widget: &gtk::Widget, take: &mut dyn FnMut(adw::PreferencesRow)) {
    // Use the widget's own flag. `is_visible` also checks the window, which is hidden until it
    // is shown.
    if !widget.get_visible() {
        return;
    }
    if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>() {
        if !row.title().is_empty() {
            take(row.clone());
        }
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        collect_rows(&next, take);
        child = next.next_sibling();
    }
}

fn reveal(row: &adw::PreferencesRow) {
    let mut parent = row.parent();
    while let Some(widget) = parent {
        if let Some(expander) = widget.downcast_ref::<adw::ExpanderRow>() {
            expander.set_expanded(true);
        }
        parent = widget.parent();
    }
    let row = row.clone();
    glib::idle_add_local_once(move || {
        row.grab_focus();
        row.add_css_class("search-hit");
        let weak = row.downgrade();
        glib::timeout_add_local_once(MARK, move || {
            if let Some(row) = weak.upgrade() {
                row.remove_css_class("search-hit");
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;

    // The entry's handlers held every part, the entry too, and a closed window
    // never freed its tree.
    #[test]
    fn search_releases_widgets() {
        skip_without_gtk!();
        let parts = super::Parts {
            entry: gtk::SearchEntry::new(),
            stack: adw::ViewStack::new(),
            pages: gtk::ListBox::new(),
            results: gtk::ListBox::new(),
            empty: gtk::Label::new(None),
        };
        super::connect_search(&parts, |_| {});
        let super::Parts { entry, stack, .. } = parts;
        crate::test_support::assert_dropped(entry);
        crate::test_support::assert_dropped(stack);
    }

    #[test]
    fn collects_visible_rows_skips_hidden() {
        skip_without_gtk!();
        let page = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::new();
        page.add(&group);
        let shown = adw::SwitchRow::builder()
            .title("Send read receipts")
            .build();
        let hidden = adw::SwitchRow::builder()
            .title("Windows notifications")
            .visible(false)
            .build();
        group.add(&shown);
        group.add(&hidden);
        let mut titles = Vec::new();
        super::collect_rows(page.upcast_ref(), &mut |row| {
            titles.push(row.title().to_string());
        });
        assert_eq!(titles, ["Send read receipts"]);
    }
}
