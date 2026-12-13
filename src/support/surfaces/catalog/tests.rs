use std::collections::BTreeSet;
use std::path::Path;

use super::*;

fn sources(dir: &str, ext: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut stack = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join(dir)];
    while let Some(at) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some(ext) {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                found.push((path.display().to_string(), text));
            }
        }
    }
    found
}

fn quoted_after(text: &str, marker: &str) -> Vec<String> {
    text.match_indices(marker)
        .filter_map(|(at, _)| {
            let rest = text[at + marker.len()..].trim_start();
            let rest = rest.strip_prefix('"')?;
            Some(rest[..rest.find('"')?].to_owned())
        })
        .collect()
}

fn app_actions() -> BTreeSet<String> {
    sources("src/application", "rs")
        .iter()
        .flat_map(|(_, text)| {
            // `SimpleAction` and the `ActionEntry` helpers of `application/actions.rs`.
            let mut names = quoted_after(text, "SimpleAction::new(");
            for marker in [
                "SimpleAction::new_stateful(",
                "app_action(",
                "app_action_with(",
                "window_action(",
                "client_action(",
            ] {
                names.extend(quoted_after(text, marker));
            }
            // The one action that a constant names.
            if text.contains("SimpleAction::new(NEW_PROFILE_ACTION") {
                names.push(crate::application::NEW_PROFILE_ACTION.to_owned());
            }
            names
        })
        .collect()
}

