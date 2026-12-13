//! Reads `CHANGELOG.md` at compile time. `just changelog` writes the metainfo `<release>` blocks
//! from it, and a test fails if the two differ.

/// Areas a `### ` heading can name, in About order. Features and the changelog share them.
#[cfg(test)]
pub(crate) const AREAS: &[&str] = &[
    "Windows and tabs",
    "Conversations",
    "Composer and media",
    "Buddy list and Home",
    "People and rooms",
    "Look and size",
    "Keyboard and screen readers",
    "Security and privacy",
    "Notifications",
    "Moderation",
    "Widgets and calls",
    "Platforms and updates",
    "Help and About",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    New,
    Fixed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Section {
    pub kind: Kind,
    /// The `### ` heading, or `None` for changes under no area.
    pub area: Option<String>,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub version: String,
    pub date: String,
    pub summary: String,
    pub items: Vec<String>,
    /// The same items, grouped by kind and area.
    pub sections: Vec<Section>,
}

impl Entry {
    pub(crate) fn new_items(&self) -> impl Iterator<Item = &String> {
        self.sections
            .iter()
            .filter(|section| section.kind == Kind::New)
            .flat_map(|section| &section.items)
    }

    pub(crate) fn fixed_items(&self) -> impl Iterator<Item = &String> {
        self.sections
            .iter()
            .filter(|section| section.kind == Kind::Fixed)
            .flat_map(|section| &section.items)
    }
}

const CHANGELOG: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/CHANGELOG.md"));

pub(crate) fn entries() -> Vec<Entry> {
    parse(CHANGELOG)
}

pub(crate) fn entry_for(version: &str) -> Option<Entry> {
    entries().into_iter().find(|entry| entry.version == version)
}

/// Formats a date like `2026-10-20` as a long date in the user's language. Text that isn't
/// a date comes back unchanged.
pub(crate) fn display_date(date: &str) -> String {
    let mut parts = date.splitn(3, '-').map(str::parse::<i32>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day))) =
        (parts.next(), parts.next(), parts.next())
    else {
        return date.to_owned();
    };
    glib::DateTime::from_local(year, month, day, 0, 0, 0.0)
        .ok()
        .and_then(|time| time.format("%-d %B %Y").ok())
        .map_or_else(|| date.to_owned(), |text| text.to_string())
}

enum Slot {
    Summary,
    Item,
}

fn kind_mark(line: &str) -> Option<Kind> {
    match line.trim() {
        "Feat:" => Some(Kind::New),
        "Bug:" => Some(Kind::Fixed),
        _ => None,
    }
}

/// Parses the `## version (date)` sections, newest first. Text above the first heading is
/// ignored. A section has a one-line summary, then changes. `Feat:` starts the new changes,
/// `Bug:` the fixes, `### Area` sets the area, and each `- ` line is one change.
pub(crate) fn parse(markdown: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut slot: Option<Slot> = None;
    let mut kind = Kind::New;
    for line in markdown.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            entries.push(entry_from_heading(heading));
            slot = None;
            kind = Kind::New;
            continue;
        }
        let Some(entry) = entries.last_mut() else {
            continue;
        };
        if let Some(mark) = kind_mark(line) {
            kind = mark;
            slot = None;
            open_section(entry, kind, None);
        } else if let Some(area) = line.strip_prefix("### ") {
            slot = None;
            open_section(entry, kind, Some(plain(area)));
        } else if line.trim().is_empty() {
            slot = None;
        } else if let Some(item) = line.strip_prefix("- ") {
            push_item(entry, kind, item);
            slot = Some(Slot::Item);
        } else if line.starts_with("  ") && matches!(slot, Some(Slot::Item)) {
            if let Some(last) = entry.items.last_mut() {
                join(last, line);
            }
            if let Some(last) = entry.sections.last_mut().and_then(|s| s.items.last_mut()) {
                join(last, line);
            }
        } else if entry.summary.is_empty() || matches!(slot, Some(Slot::Summary)) {
            join(&mut entry.summary, line);
            slot = Some(Slot::Summary);
        }
    }
    for entry in &mut entries {
        entry.sections.retain(|section| !section.items.is_empty());
    }
    entries
}

fn entry_from_heading(heading: &str) -> Entry {
    let (version, date) = heading
        .split_once(" (")
        .map_or((heading, ""), |(v, d)| (v, d.trim_end_matches(')')));
    Entry {
        version: version.trim().to_owned(),
        date: date.trim().to_owned(),
        summary: String::new(),
        items: Vec::new(),
        sections: Vec::new(),
    }
}

