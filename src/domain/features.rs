const FEATURES: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/FEATURES.md"));

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Group {
    /// The `## ` heading, one of the areas of `changelog::AREAS`.
    pub title: String,
    /// The `Manual:` target, as `page` or `page#section`.
    pub manual: Option<String>,
    pub items: Vec<String>,
}

pub(crate) fn groups() -> Vec<Group> {
    parse(FEATURES)
}

// The `## ` groups of `markdown`, with their `Manual:` line and `- ` items. A line that
// starts with two spaces continues the item above it. An item above the first heading goes
// into a group with no title.
fn parse(markdown: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut open = false;
    for line in markdown.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            groups.push(Group {
                title: title.trim().to_owned(),
                ..Group::default()
            });
            open = false;
            continue;
        }
        if let Some(target) = line.strip_prefix("Manual:") {
            if let Some(group) = groups.last_mut() {
                group.manual = Some(target.trim().to_owned());
            }
            open = false;
        } else if let Some(item) = line.strip_prefix("- ") {
            if groups.is_empty() {
                groups.push(Group::default());
            }
            if let Some(group) = groups.last_mut() {
                group.items.push(plain(item));
            }
            open = true;
        } else if open && line.starts_with("  ") {
            if let Some(last) = groups.last_mut().and_then(|group| group.items.last_mut()) {
                last.push(' ');
                last.push_str(&plain(line));
            }
        } else {
            open = false;
        }
    }
    groups.retain(|group| !group.items.is_empty());
    groups
}

fn plain(text: &str) -> String {
    text.trim().replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_items_one_line_each() {
        let text = "# Features\n\nSome prose.\n\n## Conversations\n\nManual: conversations#tabs\n\n\
                    - One\n- Two that\n  wrapped.\n\nMore prose.\n\n## Moderation\n\n## Look and size\n\n- Three\n";
        assert_eq!(
            parse(text),
            vec![
                Group {
                    title: "Conversations".to_owned(),
                    manual: Some("conversations#tabs".to_owned()),
                    items: vec!["One".to_owned(), "Two that wrapped.".to_owned()],
                },
                Group {
                    title: "Look and size".to_owned(),
                    manual: None,
                    items: vec!["Three".to_owned()],
                },
            ],
            "a group with no item is dropped"
        );
    }

    #[test]
    fn item_before_heading_gets_untitled_group() {
        let groups = parse("- Lone\n");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].title, "");
        assert_eq!(groups[0].items, vec!["Lone"]);
    }

    // A row shows markup as text, so every feature line is plain text.
    #[test]
    fn real_list_holds_plain_text() {
        let groups = groups();
        assert!(!groups.is_empty());
        for line in groups.iter().flat_map(|group| &group.items) {
            assert!(!line.contains('<'), "markup left in: {line}");
        }
    }

    #[test]
    fn feature_groups_name_area_manual() {
        for group in groups() {
            assert!(
                crate::domain::changelog::AREAS.contains(&group.title.as_str()),
                "unknown area {}",
                group.title
            );
            let target = group.manual.expect("each group names its manual page");
            let (page, section) = target.split_once('#').unwrap_or((&target, ""));
            assert!(
                crate::manual::has_target(page, section),
                "{}: the manual has no {target}",
                group.title
            );
        }
    }
}