fn room_actions() -> BTreeSet<String> {
    sources("src/room_tab", "rs")
        .iter()
        .flat_map(|(_, text)| {
            // The tuples `("name", super::RoomTab::…)` of the tool table and
            // `("name", Tag::…)` of the check items.
            ["super::RoomTab::", "Tag::"]
                .into_iter()
                .flat_map(|marker| text.match_indices(marker))
                .filter_map(|(at, _)| {
                    let head = &text[..at];
                    let open = head.rfind("(\"")?;
                    let name = &head[open + 2..];
                    let name = &name[..name.find('"')?];
                    (head[open..] == format!("(\"{name}\", ")).then(|| name.to_owned())
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn steps() -> impl Iterator<Item = Step> {
    CATALOG
        .iter()
        .flat_map(|surface| surface.steps.iter().copied())
}

#[test]
fn surfaces_unique_id_step() {
    let mut seen = BTreeSet::new();
    for surface in CATALOG {
        assert!(seen.insert(surface.id), "{} twice", surface.id);
        assert!(!surface.steps.is_empty(), "{} opens nothing", surface.id);
        assert!(!surface.title.trim().is_empty());
        assert!(!surface.group.trim().is_empty());
    }
}

#[test]
fn app_actions_surface_or_reason() {
    let actions = app_actions();
    assert!(actions.contains("about"), "app action found");
    let opened: BTreeSet<&str> = steps()
        .filter_map(|step| match step {
            Step::App(name) | Step::AppWith(name, _) => Some(name),
            _ => None,
        })
        .collect();
    let excused: BTreeSet<&str> = NOT_SURFACES.iter().map(|(name, _)| *name).collect();
    let missing: Vec<&String> = actions
        .iter()
        .filter(|name| !opened.contains(name.as_str()) && !excused.contains(name.as_str()))
        .collect();
    assert!(missing.is_empty(), "no surface opens {missing:?}");
    for name in opened.iter().chain(excused.iter()) {
        assert!(actions.contains(*name), "app.{name} does not exist");
    }
}

#[test]
fn room_actions_surface_or_reason() {
    let actions = room_actions();
    assert!(actions.contains("members"), "room action found");
    let opened: BTreeSet<&str> = steps()
        .filter_map(|step| match step {
            Step::Room(name) => Some(name),
            _ => None,
        })
        .collect();
    let excused: BTreeSet<&str> = NOT_ROOM_SURFACES.iter().map(|(name, _)| *name).collect();
    let missing: Vec<&String> = actions
        .iter()
        .filter(|name| !opened.contains(name.as_str()) && !excused.contains(name.as_str()))
        .collect();
    assert!(missing.is_empty(), "no surface opens room.{missing:?}");
    for name in opened.iter().chain(excused.iter()) {
        assert!(actions.contains(*name), "room.{name} does not exist");
    }
}

#[test]
fn room_settings_icons_are_pages() {
    let markup = sources("src", "blp")
        .into_iter()
        .find(|(path, _)| path.ends_with("room_settings.blp"))
        .map(|(_, text)| text)
        .expect("room_settings.blp");
    for step in steps() {
        if let Step::Page("RoomSettingsWindow", icon) = step {
            assert!(
                markup.contains(&format!("icon-name: \"{icon}\"")),
                "no Room Settings page {icon}"
            );
        }
    }
}

#[test]
fn menu_icons_exist_in_markup() {
    let markup: String = sources("src", "blp")
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    for step in steps() {
        match step {
            Step::Menu(id) => assert!(
                markup.contains(&format!("MenuButton {id} {{")),
                "no menu button {id}"
            ),
            Step::Page(kind, icon) => {
                assert!(
                    markup.contains(&format!("icon-name: \"{icon}\"")),
                    "no page icon {icon}"
                );
                let types: String = sources("src", "rs").into_iter().map(|(_, t)| t).collect();
                assert!(
                    types.contains(&format!("const NAME: &'static str = \"{kind}\";")),
                    "no window type {kind}"
                );
            }
            _ => {}
        }
    }
}

#[test]
fn action_accepts_target() {
    let pages = sources("src", "blp")
        .into_iter()
        .find(|(path, _)| path.ends_with("preferences.blp"))
        .map(|(_, text)| text)
        .expect("preferences.blp");
    for step in steps() {
        if let Step::AppWith(action, target) = step {
            match action {
                "preferences-page" => assert!(
                    pages.contains(&format!("name: \"{target}\"")),
                    "no Settings page {target}"
                ),
                "show-around" => assert!(
                    crate::onboarding::walks::WalkId::from_key(target).is_some(),
                    "no walk {target}"
                ),
                "guided-tour" => {}
                other => panic!("app.{other} has a target with no check"),
            }
        }
    }
}

#[test]
fn list_line_names_every_surface() {
    let line = list_line();
    assert_eq!(line.matches('\n').count(), 1);
    let value: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
    let ids: Vec<&str> = value["surfaces"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|surface| surface["id"].as_str())
        .collect();
    assert_eq!(ids.len(), CATALOG.len());
    assert_eq!(ids[0], CATALOG[0].id);
}

#[test]
fn request_parses() {
    assert_eq!(parse(r#"{"list":true}"#), Ok(Request::List));
    assert_eq!(
        parse("{\"open\":\"about\"}\n"),
        Ok(Request::Open("about".to_owned()))
    );
}

#[test]
fn bad_request_says_why() {
    assert!(parse("").is_err());
    assert!(parse("not json").is_err());
    assert!(parse(r#"{"list":false}"#).is_err());
    assert!(parse(r#"{"open":7}"#).is_err());
    assert!(parse(r#"{"open":"no-such-surface"}"#).is_err());
    assert!(parse(r#"["open","about"]"#).is_err());
    let long = format!(r#"{{"open":"about","pad":"{}"}}"#, "x".repeat(LINE_CAP));
    assert_eq!(parse(&long), Err("the line is too long".to_owned()));
}

#[test]
fn answer_is_one_line_json() {
    let texts = vec!["Open".to_owned(), "two\nlines \"quoted\"".to_owned()];
    for line in [
        opened_line("about", &texts),
        failed_line("about", "no room is open"),
        error_line("the line is not JSON"),
    ] {
        assert_eq!(line.matches('\n').count(), 1, "{line}");
        serde_json::from_str::<serde_json::Value>(line.trim_end()).unwrap();
    }
    let value: serde_json::Value =
        serde_json::from_str(opened_line("about", &texts).trim_end()).unwrap();
    assert_eq!(value["texts"][1], "two\nlines \"quoted\"");
}

// Each message step must name a real `row.*` action that opens a surface. An
// action that acts at once (add-sticker uploads, save keeps, pin pins) would
// change the account every time the editor walks the list.
#[test]
fn message_steps_open_surfaces() {
    const OPENS: &[&str] = &[
        "forward",
        "details",
        "edit-history",
        "report",
        "delete",
        "enlarge-media",
        "bot-ban",
        "list-ban",
    ];
    let source = sources("src/chat/row", "rs")
        .into_iter()
        .find(|(path, _)| path.ends_with("row/imp.rs"))
        .map(|(_, text)| text)
        .expect("src/chat/row/imp.rs");
    let table = &source[source.find("const ROW_ACTIONS").expect("ROW_ACTIONS")..];
    let table = &table[..table.find("];").expect("the table of row actions")];
    for step in steps() {
        if let Step::Message(name) = step {
            assert!(table.contains(&format!("\"{name}\"")), "no row.{name}");
            assert!(OPENS.contains(&name), "row.{name} opens nothing");
        }
    }
}