// A kind change opens a section with no area.
fn push_item(entry: &mut Entry, kind: Kind, item: &str) {
    let item = plain(item);
    if entry.sections.last().is_none_or(|last| last.kind != kind) {
        open_section(entry, kind, None);
    }
    if let Some(section) = entry.sections.last_mut() {
        section.items.push(item.clone());
    }
    entry.items.push(item);
}

fn open_section(entry: &mut Entry, kind: Kind, area: Option<String>) {
    entry.sections.push(Section {
        kind,
        area,
        items: Vec::new(),
    });
}

fn join(text: &mut String, line: &str) {
    let line = plain(line);
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(&line);
}

fn plain(line: &str) -> String {
    line.trim().replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# Changelog

The preamble, which holds no release.

## 0.2.0 (2026-09-01)

A summary line.

- One thing
  that wrapped.
- Press `F1` & more.

## 0.1.9 (2026-08-30)

The older one.

- An older change.
";

    #[test]
    fn newest_release_comes_first() {
        let entries = parse(SAMPLE);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].version, "0.2.0");
        assert_eq!(entries[0].date, "2026-09-01");
        assert_eq!(entries[0].summary, "A summary line.");
        assert_eq!(entries[1].version, "0.1.9");
        assert_eq!(entries[1].items, vec!["An older change.".to_owned()]);
    }

    #[test]
    fn wrapped_item_joins_strips_backticks() {
        assert_eq!(
            parse(SAMPLE)[0].items,
            vec![
                "One thing that wrapped.".to_owned(),
                "Press F1 & more.".to_owned()
            ]
        );
    }

    const GROUPED: &str = "\
## 0.3.0 (2026-10-20)

The summary.

Feat:
### Conversations
- A thread
  that wrapped.
- A pin.

### Look and size
- A skin.

Bug:
- A repair.

## 0.2.9 (2026-10-01)

Old.

