//! Background image of one conversation, one provider rule per tab class.
//! The scroller draws it. The list is as tall as its messages and would scroll the image away.

use super::providers::{install, Layer};
use crate::support::i18n::N_;

pub(crate) const FITS: &[(&str, &str)] = &[
    ("fill", N_("Fill the pane")),
    ("fit", N_("Show the whole picture")),
    ("tile", N_("Repeat the picture")),
];

// Digest of the room ID. A CSS class can't contain `!` or `:`.
pub(crate) fn background_class(room_id: &str) -> String {
    format!("room-bg-{:016x}", super::zoom::fnv1a(room_id))
}

// Long edge of a stored image, the width of a pane on a 5K display.
const MAX_IMAGE_EDGE: i32 = 2560;

/// Reloads the whole layer in one read and one provider load. Low-performance mode loads it empty.
pub(crate) fn apply_room_backgrounds() {
    let css = if crate::support::performance::active() {
        String::new()
    } else {
        backgrounds_css(&crate::settings::room_backgrounds(), modified)
    };
    install(Layer::RoomBackground, &css);
}

/// Per profile: a copy is named for its room, and two profiles can share a room.
pub(crate) fn backgrounds_dir() -> std::path::PathBuf {
    crate::support::paths::profile_dir(&crate::support::paths::data_root()).join("backgrounds")
}

fn oversized(width: i32, height: i32) -> bool {
    width.max(height) > MAX_IMAGE_EDGE
}

// Larger files are re-encoded even if small in pixels, as CSS decodes them whole on the GTK thread.
const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// Scales `bytes` so the long edge is at most [`MAX_IMAGE_EDGE`], but keeps a small image as is.
/// `None` if the size can't be read or the image is too large to decode.
pub(crate) fn fit_image(bytes: Vec<u8>) -> Option<Vec<u8>> {
    let (width, height) = crate::models::header_size(&bytes)?;
    if !oversized(width, height) && bytes.len() <= MAX_IMAGE_BYTES {
        return Some(bytes);
    }
    fitted(&bytes)
}

// Scales to `MAX_IMAGE_EDGE` and encodes as JPEG at quality 90, or PNG if it has alpha.
fn fitted(bytes: &[u8]) -> Option<Vec<u8>> {
    let pixbuf = crate::models::pixbuf_capped(bytes, MAX_IMAGE_EDGE)?;
    let pixbuf = pixbuf.apply_embedded_orientation().unwrap_or(pixbuf);
    if pixbuf.has_alpha() {
        pixbuf.save_to_bufferv("png", &[]).ok()
    } else {
        pixbuf.save_to_bufferv("jpeg", &[("quality", "90")]).ok()
    }
}

fn modified(path: &str) -> u128 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos())
}

// Each rule includes the file's revision. A new image at the same path therefore changes the sheet.
fn backgrounds_css(
    rooms: &[(String, String, String, bool)],
    revision: impl Fn(&str) -> u128,
) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    for (room, path, fit, veil) in rooms.iter().filter(|(_, path, _, _)| !path.is_empty()) {
        let rule = room_css(room, path, fit, *veil);
        let _ = write!(out, "/* {} */\n{rule}", revision(path));
    }
    out
}

const VEIL: f32 = 0.66;
// Share of window color with the veil off. Text over a photo needs some.
const MIN_VEIL: f32 = 0.3;

const fn veil_alpha(veil: bool) -> f32 {
    if veil {
        VEIL
    } else {
        MIN_VEIL
    }
}

fn room_css(room_id: &str, path: &str, fit: &str, veil: bool) -> String {
    let class = background_class(room_id);
    let uri = file_uri(path);
    let alpha = veil_alpha(veil);
    let veil = format!(
        "linear-gradient(alpha(@window_bg_color, {alpha}), alpha(@window_bg_color, {alpha})), "
    );
    let scenes = scene_css(&class, &uri);
    let (size, repeat) = match fit {
        "tile" => ("auto", "repeat"),
        "fit" => ("contain", "no-repeat"),
        _ => ("cover", "no-repeat"),
    };
    format!(
        ".{class} .chat-canvas {{\n\
         \x20 background-image: {veil}url(\"{uri}\");\n\
         \x20 background-size: {size};\n\
         \x20 background-repeat: {repeat};\n\
         \x20 background-position: center;\n\
         }}\n\
         .{class} .chat-canvas > * ,\n\
         .{class} .message-list {{ background-color: transparent; }}\n\
         {scenes}"
    )
}

