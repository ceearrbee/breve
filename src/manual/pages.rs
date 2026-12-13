//! The manual's pages, compiled in from the Mallard help under `help/C/` that meson also installs.
//! An `AppImage` and a source build have no system help viewer that finds them.

use std::sync::OnceLock;

use super::parse::{parse, Page};

// Each page as its ID and source, in sidebar order within each group.
const SOURCES: &[(&str, &str)] = &[
    ("index", include_str!("../../help/C/index.page")),
    (
        "getting-started",
        include_str!("../../help/C/getting-started.page"),
    ),
    ("window-tour", include_str!("../../help/C/window-tour.page")),
    ("encryption", include_str!("../../help/C/encryption.page")),
    ("buddy-list", include_str!("../../help/C/buddy-list.page")),
    ("home", include_str!("../../help/C/home.page")),
    (
        "conversations",
        include_str!("../../help/C/conversations.page"),
    ),
    ("panels", include_str!("../../help/C/panels.page")),
    ("composer", include_str!("../../help/C/composer.page")),
    ("media", include_str!("../../help/C/media.page")),
    (
        "rooms-spaces-threads",
        include_str!("../../help/C/rooms-spaces-threads.page"),
    ),
    ("people", include_str!("../../help/C/people.page")),
    (
        "notifications",
        include_str!("../../help/C/notifications.page"),
    ),
    ("appearance", include_str!("../../help/C/appearance.page")),
    ("settings", include_str!("../../help/C/settings.page")),
    (
        "room-settings",
        include_str!("../../help/C/room-settings.page"),
    ),
    ("moderation", include_str!("../../help/C/moderation.page")),
    ("keyboard", include_str!("../../help/C/keyboard.page")),
    ("account", include_str!("../../help/C/account.page")),
    ("privacy", include_str!("../../help/C/privacy.page")),
    (
        "troubleshooting",
        include_str!("../../help/C/troubleshooting.page"),
    ),
];
// help-pages: end. `just help-apply` adds a new page before the `];` above.

// The title of `target` (`page` or `page#section`), read from its source without a full parse.
fn title_of(target: &str) -> Option<String> {
    let (id, section) = target.split_once('#').unwrap_or((target, ""));
    let (_, source) = SOURCES.iter().find(|(page, _)| *page == id)?;
    let document = roxmltree::Document::parse(source).ok()?;
    let holder = if section.is_empty() {
        document.root_element()
    } else {
        document.descendants().find(|node| {
            node.has_tag_name((MALLARD, "section")) && node.attribute("id") == Some(section)
        })?
    };
    holder
        .children()
        .find(|node| node.is_element() && node.tag_name().name() == "title")
        .map(|title| {
            title
                .descendants()
                .filter(roxmltree::Node::is_text)
                .filter_map(|node| node.text())
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
}

const MALLARD: &str = "http://projectmallard.org/1.0/";

/// Every page, parsed once. A page that doesn't parse is logged and left out.
pub(crate) fn all() -> &'static [Page] {
    static PAGES: OnceLock<Vec<Page>> = OnceLock::new();
    PAGES.get_or_init(|| {
        SOURCES
            .iter()
            .filter_map(|(id, source)| match parse(id, source, &title_of) {
                Ok(page) => Some(page),
                Err(error) => {
                    tracing::warn!(%error, "manual page failed to parse");
                    None
                }
            })
            .collect()
    })
}

pub(crate) fn find(id: &str) -> Option<&'static Page> {
    all().iter().find(|page| page.id == id)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::manual::parse::Block;

    fn help_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("help/C")
    }

    #[test]
    fn help_pages_in_manual() {
        let listed: BTreeSet<&str> = SOURCES.iter().map(|(id, _)| *id).collect();
        for entry in std::fs::read_dir(help_dir()).expect("help/C") {
            let name = entry.expect("an entry").file_name();
            let name = name.to_string_lossy();
            if let Some(id) = name.strip_suffix(".page") {
                assert!(listed.contains(id), "{id} is not in the manual");
            }
        }
    }

    #[test]
    fn pages_installed_by_meson() {
        let meson = std::fs::read_to_string(help_dir().join("../meson.build")).expect("meson");
        for (id, _) in SOURCES {
            assert!(
                meson.contains(&format!("'C/{id}.page'")),
                "{id} is not in meson"
            );
        }
    }

    #[test]
    fn index_lists_every_page() {
        let index = find("index").expect("the index");
        let groups: BTreeSet<&str> = index
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Links { group } => Some(group.as_str()),
                _ => None,
            })
            .collect();
        for page in all().iter().filter(|page| page.id != "index") {
            let group = page.group.as_deref().unwrap_or_default();
            assert!(groups.contains(group), "{} is not on the index", page.id);
        }
    }

    #[test]
    fn section_link_yields_section_title() {
        assert_eq!(title_of("panels#members").as_deref(), Some("Members"));
        assert_eq!(
            title_of("panels").as_deref(),
            Some("The bar and the side panels")
        );
        assert_eq!(title_of("panels#nothing"), None);
    }

    #[test]
    fn every_page_parses_with_title() {
        assert_eq!(all().len(), SOURCES.len());
        for page in all() {
            assert!(!page.title.is_empty(), "{} has no title", page.id);
        }
    }

    #[test]
    fn links_target_existing_sections() {
        let ids: BTreeSet<&str> = SOURCES.iter().map(|(id, _)| *id).collect();
        for page in all() {
            for block in &page.blocks {
                let markup = match block {
                    Block::Para(markup) | Block::Bullet(markup) => markup.clone(),
                    Block::Term { term, meaning } => format!("{term}{meaning}"),
                    _ => continue,
                };
                for target in markup.split("href=\"").skip(1) {
                    let target = target.split('"').next().unwrap_or_default();
                    let (id, section) = target.split_once('#').unwrap_or((target, ""));
                    assert!(ids.contains(id), "{}: no page {id}", page.id);
                    if !section.is_empty() {
                        let found = find(id).is_some_and(|linked| {
                            linked.blocks.iter().any(
                                |block| matches!(block, Block::Heading { id, .. } if id == section),
                            )
                        });
                        assert!(found, "{}: no section {target}", page.id);
                    }
                }
            }
        }
    }
}
