//! Stable colors for spaces and users. A space gets a chip in the buddy list and a dot in the
//! conversation header. Its hues differ from the sender palette (`style/log.css`).

pub(crate) const SPACE_COLORS: usize = 8;

/// CSS classes per space color bucket. The rules are `.space-c*` in `style/log.css`.
pub(crate) const SPACE_COLOR_CLASSES: [&str; SPACE_COLORS] = [
    "space-c0", "space-c1", "space-c2", "space-c3", "space-c4", "space-c5", "space-c6", "space-c7",
];

/// Number of user color buckets. Users get the warmer, more saturated set.
pub(crate) const SENDER_COLORS: usize = 8;

/// Name color of each bucket on a light surface. The `@sender_c*` CSS tokens, the composer
/// swatches and the HTML export all read it.
pub(crate) const SENDER_LIGHT: [&str; SENDER_COLORS] = [
    "#c0392b", "#c0660a", "#92840a", "#1e8449", "#178a8a", "#2a6fb0", "#7d5ba6", "#b03060",
];

/// The same hues, lighter and more saturated, for a dark surface.
pub(crate) const SENDER_DARK: [&str; SENDER_COLORS] = [
    "#ef7a70", "#e29142", "#c9ba3e", "#54c085", "#48c4c4", "#74acea", "#b89ada", "#e4789e",
];

pub(crate) fn sender_tokens_css(colors: &[&str; SENDER_COLORS]) -> String {
    use std::fmt::Write as _;
    colors
        .iter()
        .enumerate()
        .fold(String::new(), |mut css, (index, color)| {
            let _ = writeln!(css, "@define-color sender_c{index} {color};");
            css
        })
}

/// A swatch shows the sent color. It uses the light hue on every color scheme.
pub(crate) fn swatch_css() -> String {
    use std::fmt::Write as _;
    SENDER_LIGHT
        .iter()
        .enumerate()
        .fold(String::new(), |mut css, (index, color)| {
            let _ = writeln!(
                css,
                ".color-swatch.swatch-{index} {{ background-image: image({color}); }}"
            );
            css
        })
}

/// CSS classes for a user's name color. The rules are `.sender-c*` in `style/log.css`.
pub(crate) const SENDER_COLOR_CLASSES: [&str; SENDER_COLORS] = [
    "sender-c0",
    "sender-c1",
    "sender-c2",
    "sender-c3",
    "sender-c4",
    "sender-c5",
    "sender-c6",
    "sender-c7",
];

/// Matching avatar rings. The rules are `.sender-ring-*` in `style/log.css`.
pub(crate) const SENDER_RING_CLASSES: [&str; SENDER_COLORS] = [
    "sender-ring-0",
    "sender-ring-1",
    "sender-ring-2",
    "sender-ring-3",
    "sender-ring-4",
    "sender-ring-5",
    "sender-ring-6",
    "sender-ring-7",
];

/// The timeline, buddy list and export all read this and agree on a user's color.
pub(crate) fn sender_color_index(user_id: &str) -> usize {
    color_bucket(user_id, SENDER_COLORS)
}

pub(crate) fn sender_ring_class(user_id: &str) -> &'static str {
    SENDER_RING_CLASSES[sender_color_index(user_id)]
}

pub(crate) fn color_bucket(id: &str, buckets: usize) -> usize {
    use std::hash::{Hash, Hasher};
    // `DefaultHasher::new` has no seed. The bucket is the same on every run.
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    let buckets = u64::try_from(buckets.max(1)).unwrap_or(1);
    usize::try_from(hasher.finish() % buckets).unwrap_or(0)
}

fn space_color_index(space_id: &str) -> usize {
    color_bucket(space_id, SPACE_COLORS)
}

pub(crate) fn space_color_class(space_id: &str) -> &'static str {
    SPACE_COLOR_CLASSES[space_color_index(space_id)]
}

#[cfg(test)]
mod tests {
    #[test]
    fn palette_css_has_tokens_swatches() {
        let tokens = super::sender_tokens_css(&super::SENDER_DARK);
        assert_eq!(tokens.lines().count(), super::SENDER_COLORS);
        assert!(tokens.contains("@define-color sender_c7 #e4789e;"));
        let swatches = super::swatch_css();
        assert!(swatches.contains(".color-swatch.swatch-0 { background-image: image(#c0392b); }"));
    }

    use super::{space_color_class, space_color_index, SPACE_COLORS, SPACE_COLOR_CLASSES};

    #[test]
    fn index_stable_and_in_range() {
        let id = "!myspace:example.org";
        let first = space_color_index(id);
        assert_eq!(first, space_color_index(id), "must be stable run-to-run");
        assert!(first < SPACE_COLORS);
        assert_eq!(space_color_class(id), SPACE_COLOR_CLASSES[first]);
    }

    #[test]
    fn distinct_ids_spread_across_buckets() {
        let ids = [
            "!a:example.org",
            "!b:example.org",
            "!c:example.org",
            "!d:example.org",
            "!e:example.org",
            "!f:example.org",
            "!g:example.org",
            "!h:example.org",
        ];
        let distinct: std::collections::HashSet<usize> =
            ids.iter().map(|id| space_color_index(id)).collect();
        assert!(distinct.len() > 1, "ids spread across buckets");
    }
}