- An old change.
";

    #[test]
    fn changes_group_by_kind_area() {
        let entry = &parse(GROUPED)[0];
        assert_eq!(entry.summary, "The summary.");
        assert_eq!(
            entry.sections,
            vec![
                Section {
                    kind: Kind::New,
                    area: Some("Conversations".to_owned()),
                    items: vec!["A thread that wrapped.".to_owned(), "A pin.".to_owned()],
                },
                Section {
                    kind: Kind::New,
                    area: Some("Look and size".to_owned()),
                    items: vec!["A skin.".to_owned()],
                },
                Section {
                    kind: Kind::Fixed,
                    area: None,
                    items: vec!["A repair.".to_owned()],
                },
            ]
        );
        assert_eq!(entry.items.len(), 4);
        assert_eq!(entry.new_items().count(), 3);
        assert_eq!(entry.fixed_items().collect::<Vec<_>>(), vec!["A repair."]);
    }

    #[test]
    fn unmarked_release_counts_as_new() {
        let entry = &parse(GROUPED)[1];
        assert_eq!(entry.sections.len(), 1);
        assert_eq!(entry.sections[0].kind, Kind::New);
        assert_eq!(entry.sections[0].area, None);
        assert_eq!(entry.fixed_items().count(), 0);
    }

    #[test]
    fn release_after_bug_starts_new() {
        let text = "## 2 (x)\n\nS.\n\nBug:\n- A fix.\n\n## 1 (y)\n\nT.\n\n- A change.\n";
        assert_eq!(parse(text)[1].sections[0].kind, Kind::New);
    }

    #[test]
    fn area_without_change_dropped() {
        let text = "## 1 (x)\n\nS.\n\n### Moderation\n\n### Conversations\n- One.\n";
        let entry = &parse(text)[0];
        assert_eq!(entry.sections.len(), 1);
        assert_eq!(entry.sections[0].area.as_deref(), Some("Conversations"));
    }

    #[test]
    fn every_changelog_area_known() {
        for entry in entries() {
            for section in &entry.sections {
                if let Some(area) = &section.area {
                    assert!(
                        AREAS.contains(&area.as_str()),
                        "{}: unknown area {area}",
                        entry.version
                    );
                }
            }
        }
    }

    #[test]
    fn date_formats_as_long_date() {
        let shown = display_date("2026-10-20");
        assert!(shown.contains("2026") && shown.contains("20"), "{shown}");
        assert_ne!(shown, "2026-10-20");
        assert_eq!(display_date("soon"), "soon");
        assert_eq!(display_date("2026-13-40"), "2026-13-40");
        assert_eq!(display_date(""), "");
    }

    #[test]
    fn heading_splits_version_and_date() {
        let dated = entry_from_heading("0.2.0 (2026-09-01)");
        assert_eq!(dated.version, "0.2.0");
        assert_eq!(dated.date, "2026-09-01");
        let bare = entry_from_heading("Unreleased");
        assert_eq!(bare.version, "Unreleased");
        assert_eq!(bare.date, "");
        assert!(bare.items.is_empty() && bare.sections.is_empty());
    }

    #[test]
    fn item_opens_section_on_kind() {
        let mut entry = entry_from_heading("1 (x)");
        push_item(&mut entry, Kind::New, "A `new` one");
        push_item(&mut entry, Kind::New, "Another");
        push_item(&mut entry, Kind::Fixed, "A fix");
        assert_eq!(entry.items, vec!["A new one", "Another", "A fix"]);
        assert_eq!(entry.sections.len(), 2);
        assert_eq!(entry.sections[0].items.len(), 2);
        assert_eq!(entry.sections[1].kind, Kind::Fixed);
    }

    #[test]
    fn file_without_release_no_entries() {
        assert!(parse("# Changelog\n\nNothing yet.\n").is_empty());
    }

    #[test]
    fn changelog_starts_with_running_version() {
        let entries = entries();
        assert!(!entries.is_empty(), "no release in changelog");
        assert_eq!(entries[0].version, crate::config::VERSION);
        assert!(!entries[0].summary.is_empty());
        for entry in &entries {
            assert!(!entry.date.is_empty(), "{} has no date", entry.version);
        }
    }

    #[test]
    fn unknown_version_gives_none() {
        assert!(entry_for("9.9.9").is_none());
        assert!(entry_for(crate::config::VERSION).is_some());
    }

    #[test]
    fn metadata_releases_match_changelog() {
        let metainfo = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data/io.github.ceearrbee.Breve.metainfo.xml.in"
        ));
        let ours: Vec<metadata::Release> = entries().iter().map(metadata::Release::of).collect();
        assert!(metadata::parse(metainfo) == ours, "run `just changelog`");
    }

    mod metadata {
        use super::super::{plain, Entry, Kind};

        // The first `<p>` is the summary, and each later `<p>` is a section heading.
        #[derive(Debug, PartialEq, Eq)]
        pub(super) struct Release {
            version: String,
            date: String,
            summary: String,
            headings: Vec<String>,
            items: Vec<String>,
        }

        impl Release {
            pub(super) fn of(entry: &Entry) -> Self {
                Self {
                    version: entry.version.clone(),
                    date: entry.date.clone(),
                    summary: entry.summary.clone(),
                    headings: entry
                        .sections
                        .iter()
                        .filter_map(|section| match (&section.area, section.kind) {
                            (Some(area), _) => Some(area.clone()),
                            (None, Kind::Fixed) => Some("Fixed".to_owned()),
                            (None, Kind::New) => None,
                        })
                        .collect(),
                    items: entry.items.clone(),
                }
            }
        }

        pub(super) fn parse(xml: &str) -> Vec<Release> {
            xml.split("<release ")
                .skip(1)
                .filter_map(|block| {
                    let head = block.split('>').next()?;
                    let body = block.split("</release>").next()?;
                    let mut paragraphs = tagged(body, "p").into_iter();
                    Some(Release {
                        version: attribute(head, "version")?,
                        date: attribute(head, "date").unwrap_or_default(),
                        summary: paragraphs.next().unwrap_or_default(),
                        headings: paragraphs.collect(),
                        items: tagged(body, "li"),
                    })
                })
                .collect()
        }

        fn attribute(head: &str, name: &str) -> Option<String> {
            let rest = head.split(&format!("{name}=\"")).nth(1)?;
            Some(rest.split('"').next().unwrap_or_default().to_owned())
        }

        fn tagged(body: &str, tag: &str) -> Vec<String> {
            body.split(&format!("<{tag}>"))
                .skip(1)
                .filter_map(|part| part.split(&format!("</{tag}>")).next())
                .map(|text| {
                    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    plain(
                        &collapsed
                            .replace("<code>", "")
                            .replace("</code>", "")
                            .replace("&lt;", "<")
                            .replace("&gt;", ">")
                            .replace("&amp;", "&"),
                    )
                })
                .collect()
        }
    }
}
