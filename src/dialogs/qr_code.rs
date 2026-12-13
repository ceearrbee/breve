//! Renders a QR code as an image, dark on light in every theme, with the quiet zone scanners need
//! and a whole number of pixels per module so edges stay sharp.

use gtk::gdk;

// Light border around the code, in modules (the QR standard requires 4).
const QUIET_ZONE: usize = 4;
const MODULE_PX: usize = 6;

// Returns the side length in pixels and the gray pixels for a code `width` modules wide.
// `modules` is row-major, `true` for dark, and missing modules count as light.
fn pixels(width: usize, modules: &[bool]) -> (usize, Vec<u8>) {
    let side = (width + 2 * QUIET_ZONE) * MODULE_PX;
    let mut gray = vec![u8::MAX; side * side];
    for (index, _) in modules.iter().enumerate().filter(|(_, dark)| **dark) {
        let (row, column) = (index / width.max(1), index % width.max(1));
        if row >= width {
            break;
        }
        let top = (row + QUIET_ZONE) * MODULE_PX;
        let left = (column + QUIET_ZONE) * MODULE_PX;
        for y in top..top + MODULE_PX {
            gray[y * side + left..y * side + left + MODULE_PX].fill(0);
        }
    }
    (side, gray)
}

pub(crate) fn texture(width: usize, modules: &[bool]) -> gdk::MemoryTexture {
    let (side, gray) = pixels(width, modules);
    let edge = i32::try_from(side).unwrap_or(i32::MAX);
    gdk::MemoryTexture::new(
        edge,
        edge,
        gdk::MemoryFormat::G8,
        &glib::Bytes::from_owned(gray),
        side,
    )
}

/// Returns the modules row by row and the width. `None` if `text` is too long to encode.
pub(crate) fn modules_of(text: &str) -> Option<(usize, Vec<bool>)> {
    use matrix_sdk_base::crypto::matrix_sdk_qrcode::qrcode::QrCode;
    let code = QrCode::new(text.as_bytes()).ok()?;
    let modules = code
        .to_colors()
        .into_iter()
        .map(|color| color.select(true, false))
        .collect();
    Some((code.width(), modules))
}

#[cfg(test)]
mod tests {
    use super::{modules_of, pixels, MODULE_PX, QUIET_ZONE};

    #[test]
    fn link_gives_square_code() {
        let (width, modules) = modules_of("https://matrix.to/#/@alice:example.org").expect("fits");
        assert!(width >= 21);
        assert_eq!(modules.len(), width * width);
        assert!(modules.iter().any(|dark| *dark));
    }

    #[test]
    fn overlong_text_returns_no_code() {
        assert!(modules_of(&"x".repeat(8_000)).is_none());
    }

    #[test]
    fn code_has_quiet_zone_modules() {
        let (side, gray) = pixels(2, &[true, false, false, true]);
        assert_eq!(side, (2 + 2 * QUIET_ZONE) * MODULE_PX);
        let at = |x: usize, y: usize| gray[y * side + x];
        let start = QUIET_ZONE * MODULE_PX;
        assert_eq!(at(0, 0), u8::MAX);
        assert_eq!(at(start - 1, start), u8::MAX);
        assert_eq!(at(start, start), 0);
        assert_eq!(at(start + MODULE_PX - 1, start + MODULE_PX - 1), 0);
        assert_eq!(at(start + MODULE_PX, start), u8::MAX);
        assert_eq!(at(start + MODULE_PX, start + MODULE_PX), 0);
    }

    #[test]
    fn short_list_draws_without_panic() {
        let (side, gray) = pixels(3, &[true]);
        assert_eq!(gray.len(), side * side);
        let (_, empty) = pixels(0, &[]);
        assert!(empty.iter().all(|&px| px == u8::MAX));
        let (_, extra) = pixels(1, &[false, true, true]);
        assert!(extra.iter().all(|&px| px == u8::MAX));
    }
}
