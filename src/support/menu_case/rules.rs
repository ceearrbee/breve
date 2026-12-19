//! Menu rules a test can read. A menu holds at most [`MOST_ITEMS`] items and a section five.
//! Each labeled item has a unique mnemonic letter.

use gtk::gio;
use gtk::prelude::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) label: String,
    pub(crate) action: Option<String>,
    pub(crate) accel: Option<String>,
    pub(crate) submenu: Option<Vec<Vec<Item>>>,
}

/// The mnemonic letter of `label`, in lower case. A doubled `__` is a plain
/// underscore.
pub(crate) fn mnemonic(label: &str) -> Option<char> {
    let mut chars = label.chars();
    while let Some(c) = chars.next() {
        if c == '_' {
            match chars.next() {
                Some('_') => {}
                Some(letter) => return Some(letter.to_ascii_lowercase()),
                None => return None,
            }
        }
    }
    None
}

fn read(model: &gio::MenuModel, index: i32, key: &str) -> Option<String> {
    model
        .item_attribute_value(index, key, None)
        .and_then(|value| value.get::<String>())
}

fn item_at(model: &gio::MenuModel, index: i32) -> Item {
    Item {
        label: read(model, index, gio::MENU_ATTRIBUTE_LABEL).unwrap_or_default(),
        action: read(model, index, gio::MENU_ATTRIBUTE_ACTION),
        accel: read(model, index, "accel"),
        submenu: model
            .item_link(index, gio::MENU_LINK_SUBMENU)
            .map(|inner| sections(&inner)),
    }
}

/// Items of `model`, section by section. Items outside a section form a section of
/// their own.
pub(crate) fn sections(model: &impl IsA<gio::MenuModel>) -> Vec<Vec<Item>> {
    let model = model.upcast_ref::<gio::MenuModel>();
    let mut out = Vec::new();
    let mut loose = Vec::new();
    for index in 0..model.n_items() {
        if let Some(inner) = model.item_link(index, gio::MENU_LINK_SECTION) {
            if !loose.is_empty() {
                out.push(std::mem::take(&mut loose));
            }
            out.push((0..inner.n_items()).map(|at| item_at(&inner, at)).collect());
        } else {
            loose.push(item_at(model, index));
        }
    }
    if !loose.is_empty() {
        out.push(loose);
    }
    out
}

/// Items one menu level may hold, counted as written (a pair that hides one of
/// its two counts as two).
pub(crate) const MOST_ITEMS: usize = 12;

/// Faults of `menu` and of each submenu: too many items, an empty section, a
/// section of more than five items, a labeled item with no letter, and a repeated
/// letter.
pub(crate) fn faults(menu: &[Vec<Item>]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: Vec<char> = Vec::new();
    let count: usize = menu.iter().map(Vec::len).sum();
    if count > MOST_ITEMS {
        out.push(format!("{count} items in one menu"));
    }
    for section in menu {
        if section.is_empty() {
            out.push("an empty section".to_owned());
        }
        if section.len() > 5 {
            out.push(format!("a section of {} items", section.len()));
        }
        for item in section {
            if let Some(letter) = mnemonic(&item.label) {
                if seen.contains(&letter) {
                    out.push(format!("{}: the letter {letter} repeats", item.label));
                }
                seen.push(letter);
            } else if !item.label.is_empty() {
                out.push(format!("{}: no letter", item.label));
            }
            if let Some(inner) = &item.submenu {
                out.extend(faults(inner));
            }
        }
    }
    out
}

