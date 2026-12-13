use std::collections::BTreeMap;

use super::image_packs::{PackImage, PackUsage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Usage {
    Sticker,
    Emoticon,
    /// An image with no usage of its own counts as both.
    Both,
}

impl Usage {
    pub(crate) const ALL: [Self; 3] = [Self::Sticker, Self::Emoticon, Self::Both];

    pub(crate) fn label(self) -> String {
        match self {
            Self::Sticker => gettextrs::gettext("Sticker"),
            Self::Emoticon => gettextrs::gettext("Emoticon"),
            Self::Both => gettextrs::gettext("Both"),
        }
    }
}

pub(crate) fn usage_of(image: &PackImage) -> Usage {
    let sticker = image.usage.contains(&PackUsage::Sticker);
    let emoticon = image.usage.contains(&PackUsage::Emoticon);
    match (sticker, emoticon) {
        (true, false) => Usage::Sticker,
        (false, true) => Usage::Emoticon,
        _ => Usage::Both,
    }
}

/// `Both` is stored as no usage, which every client reads as both.
pub(crate) fn set_usage(image: &mut PackImage, usage: Usage) {
    image.usage.clear();
    match usage {
        Usage::Sticker => {
            image.usage.insert(PackUsage::Sticker);
        }
        Usage::Emoticon => {
            image.usage.insert(PackUsage::Emoticon);
        }
        Usage::Both => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenameError {
    Empty,
    /// Contains a colon or space, which a `:shortcode:` cannot.
    Invalid,
    Taken,
    Missing,
}

impl RenameError {
    pub(crate) fn words(self) -> String {
        match self {
            Self::Empty => gettextrs::gettext("A shortcode can't be empty"),
            Self::Invalid => gettextrs::gettext("A shortcode can't contain a colon or a space"),
            Self::Taken => gettextrs::gettext("Another sticker has this shortcode"),
            Self::Missing => gettextrs::gettext("This sticker is no longer in the pack"),
        }
    }
}

pub(crate) fn rename(
    images: &mut BTreeMap<String, PackImage>,
    old: &str,
    new: &str,
) -> Result<(), RenameError> {
    let new = new.trim();
    if new.is_empty() {
        return Err(RenameError::Empty);
    }
    if new.contains(':') || new.chars().any(char::is_whitespace) {
        return Err(RenameError::Invalid);
    }
    if new == old {
        return Ok(());
    }
    if images.contains_key(new) {
        return Err(RenameError::Taken);
    }
    let image = images.remove(old).ok_or(RenameError::Missing)?;
    images.insert(new.to_owned(), image);
    Ok(())
}

/// `rest` holds the event fields the type does not model. An empty name removes the key.
pub(crate) fn set_pack_name(rest: &mut BTreeMap<String, serde_json::Value>, name: &str) {
    let pack = rest
        .entry("pack".to_owned())
        .or_insert_with(|| serde_json::json!({}));
    if !pack.is_object() {
        *pack = serde_json::json!({});
    }
    if let Some(pack) = pack.as_object_mut() {
        let name = name.trim();
        if name.is_empty() {
            pack.remove("display_name");
        } else {
            pack.insert("display_name".to_owned(), name.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::owned_mxc_uri;

    fn image() -> PackImage {
        PackImage::new(owned_mxc_uri!("mxc://hs/a"))
    }

    #[test]
    fn usage_round_trips_both_none() {
        let mut one = image();
        assert_eq!(usage_of(&one), Usage::Both);
        set_usage(&mut one, Usage::Sticker);
        assert_eq!(usage_of(&one), Usage::Sticker);
        set_usage(&mut one, Usage::Emoticon);
        assert_eq!(usage_of(&one), Usage::Emoticon);
        set_usage(&mut one, Usage::Both);
        assert!(one.usage.is_empty());
    }

    #[test]
    fn rename_rejects_empty_invalid_taken() {
        let mut images = BTreeMap::from([("cat".to_owned(), image()), ("dog".to_owned(), image())]);
        assert_eq!(rename(&mut images, "cat", " "), Err(RenameError::Empty));
        assert_eq!(rename(&mut images, "cat", "a:b"), Err(RenameError::Invalid));
        assert_eq!(
            rename(&mut images, "cat", "big cat"),
            Err(RenameError::Invalid)
        );
        assert_eq!(rename(&mut images, "cat", "dog"), Err(RenameError::Taken));
        assert_eq!(rename(&mut images, "fox", "owl"), Err(RenameError::Missing));
        assert_eq!(rename(&mut images, "cat", "kitty"), Ok(()));
        assert!(images.contains_key("kitty") && !images.contains_key("cat"));
    }

    #[test]
    fn pack_name_edit_leaves_usage() {
        let mut rest = BTreeMap::from([(
            "pack".to_owned(),
            serde_json::json!({"display_name": "Old", "usage": ["sticker"]}),
        )]);
        set_pack_name(&mut rest, " New ");
        assert_eq!(rest["pack"]["display_name"], "New");
        assert_eq!(rest["pack"]["usage"][0], "sticker");
        set_pack_name(&mut rest, "");
        assert!(rest["pack"].get("display_name").is_none());
    }
}