// The image again in the header of each skin that draws it as a scene. It fades to the
// `<skin>_scene_fade` color, with a `MIN_VEIL` wash under the title.
fn scene_css(class: &str, uri: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    for skin in super::sheets::SCENE_SKINS {
        let _ = write!(
            out,
            ".room-skin-{skin}.{class} .room-header {{\n\
             \x20 background-image: linear-gradient(to bottom, alpha(@{skin}_scene_fade, {MIN_VEIL}) 45%, \
             alpha(@{skin}_scene_fade, 0.6)), url(\"{uri}\");\n\
             \x20 background-size: cover;\n\
             \x20 background-position: center;\n\
             }}\n"
        );
    }
    out
}

// Removes quotes and backslashes, which could end `url("…")` early.
fn file_uri(path: &str) -> String {
    let clean: String = path
        .chars()
        .filter(|c| *c != '"' && *c != '\\' && *c != '\'' && !c.is_control())
        .collect();
    if clean.starts_with("file:") {
        return clean;
    }
    format!("file://{clean}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names_one_room() {
        let one = background_class("!a:example.org");
        assert_eq!(one, background_class("!a:example.org"));
        assert_ne!(one, background_class("!b:example.org"));
        assert!(one.starts_with("room-bg-"));
        assert!(!one.contains('!') && !one.contains(':'));
    }

    #[test]
    fn each_fit_states_itself() {
        let fill = room_css("!a:example.org", "/pictures/a.png", "fill", false);
        assert!(fill.contains("background-size: cover"));
        assert!(fill.contains("no-repeat"));
        assert!(fill.contains("url(\"file:///pictures/a.png\")"));
        let fit = room_css("!a:example.org", "/pictures/a.png", "fit", false);
        assert!(fit.contains("background-size: contain"));
        let tile = room_css("!a:example.org", "/pictures/a.png", "tile", false);
        assert!(tile.contains("background-size: auto"));
        assert!(tile.contains("background-repeat: repeat"));
    }

    #[test]
    fn veil_washes_window_color() {
        let with = room_css("!a:example.org", "/a.png", "fill", true);
        assert!(with.contains("alpha(@window_bg_color, 0.66)"));
        let without = room_css("!a:example.org", "/a.png", "fill", false);
        assert!(
            without.contains("alpha(@window_bg_color, 0.3)"),
            "{without}"
        );
        assert!(veil_alpha(false) > 0.0 && veil_alpha(false) < veil_alpha(true));
    }

    #[test]
    fn scene_header_keeps_title_wash() {
        let css = scene_css("room-bg-0", "file:///a.png");
        assert!(
            css.contains(&format!("_scene_fade, {MIN_VEIL}) 45%")),
            "{css}"
        );
        assert!(!css.contains("_scene_fade, 0) 45%"), "{css}");
    }

    #[test]
    fn log_is_transparent_over_picture() {
        let css = room_css("!a:example.org", "/a.png", "fill", true);
        assert!(css.contains(".message-list { background-color: transparent; }"));
    }

    #[test]
    fn new_picture_changes_sheet() {
        let rooms = vec![(
            "!a:example.org".to_owned(),
            "/pictures/room-bg.picture".to_owned(),
            "fill".to_owned(),
            false,
        )];
        assert_ne!(
            backgrounds_css(&rooms, |_| 1),
            backgrounds_css(&rooms, |_| 2)
        );
        assert_eq!(
            backgrounds_css(&rooms, |_| 1),
            backgrounds_css(&rooms, |_| 1)
        );
    }

    #[test]
    fn no_picture_emits_no_rule() {
        let rooms = vec![(
            "!a:example.org".to_owned(),
            String::new(),
            "fill".to_owned(),
            true,
        )];
        assert!(backgrounds_css(&rooms, |_| 0).is_empty());
        assert!(backgrounds_css(&[], |_| 0).is_empty());
    }

    #[test]
    fn scene_skin_picture_in_header() {
        let css = room_css("!a:example.org", "/pictures/a.png", "fill", false);
        let class = background_class("!a:example.org");
        assert!(css.contains(&format!(".room-skin-aero.{class} .room-header")));
        assert!(css.contains(&format!(".room-skin-breve.{class} .room-header")));
        assert_eq!(
            css.matches(".room-header").count(),
            super::super::sheets::SCENE_SKINS.len(),
            "header rule per skin"
        );
    }

    #[test]
    fn path_quote_cannot_end_rule() {
        assert_eq!(file_uri("/a\"b.png"), "file:///ab.png");
        assert_eq!(file_uri("file:///a.png"), "file:///a.png");
    }

    fn encoded(width: i32, height: i32, alpha: bool, format: &str) -> Vec<u8> {
        let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, alpha, 8, width, height)
            .expect("a test pixbuf");
        pixbuf.fill(0x3584_e4ff);
        pixbuf
            .save_to_bufferv(format, &[])
            .expect("the pixbuf saves")
    }

    fn size_of(bytes: &[u8]) -> (i32, i32) {
        crate::models::header_size(bytes).expect("the bytes are a picture")
    }

    #[test]
    fn only_picture_over_edge_oversized() {
        assert!(!oversized(MAX_IMAGE_EDGE, 10));
        assert!(!oversized(10, MAX_IMAGE_EDGE));
        assert!(oversized(MAX_IMAGE_EDGE + 1, 10));
        assert!(oversized(10, MAX_IMAGE_EDGE + 1));
    }

    #[test]
    fn large_opaque_picture_becomes_jpeg() {
        let fitted = fit_image(encoded(MAX_IMAGE_EDGE * 2, 200, false, "png")).expect("fitted");
        assert!(fitted.starts_with(&[0xff, 0xd8]), "JPEG");
        assert_eq!(size_of(&fitted), (MAX_IMAGE_EDGE, 100));
    }

    #[test]
    fn large_alpha_picture_fits_as_png() {
        let fitted = fit_image(encoded(MAX_IMAGE_EDGE + 640, 100, true, "png")).expect("fitted");
        assert!(fitted.starts_with(b"\x89PNG"), "PNG");
        assert_eq!(size_of(&fitted).0, MAX_IMAGE_EDGE);
    }

    #[test]
    fn small_picture_is_unchanged() {
        let small = encoded(800, 600, false, "png");
        assert_eq!(fit_image(small.clone()), Some(small));
    }

    #[test]
    fn unfittable_bytes_refused() {
        assert_eq!(fit_image(b"not a picture".to_vec()), None);
        let mut huge = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        huge.extend(20_000u32.to_be_bytes());
        huge.extend(20_000u32.to_be_bytes());
        assert_eq!(fit_image(huge), None);
    }

    // GTK drops a rule it can't read and says nothing. Only loading it reveals the fault.
    #[test]
    fn layer_parses() {
        skip_without_gtk!();
        let rooms = vec![
            (
                "!a:example.org".to_owned(),
                "/pictures/a.png".to_owned(),
                "fill".to_owned(),
                true,
            ),
            (
                "!b:example.org".to_owned(),
                "/pictures/b.png".to_owned(),
                "tile".to_owned(),
                false,
            ),
        ];
        let css = backgrounds_css(&rooms, |_| 0);
        let provider = gtk::CssProvider::new();
        let failed = std::rc::Rc::new(std::cell::Cell::new(false));
        provider.connect_parsing_error(glib::clone!(
            #[strong]
            failed,
            move |_, section, error| {
                eprintln!("{section}: {error}");
                failed.set(true);
            }
        ));
        provider.load_from_string(&css);
        assert!(!failed.get(), "layer must parse");
    }
}
