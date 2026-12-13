// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Writes the `<release>` blocks of the app metadata from `CHANGELOG.md`, the single record of each release.
//! Software stores read the metadata and a person edits the Markdown. `src/domain/changelog.rs` tests that both readers agree.

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub date: String,
    pub summary: String,
    pub items: Vec<String>,
    /// Items by group. The key is the group heading: an area, `Fixed` for fixes under no area, or
    /// `None` for new changes under no area.
    pub groups: Vec<(Option<String>, Vec<String>)>,
}

fn kind_mark(line: &str) -> Option<bool> {
    match line.trim() {
        "Feat:" => Some(false),
        "Bug:" => Some(true),
        _ => None,
    }
}

fn heading(area: Option<String>, fixed: bool) -> Option<String> {
    area.or_else(|| fixed.then(|| "Fixed".to_owned()))
}

pub fn parse(markdown: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    let mut joins: Option<bool> = None;
    // Whether the changes under the cursor are fixes, and whether the last group is still open to
    // an item of that kind.
    let mut fixed = false;
    let mut open = false;
    for line in markdown.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            let (version, date) = heading
                .split_once(" (")
                .map_or((heading, ""), |(v, d)| (v, d.trim_end_matches(')')));
            releases.push(Release {
                version: version.trim().to_owned(),
                date: date.trim().to_owned(),
                ..Release::default()
            });
            joins = None;
            fixed = false;
            open = false;
            continue;
        }
        let Some(release) = releases.last_mut() else {
            continue;
        };
        if let Some(mark) = kind_mark(line) {
            fixed = mark;
            joins = None;
            release.groups.push((heading(None, fixed), Vec::new()));
            open = true;
        } else if let Some(area) = line.strip_prefix("### ") {
            joins = None;
            release
                .groups
                .push((heading(Some(area.trim().to_owned()), fixed), Vec::new()));
            open = true;
        } else if line.trim().is_empty() {
            joins = None;
        } else if let Some(item) = line.strip_prefix("- ") {
            release.items.push(item.trim().to_owned());
            if !open {
                release.groups.push((heading(None, fixed), Vec::new()));
                open = true;
            }
            if let Some((_, items)) = release.groups.last_mut() {
                items.push(item.trim().to_owned());
            }
            joins = Some(true);
        } else if line.starts_with("  ") && joins == Some(true) {
            if let Some(last) = release.items.last_mut() {
                join(last, line);
            }
            if let Some(last) = release.groups.last_mut().and_then(|g| g.1.last_mut()) {
                join(last, line);
            }
        } else if release.summary.is_empty() || joins == Some(false) {
            join(&mut release.summary, line);
            joins = Some(false);
        }
    }
    for release in &mut releases {
        release.groups.retain(|(_, items)| !items.is_empty());
    }
    releases
}

fn join(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(line.trim());
}

fn xml_text(line: &str) -> String {
    let escaped = crate::write::xml(line);
    // An odd backtick has no partner; the line holds no mark.
    let marked = escaped.matches('`').count().is_multiple_of(2);
    let mut out = String::with_capacity(escaped.len());
    for (i, part) in escaped.split('`').enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
        } else if marked {
            out.push_str("<code>");
            out.push_str(part);
            out.push_str("</code>");
        } else {
            out.push('`');
            out.push_str(part);
        }
    }
    out
}

/// The `<release>` blocks of `releases`, indented as the metadata holds them. Each description
/// carries `translate="no"`. The `AppStream` ITS rules read the mark there, not on `<releases>`.
/// Without it, `xgettext` put every release note in the catalog and the string review.
pub fn releases_xml(releases: &[Release]) -> String {
    let mut out = String::new();
    for release in releases {
        out.push_str(&format!(
            "    <release version=\"{}\" date=\"{}\">\n      <description translate=\"no\">\n",
            crate::write::attribute(&release.version),
            crate::write::attribute(&release.date)
        ));
        if !release.summary.is_empty() {
            out.push_str(&format!("        <p>{}</p>\n", xml_text(&release.summary)));
        }
        for (heading, items) in &release.groups {
            if let Some(heading) = heading {
                out.push_str(&format!("        <p>{}</p>\n", xml_text(heading)));
            }
            out.push_str("        <ul>\n");
            for item in items {
                out.push_str(&format!("          <li>{}</li>\n", xml_text(item)));
            }
            out.push_str("        </ul>\n");
        }
        out.push_str("      </description>\n    </release>\n");
    }
    out
}

