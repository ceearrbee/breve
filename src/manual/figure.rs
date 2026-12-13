//! Images of the manual. The build draws each from real widgets in a light and a dark variant
//! (`src/manual/figures.rs`), and the page shows the variant of the current style.

use adw::prelude::*;

// Resource folder of the images, mirroring `help/C/`.
const RESOURCE: &str = "/io/github/ceearrbee/Breve/help/";

/// Pixels per page pixel, so an image is sharp on a scale-2 screen.
pub(super) const SCALE: i32 = 2;

/// Resource of image `src`, a path under `help/C/`. The dark variant is in `figures/dark/`.
pub(super) fn resource(src: &str, dark: bool) -> String {
    match (dark, src.strip_prefix("figures/")) {
        (true, Some(name)) => format!("{RESOURCE}figures/dark/{name}"),
        _ => format!("{RESOURCE}{src}"),
    }
}

/// The image `src`, at most its own width over [`SCALE`] and the page width. `alt` labels it.
pub(super) fn picture(src: &str, alt: &str) -> gtk::Widget {
    let manager = adw::StyleManager::default();
    let picture = gtk::Picture::for_resource(&resource(src, manager.is_dark()));
    picture.set_can_shrink(true);
    picture.set_content_fit(gtk::ContentFit::Contain);
    picture.set_alternative_text(Some(alt));
    picture.update_property(&[gtk::accessible::Property::Label(alt)]);
    picture.add_css_class("manual-figure");
    // The clamp measures the image at the width it gives it. The height follows the width and
    // the image never grows past its own pixels.
    let width = picture
        .paintable()
        .map_or(0, |paintable| paintable.intrinsic_width() / SCALE);
    let frame = adw::Clamp::builder()
        .maximum_size(width.max(1))
        .tightening_threshold(width.max(1))
        .child(&picture)
        .build();

    let weak = picture.downgrade();
    let src_owned = src.to_owned();
    let handler = manager.connect_dark_notify(move |manager| {
        if let Some(picture) = weak.upgrade() {
            picture.set_resource(Some(&resource(&src_owned, manager.is_dark())));
        }
    });
    crate::support::widgets::on_destroy(&picture, move || {
        adw::StyleManager::default().disconnect(handler);
    });

    // Screen readers read the image's label, so the caption is hidden from them.
    let caption = gtk::Label::new(Some(alt));
    caption.set_wrap(true);
    caption.set_justify(gtk::Justification::Center);
    caption.add_css_class("caption");
    caption.add_css_class("dimmed");
    caption.update_state(&[gtk::accessible::State::Hidden(true)]);

    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.set_margin_top(6);
    column.set_margin_bottom(6);
    column.append(&frame);
    column.append(&caption);
    column.upcast()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::manual::pages;
    use crate::manual::parse::Block;

    fn help_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("help/C")
    }

    fn named() -> Vec<(String, String)> {
        pages::all()
            .iter()
            .flat_map(|page| &page.blocks)
            .filter_map(|block| match block {
                Block::Figure { src, alt } => Some((src.clone(), alt.clone())),
                _ => None,
            })
            .collect()
    }

    fn dark(src: &str) -> String {
        resource(src, true).trim_start_matches(RESOURCE).to_owned()
    }

    #[test]
    fn manual_has_pictures() {
        assert!(named().len() >= 10, "{} pictures", named().len());
    }

    #[test]
    fn figures_bundled_light_and_dark() {
        let bundle = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("src/breve.gresource.xml"),
        )
        .expect("the gresource");
        for (src, _) in named() {
            for path in [src.clone(), dark(&src)] {
                assert!(help_dir().join(&path).is_file(), "{path} is not on disk");
                assert!(
                    bundle.contains(&format!("alias=\"help/{path}\">{path}</file>")),
                    "{path} is not in the gresource"
                );
            }
        }
    }

    #[test]
    fn every_picture_has_alt_text() {
        for (src, alt) in named() {
            assert!(alt.split_whitespace().count() >= 4, "{src}: \"{alt}\"");
        }
    }

    // An image drawn at scale 1 is soft on a scale-2 screen. A tour example is at most
    // [`super::super::figures::WIDTH`] wide, and a scale-2 image is wider than that.
    #[test]
    fn figures_drawn_at_display_scale() {
        for (src, _) in named() {
            for path in [src.clone(), dark(&src)] {
                let head = std::fs::read(help_dir().join(&path)).expect("the picture");
                let width = u32::from_be_bytes(head[16..20].try_into().expect("a PNG header"));
                assert!(
                    i64::from(width) > i64::from(super::super::figures::WIDTH),
                    "{path} is {width} pixels wide: draw it again with `just help-figures`"
                );
            }
        }
    }

    #[test]
    fn figure_files_named_by_page() {
        let named: BTreeSet<String> = named().into_iter().map(|(src, _)| src).collect();
        for folder in ["figures", "figures/dark"] {
            for entry in std::fs::read_dir(help_dir().join(folder)).expect("the pictures") {
                let name = entry.expect("an entry").file_name();
                let name = name.to_string_lossy();
                if name.ends_with(".png") {
                    let src = format!("figures/{name}");
                    assert!(named.contains(&src), "{folder}/{name}: no page names it");
                }
            }
        }
    }

    #[test]
    fn dark_variant_in_own_folder() {
        assert_eq!(
            resource("figures/home.png", false),
            "/io/github/ceearrbee/Breve/help/figures/home.png"
        );
        assert_eq!(
            resource("figures/home.png", true),
            "/io/github/ceearrbee/Breve/help/figures/dark/home.png"
        );
    }

    #[test]
    fn non_figure_path_ignores_dark_mode() {
        assert_eq!(
            resource("other/x.png", true),
            "/io/github/ceearrbee/Breve/help/other/x.png"
        );
    }
}
