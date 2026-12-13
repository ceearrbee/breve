//! Header capitalization of menu items, per the GNOME HIG. Tests read blueprint menus and walk
//! built menus through [`labels`].

use gtk::gio;
use gtk::prelude::*;

// Words that stay lower case in the middle of a label.
const SMALL: [&str; 17] = [
    "a", "an", "and", "as", "at", "but", "by", "for", "from", "in", "into", "of", "on", "or",
    "the", "to", "with",
];

// Verbs that take a small word as part of the verb ("Sign In", "Turn On"). That
// word keeps its capital in the middle of a label.
const PHRASAL: [&str; 3] = ["sign", "log", "turn"];

/// The words of `label` that break header capitalization. A mnemonic and a trailing
/// ellipsis don't count.
pub(crate) fn faults(label: &str) -> Vec<String> {
    let text = label.replace('_', "");
    let words: Vec<&str> = text.trim_end_matches('…').split_whitespace().collect();
    let last = words.len().saturating_sub(1);
    words
        .iter()
        .enumerate()
        .filter(|(index, word)| {
            let Some(first) = word.chars().next().filter(|c| c.is_alphabetic()) else {
                return false;
            };
            let part_of_verb = index
                .checked_sub(1)
                .is_some_and(|before| PHRASAL.contains(&words[before].to_lowercase().as_str()));
            let small = SMALL.contains(&word.to_lowercase().as_str()) && !part_of_verb;
            if small && *index != 0 && *index != last {
                first.is_uppercase()
            } else {
                first.is_lowercase()
            }
        })
        .map(|(_, word)| (*word).to_owned())
        .collect()
}

pub(crate) fn labels(model: &impl IsA<gio::MenuModel>) -> Vec<String> {
    let model = model.upcast_ref::<gio::MenuModel>();
    let mut out = Vec::new();
    for index in 0..model.n_items() {
        if let Some(label) = model
            .item_attribute_value(index, gio::MENU_ATTRIBUTE_LABEL, None)
            .and_then(|value| value.get::<String>())
        {
            out.push(label);
        }
        for link in [gio::MENU_LINK_SECTION, gio::MENU_LINK_SUBMENU] {
            if let Some(inner) = model.item_link(index, link) {
                out.extend(labels(&inner));
            }
        }
    }
    out
}

pub(crate) fn broken(model: &impl IsA<gio::MenuModel>) -> Vec<(String, Vec<String>)> {
    labels(model)
        .into_iter()
        .filter_map(|label| {
            let faults = faults(&label);
            (!faults.is_empty()).then_some((label, faults))
        })
        .collect()
}

#[cfg(test)]
mod controls;
#[cfg(test)]
pub(crate) mod rules;

#[cfg(test)]
mod tests {
    use super::faults;

    #[test]
    fn header_case_lowers_small_words() {
        assert!(faults("Mark as Read").is_empty());
        assert!(faults("_Open in New Window").is_empty());
        assert!(faults("Leave Room…").is_empty());
        assert!(faults("About Breve").is_empty());
        assert!(faults("Copy User ID").is_empty());
        assert_eq!(faults("Copy text"), ["text"]);
        assert_eq!(faults("Mark As Read"), ["As"]);
        assert!(faults("Log In").is_empty(), "final small word capitalized");
        assert!(faults("99+").is_empty(), "no letter, no rule");
        assert!(faults("Sign In Again").is_empty(), "In belongs to verb");
        assert_eq!(faults("Look In the List"), ["In"]);
    }

    fn blueprint_menu_labels() -> Vec<(String, String)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut out = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("the source directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "blp"))
            .collect();
        files.sort();
        for path in files {
            let text = std::fs::read_to_string(&path).expect("a blueprint");
            let mut in_menu = false;
            for line in text.lines() {
                if line.starts_with("menu ") {
                    in_menu = true;
                } else if line.starts_with('}') {
                    in_menu = false;
                } else if in_menu {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("label: _(\"") {
                        let label = rest.split("\")").next().unwrap_or_default();
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        out.push((name.into_owned(), label.to_owned()));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn blueprint_menus_use_header_case() {
        let labels = blueprint_menu_labels();
        assert!(labels.len() > 30, "scan finds menus: {}", labels.len());
        let broken: Vec<_> = labels
            .iter()
            .filter(|(_, label)| !faults(label).is_empty())
            .collect();
        assert!(broken.is_empty(), "bad header case: {broken:?}");
    }
}
