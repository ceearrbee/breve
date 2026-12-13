//! Profile names. One rule makes a name safe as a D-Bus name element, a path component, a desktop
//! file ID and a keyring value: 1 to 32 characters of `[a-z0-9_]`, letter first, uppercase folded.

pub(crate) const MAX_LEN: usize = 32;

// Names that no profile can use. `default` is an alias for the default profile.
const RESERVED: [&str; 3] = ["default", "profiles", "devel"];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ProfileName(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum NameError {
    #[error("the name is empty")]
    Empty,
    #[error("the name has more than 32 characters")]
    TooLong,
    #[error("the name must start with a letter")]
    NoLetterFirst,
    #[error("the name can contain only a to z, 0 to 9 and _")]
    BadCharacter,
    #[error("this name is reserved")]
    Reserved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Parsed {
    Default,
    Named(ProfileName),
}

impl ProfileName {
    pub(crate) fn parse(text: &str) -> Result<Parsed, NameError> {
        if text.is_empty() {
            return Err(NameError::Empty);
        }
        // Only ASCII folds. A look-alike letter from another script is still a bad character.
        let lower = text.to_ascii_lowercase();
        if lower == "default" {
            return Ok(Parsed::Default);
        }
        if lower.len() > MAX_LEN || lower.chars().count() > MAX_LEN {
            return Err(NameError::TooLong);
        }
        if !lower
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            return Err(NameError::BadCharacter);
        }
        if !lower.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Err(NameError::NoLetterFirst);
        }
        if RESERVED.contains(&lower.as_str()) {
            return Err(NameError::Reserved);
        }
        Ok(Parsed::Named(Self(lower)))
    }

    /// A name from a label the user types, such as "Work Mail" to `work_mail`. `None` if the label
    /// has no letter or digit in `[a-z0-9]`.
    pub(crate) fn from_label(label: &str) -> Option<Self> {
        let mut slug = String::new();
        for c in label.chars() {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                slug.push(c);
            } else if !slug.ends_with('_') && !slug.is_empty() {
                slug.push('_');
            }
        }
        let mut slug = slug.trim_end_matches('_').to_owned();
        if slug.is_empty() {
            return None;
        }
        if !slug.starts_with(|c: char| c.is_ascii_lowercase()) {
            slug.insert(0, 'p');
        }
        slug.truncate(MAX_LEN);
        let slug = slug.trim_end_matches('_');
        match Self::parse(slug) {
            Ok(Parsed::Named(name)) => Some(name),
            // A reserved word gets a `_1` suffix and still makes a profile of its own.
            Ok(Parsed::Default) | Err(NameError::Reserved) => Self::parse(&format!("{slug}_1"))
                .ok()
                .and_then(Parsed::named),
            Err(_) => None,
        }
    }

    pub(crate) fn unique(self, taken: &[Self]) -> Self {
        if !taken.contains(&self) {
            return self;
        }
        (2..)
            .find_map(|n| {
                let tail = format!("_{n}");
                let mut base = self.0.clone();
                base.truncate(MAX_LEN - tail.len());
                let candidate = Self(format!("{base}{tail}"));
                (!taken.contains(&candidate)).then_some(candidate)
            })
            .unwrap_or(self)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl Parsed {
    pub(crate) fn named(self) -> Option<ProfileName> {
        match self {
            Self::Named(name) => Some(name),
            Self::Default => None,
        }
    }
}

impl std::fmt::Display for ProfileName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(text: &str) -> String {
        match ProfileName::parse(text) {
            Ok(Parsed::Named(name)) => name.to_string(),
            other => panic!("{text:?} gave {other:?}"),
        }
    }

    #[test]
    fn plain_name_parses_folds_case() {
        assert_eq!(named("work"), "work");
        assert_eq!(named("Work_2"), "work_2");
        assert_eq!(named("a"), "a");
        assert_eq!(named(&"a".repeat(32)), "a".repeat(32));
    }

    #[test]
    fn default_name_ignores_case() {
        for text in ["default", "DEFAULT", "Default"] {
            assert_eq!(ProfileName::parse(text), Ok(Parsed::Default), "{text}");
        }
    }

    #[test]
    fn bad_names_refused_with_reason() {
        let cases: [(&str, NameError); 20] = [
            ("", NameError::Empty),
            (&"a".repeat(33), NameError::TooLong),
            ("1work", NameError::NoLetterFirst),
            ("_work", NameError::NoLetterFirst),
            ("..", NameError::BadCharacter),
            ("../x", NameError::BadCharacter),
            ("a/b", NameError::BadCharacter),
            ("a\0b", NameError::BadCharacter),
            ("a b", NameError::BadCharacter),
            ("a.b", NameError::BadCharacter),
            ("a-b", NameError::BadCharacter),
            ("ａwork", NameError::BadCharacter),
            ("wоrk", NameError::BadCharacter),
            ("work\u{200f}", NameError::BadCharacter),
            ("work\n", NameError::BadCharacter),
            ("wörk", NameError::BadCharacter),
            ("profiles", NameError::Reserved),
            ("PROFILES", NameError::Reserved),
            ("devel", NameError::Reserved),
            ("a\\b", NameError::BadCharacter),
        ];
        for (text, reason) in cases {
            assert_eq!(ProfileName::parse(text), Err(reason), "{text:?}");
        }
    }

    #[test]
    fn long_wide_name_is_refused() {
        assert!(ProfileName::parse(&"é".repeat(20)).is_err());
    }

    #[test]
    fn label_gives_name() {
        let slug = |label: &str| ProfileName::from_label(label).map(|n| n.to_string());
        assert_eq!(slug("Work Mail").as_deref(), Some("work_mail"));
        assert_eq!(slug("  Work -- Mail!  ").as_deref(), Some("work_mail"));
        assert_eq!(slug("2 work").as_deref(), Some("p2_work"));
        assert_eq!(slug("Default").as_deref(), Some("default_1"));
        assert_eq!(slug("profiles").as_deref(), Some("profiles_1"));
        assert_eq!(slug("日本"), None);
        assert_eq!(slug("___"), None);
        assert_eq!(slug(&"abc ".repeat(20)).map(|s| s.len()), Some(31));
        assert_eq!(slug(&"word ".repeat(20)).map(|s| s.len()), Some(32));
    }

    #[test]
    fn taken_name_gets_number() {
        let name = |text: &str| ProfileName::parse(text).unwrap().named().unwrap();
        let taken = [name("work"), name("work_2")];
        assert_eq!(name("work").unique(&taken).as_str(), "work_3");
        assert_eq!(name("home").unique(&taken).as_str(), "home");
        let long = name(&"a".repeat(32));
        let unique = long.clone().unique(std::slice::from_ref(&long));
        assert_eq!(unique.as_str().len(), 32);
        assert!(unique.as_str().ends_with("_2"));
    }
}