pub(crate) fn plain_labels(menu: &[Vec<Item>]) -> Vec<Vec<String>> {
    menu.iter()
        .map(|section| {
            section
                .iter()
                .map(|item| item.label.replace('_', ""))
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mnemonic_is_letter_after_mark() {
        assert_eq!(mnemonic("_Reply"), Some('r'));
        assert_eq!(mnemonic("Re_ply in Thread"), Some('p'));
        assert_eq!(mnemonic("Report…"), None);
        assert_eq!(mnemonic("a__b"), None, "doubled mark is text");
        assert_eq!(mnemonic("end_"), None);
    }

    fn item(label: &str) -> Item {
        Item {
            label: label.to_owned(),
            ..Item::default()
        }
    }

    #[test]
    fn repeated_letter_long_section_faults() {
        let good = vec![vec![item("_Open"), item("_Close")], vec![item("_Leave")]];
        assert!(faults(&good).is_empty());
        let twice = vec![vec![item("_Open")], vec![item("_Other")]];
        assert_eq!(faults(&twice).len(), 1);
        let long = vec![(0..6).map(|_| item("")).collect()];
        assert_eq!(faults(&long), ["a section of 6 items"]);
        assert_eq!(faults(&[vec![]]), ["an empty section"]);
    }

    #[test]
    fn labeled_item_needs_letter() {
        assert_eq!(faults(&[vec![item("Report…")]]), ["Report…: no letter"]);
        assert!(faults(&[vec![item("")]]).is_empty(), "a custom item");
    }

    #[test]
    fn long_menu_is_fault() {
        let letters = "abcdefghijklm";
        let menu: Vec<Vec<Item>> = letters
            .chars()
            .collect::<Vec<_>>()
            .chunks(5)
            .map(|chunk| chunk.iter().map(|c| item(&format!("_{c}"))).collect())
            .collect();
        assert_eq!(faults(&menu), ["13 items in one menu"]);
        assert!(faults(&menu[..2]).is_empty(), "ten items pass");
        let mut deep = item("_More");
        deep.submenu = Some(menu.clone());
        assert_eq!(
            faults(&[vec![deep]]),
            ["13 items in one menu"],
            "submenu counted separately"
        );
    }

    #[test]
    fn submenu_has_own_letters() {
        let mut copy = item("_Copy");
        copy.submenu = Some(vec![vec![item("_Name"), item("_Address")]]);
        let menu = vec![vec![item("_Name Me"), copy]];
        assert!(faults(&menu).is_empty(), "no cross-menu clash");
        let mut bad = item("_Copy");
        bad.submenu = Some(vec![vec![item("_Name"), item("_Number")]]);
        assert_eq!(faults(&[vec![bad]]).len(), 1);
    }

    /// Parses every blueprint `menu` block by brace depth into (file, name, sections).
    pub(crate) fn blueprint_menus() -> Vec<(String, String, Vec<Vec<Item>>)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("the source directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "blp"))
            .collect();
        files.sort();
        let mut out = Vec::new();
        for path in files {
            let text = std::fs::read_to_string(&path).expect("a blueprint");
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            for (name, menu) in parse_menus(&text) {
                out.push((file.clone().into_owned(), name, menu));
            }
        }
        out
    }

    enum Frame {
        Menu(Vec<Vec<Item>>),
        Section(Vec<Item>),
        Item(Item),
        Other,
    }

    fn attach(parent: &mut Frame, child: Frame) {
        match (parent, child) {
            (Frame::Menu(sections), Frame::Section(items)) => sections.push(items),
            (Frame::Menu(sections), Frame::Item(item)) => sections.push(vec![item]),
            (Frame::Section(items), Frame::Item(item)) => items.push(item),
            (Frame::Item(owner), Frame::Section(items)) => {
                owner.submenu.get_or_insert_with(Vec::new).push(items);
            }
            (Frame::Item(owner), Frame::Item(item)) => {
                owner.submenu.get_or_insert_with(Vec::new).push(vec![item]);
            }
            _ => {}
        }
    }

    fn quoted(rest: &str) -> String {
        let rest = rest.trim_start_matches("_(");
        rest.trim_start_matches('"')
            .split('"')
            .next()
            .unwrap_or_default()
            .to_owned()
    }

    fn parse_menus(text: &str) -> Vec<(String, Vec<Vec<Item>>)> {
        let mut out = Vec::new();
        let mut stack: Vec<Frame> = Vec::new();
        let mut name = String::new();
        for line in text.lines() {
            let line = line.trim();
            if stack.is_empty() {
                if let Some(rest) = line.strip_prefix("menu ") {
                    name = rest.trim_end_matches('{').trim().to_owned();
                    stack.push(Frame::Menu(Vec::new()));
                }
                continue;
            }
            if line.starts_with("//") {
                continue;
            }
            if line.ends_with('{') {
                stack.push(match line.trim_end_matches('{').trim() {
                    "section" => Frame::Section(Vec::new()),
                    "item" | "submenu" => Frame::Item(Item::default()),
                    _ => Frame::Other,
                });
            } else if line == "}" {
                let child = stack.pop().expect("an open block");
                match stack.last_mut() {
                    Some(parent) => attach(parent, child),
                    None => {
                        if let Frame::Menu(sections) = child {
                            out.push((std::mem::take(&mut name), sections));
                        }
                    }
                }
            } else if let Some(Frame::Item(item)) = stack.last_mut() {
                if let Some(rest) = line.strip_prefix("label:") {
                    item.label = quoted(rest.trim());
                } else if let Some(rest) = line.strip_prefix("action:") {
                    item.action = Some(quoted(rest.trim()));
                } else if let Some(rest) = line.strip_prefix("accel:") {
                    item.accel = Some(quoted(rest.trim()));
                }
            }
        }
        out
    }

    fn blueprint_menu(file: &str, name: &str) -> Vec<Vec<Item>> {
        blueprint_menus()
            .into_iter()
            .find(|(f, n, _)| f == file && n == name)
            .map(|(_, _, menu)| menu)
            .expect("the menu is in the blueprint")
    }

    #[test]
    fn parser_reads_menu_structure() {
        let text = "menu m {\n  section {\n    item {\n      label: _(\"_Open\");\n      action: \"app.open\";\n      accel: \"<Control>o\";\n    }\n    submenu {\n      label: _(\"_More\");\n      section {\n        item {\n          label: _(\"_Copy\");\n        }\n      }\n    }\n  }\n  item {\n    // a note\n    label: _(\"_Quit\");\n  }\n}\n";
        let menus = parse_menus(text);
        assert_eq!(menus.len(), 1);
        let (name, menu) = &menus[0];
        assert_eq!(name, "m");
        assert_eq!(plain_labels(menu), [vec!["Open", "More"], vec!["Quit"]]);
        assert_eq!(menu[0][0].action.as_deref(), Some("app.open"));
        assert_eq!(menu[0][0].accel.as_deref(), Some("<Control>o"));
        let more = menu[0][1].submenu.as_ref().expect("a submenu");
        assert_eq!(plain_labels(more), [vec!["Copy"]]);
    }

    #[test]
    fn blueprint_menus_have_no_faults() {
        let menus = blueprint_menus();
        assert!(menus.len() >= 6, "scan finds menus: {}", menus.len());
        let broken: Vec<_> = menus
            .iter()
            .map(|(file, name, menu)| (file, name, faults(menu)))
            .filter(|(_, _, faults)| !faults.is_empty())
            .collect();
        assert!(broken.is_empty(), "{broken:#?}");
    }

    #[test]
    fn main_menu_lists_items_without_faults() {
        let menu = blueprint_menu("window.blp", "primary_menu");
        assert!(faults(&menu).is_empty(), "{:?}", faults(&menu));
        assert_eq!(
            plain_labels(&menu),
            [
                vec!["Profiles…"],
                vec!["Settings", "Keyboard Shortcuts", "Help"],
                vec!["Report a Problem…", "About Breve"],
                vec!["Sign Out…", "Quit"],
            ]
        );
    }

    #[test]
    fn name_menu_lists_account_items() {
        let menu = blueprint_menu("roster.blp", "identity_menu");
        assert!(faults(&menu).is_empty(), "{:?}", faults(&menu));
        assert_eq!(plain_labels(&menu), [vec!["Account", "Saved Messages"]]);
    }

    #[test]
    fn sort_menu_holds_mark_all_read() {
        let menu = blueprint_menu("roster.blp", "sort_menu");
        assert!(faults(&menu).is_empty(), "{:?}", faults(&menu));
        assert_eq!(
            plain_labels(&menu),
            [vec!["Activity", "Name"], vec!["Mark All as Read"]]
        );
    }

    #[test]
    fn pre_signin_menu_reaches_settings() {
        let menu = blueprint_menu("window.blp", "signed_out_menu");
        assert!(faults(&menu).is_empty(), "{:?}", faults(&menu));
        assert_eq!(
            plain_labels(&menu),
            [
                vec!["Profiles…"],
                vec!["Settings", "Help"],
                vec!["Report a Problem…", "About Breve"],
                vec!["Quit"],
            ]
        );
    }

    #[test]
    fn new_menu_lists_items_with_mnemonics() {
        let menu = blueprint_menu("roster.blp", "compose_menu");
        assert!(faults(&menu).is_empty(), "{:?}", faults(&menu));
        assert_eq!(
            plain_labels(&menu),
            [
                vec!["New Direct Message…", "New Room…", "New Space…"],
                vec!["Switch Conversation…", "Join a Room…", "Manage Your Rooms…"],
            ]
        );
        assert!(menu
            .iter()
            .flatten()
            .all(|item| mnemonic(&item.label).is_some()));
    }
}
