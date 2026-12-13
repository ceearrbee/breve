/// Lowercase `type/subtype` of a declared type, or `None` if it does not parse.
pub(crate) fn essence(declared: &str) -> Option<String> {
    // A broken parameter does not change the kind.
    let head = declared.split(';').next().unwrap_or_default();
    head.trim()
        .parse::<mime::Mime>()
        .ok()
        .map(|mime| mime.essence_str().to_ascii_lowercase())
}

pub(crate) fn is(declared: Option<&str>, wanted: &str) -> bool {
    declared
        .and_then(essence)
        .is_some_and(|essence| essence == wanted)
}

pub(crate) fn is_gif(declared: Option<&str>) -> bool {
    is(declared, "image/gif")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_mime_ignores_case_params() {
        for declared in [
            "image/gif",
            "IMAGE/GIF",
            " image/gif ",
            "image/gif; x=y",
            "Image/Gif;charset=a",
            "image/gif; charset=\"",
        ] {
            assert!(is_gif(Some(declared)), "{declared}");
        }
    }

    #[test]
    fn other_broken_mime_not_gif() {
        for declared in [
            "image/png",
            "image/gifx",
            "gif",
            "",
            "image/",
            "/gif",
            "image/gif/x",
        ] {
            assert!(!is_gif(Some(declared)), "{declared}");
        }
        assert!(!is_gif(None));
    }
}