/// `metainfo` with everything between its `<releases …>` line and its `</releases>` line replaced
/// by the blocks of `markdown`.
pub fn sync(metainfo: &str, markdown: &str) -> Result<String, String> {
    let open = metainfo
        .find("<releases")
        .ok_or("the metadata has no <releases> element")?;
    let body = metainfo[open..]
        .find('\n')
        .map(|i| open + i + 1)
        .ok_or("the <releases> line doesn't end")?;
    let close = metainfo[body..]
        .find("  </releases>")
        .map(|i| body + i)
        .ok_or("the metadata has no </releases> line")?;
    let releases = parse(markdown);
    if releases.is_empty() {
        return Err("the changelog holds no release".to_owned());
    }
    Ok(format!(
        "{}{}{}",
        &metainfo[..body],
        releases_xml(&releases),
        &metainfo[close..]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGELOG: &str = "# Changelog\n\nPreamble.\n\n## 0.2.0 (2026-09-01)\n\nA summary.\n\n\
                             - Press `F1` & read.\n- One that\n  wrapped.\n\n## 0.1.9 (2026-08-30)\n\nOld.\n";

    #[test]
    fn section_reads_as_release() {
        let releases = parse(CHANGELOG);
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].version, "0.2.0");
        assert_eq!(releases[0].date, "2026-09-01");
        assert_eq!(releases[0].summary, "A summary.");
        assert_eq!(
            releases[0].items,
            vec!["Press `F1` & read.", "One that wrapped."]
        );
        assert!(releases[1].items.is_empty());
    }

    const GROUPED: &str =
        "## 1.0 (2026-10-20)\n\nSum.\n\nFeat:\n### Conversations\n- A thread\n  wrapped.\n\n\
                           ### Moderation\n\nBug:\n- A fix.\n\n## 0.9 (x)\n\nOld.\n\n- Plain.\n";

    #[test]
    fn items_group_by_kind_area() {
        let releases = parse(GROUPED);
        assert_eq!(
            releases[0].groups,
            vec![
                (
                    Some("Conversations".to_owned()),
                    vec!["A thread wrapped.".to_owned()]
                ),
                (Some("Fixed".to_owned()), vec!["A fix.".to_owned()]),
            ]
        );
        assert_eq!(releases[0].items, vec!["A thread wrapped.", "A fix."]);
        assert_eq!(releases[1].groups, vec![(None, vec!["Plain.".to_owned()])]);
    }

    #[test]
    fn version_and_date_escaped() {
        let xml = releases_xml(&parse("## 1.0\"<b> (a&b)\n\nSum.\n"));
        assert!(
            xml.contains("<release version=\"1.0&quot;&lt;b&gt;\" date=\"a&amp;b\">"),
            "{xml}"
        );
    }

    #[test]
    fn group_heading_before_list() {
        let xml = releases_xml(&parse(GROUPED));
        assert!(xml.contains(
            "<p>Sum.</p>\n        <p>Conversations</p>\n        <ul>\n          <li>A thread wrapped.</li>\n        </ul>\n        <p>Fixed</p>\n"
        ));
        assert!(xml.contains("<p>Old.</p>\n        <ul>\n          <li>Plain.</li>"));
        assert!(!xml.contains("Moderation"), "an empty area writes nothing");
    }

    #[test]
    fn markdown_becomes_escaped_xml() {
        assert_eq!(
            xml_text("Press `F1` & a <b>"),
            "Press <code>F1</code> &amp; a &lt;b&gt;"
        );
        assert_eq!(xml_text("a lone ` stays"), "a lone ` stays");
    }

    #[test]
    fn sync_replaces_only_releases() {
        let metainfo = "<component>\n  <releases translate=\"no\">\n    <release version=\"0\" date=\"x\"/>\n  </releases>\n</component>\n";
        let out = sync(metainfo, CHANGELOG).unwrap();
        assert!(out.starts_with(
            "<component>\n  <releases translate=\"no\">\n    <release version=\"0.2.0\""
        ));
        assert!(out.contains("          <li>Press <code>F1</code> &amp; read.</li>\n"));
        assert!(out.contains("<p>Old.</p>\n      </description>"));
        assert!(out.contains("      <description translate=\"no\">\n        <p>A summary.</p>"));
        assert!(!out.contains("version=\"0\""));
        assert!(out.ends_with("  </releases>\n</component>\n"));
        assert_eq!(
            sync(&out, CHANGELOG).unwrap(),
            out,
            "a second run changes nothing"
        );
    }

    #[test]
    fn file_without_releases_errors() {
        assert!(sync("<component/>\n", CHANGELOG).is_err());
        assert!(sync("  <releases>\n  </releases>\n", "# Changelog\n").is_err());
    }
}
