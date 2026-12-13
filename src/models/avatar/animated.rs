//! Decodes animated avatars and applies the motion setting to every live one.

use std::cell::{Cell, RefCell};

use gtk::gdk;
use gtk::prelude::*;

use crate::domain::avatar_motion::{animates, animation_fits};
use crate::models::animated_paintable::{load, may_animate};
use crate::models::AnimatedPaintable;

thread_local! {
    // Motion allowed by the desktop and the app. Starts off. Tests see still avatars.
    static MOTION: Cell<bool> = const { Cell::new(false) };
    static LIVE: RefCell<Vec<glib::WeakRef<AnimatedPaintable>>> = RefCell::default();
}

pub(crate) fn motion_allowed() -> bool {
    MOTION.with(Cell::get)
}

fn plays() -> bool {
    animates(
        MOTION.with(Cell::get),
        crate::support::performance::active(),
        crate::settings::ANIMATE_AVATARS.get(),
    )
}

pub(crate) fn set_avatar_motion(motion_allowed: bool) {
    MOTION.with(|motion| motion.set(motion_allowed));
    refresh_avatar_motion();
}

pub(crate) fn refresh_avatar_motion() {
    let play = plays();
    let live: Vec<AnimatedPaintable> = LIVE.with(|live| {
        let mut live = live.borrow_mut();
        live.retain(|weak| weak.upgrade().is_some());
        live.iter().filter_map(glib::WeakRef::upgrade).collect()
    });
    for avatar in live {
        avatar.set_motion(play);
    }
}

fn fits(bytes: &[u8]) -> bool {
    let Some(frames) = super::frames::frame_count(bytes) else {
        return false;
    };
    let Some((width, height)) = crate::support::image_size::header_size(bytes) else {
        return false;
    };
    let edge = |edge: i32| u32::try_from(edge).unwrap_or(0);
    animation_fits(bytes.len(), edge(width), edge(height), frames)
}

/// `None` for a still, a broken image or one over the limits. The caller decodes it as a still.
pub(super) async fn decode_animated(bytes: &[u8]) -> Option<gdk::Paintable> {
    if !may_animate(bytes) {
        return None;
    }
    let source = glib::Bytes::from(bytes);
    let checked = source.clone();
    if !crate::support::runtime::spawn_decode(move || fits(&checked))
        .await
        .unwrap_or(false)
    {
        return None;
    }
    let animation = load(&source).await?;
    // Trust the decoded frame count, not the MIME type the sender declared.
    if animation.is_static_image() {
        return None;
    }
    let avatar = AnimatedPaintable::new_avatar(&animation, &source, plays());
    LIVE.with(|live| {
        let mut live = live.borrow_mut();
        live.retain(|weak| weak.upgrade().is_some());
        live.push(avatar.downgrade());
    });
    Some(avatar.upcast())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_FRAMES: &[u8] = &[
        0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0xff, 0x0b, 0x4e, 0x45,
        0x54, 0x53, 0x43, 0x41, 0x50, 0x45, 0x32, 0x2e, 0x30, 0x03, 0x01, 0x00, 0x00, 0x00, 0x21,
        0xf9, 0x04, 0x00, 0x03, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02,
        0x00, 0x00, 0x08, 0x06, 0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0x00, 0x21, 0xf9, 0x04, 0x01,
        0x03, 0x00, 0x01, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00,
        0x00, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x06, 0x00, 0x01,
        0x08, 0x04, 0x10, 0x10, 0x00, 0x3b,
    ];

    #[test]
    fn insert_drops_dead_avatars() {
        skip_without_gtk!();
        let context = glib::MainContext::default();
        for _ in 0..3 {
            let mut bytes = TWO_FRAMES.to_vec();
            // The bytes differ each time, so no cached copy matches.
            bytes.push(0);
            drop(context.block_on(decode_animated(&bytes)));
        }
        let alive = context
            .block_on(decode_animated(TWO_FRAMES))
            .expect("decodes");
        assert_eq!(LIVE.with(|live| live.borrow().len()), 1);
        drop(alive);
    }

    #[test]
    fn small_two_frame_gif_fits() {
        skip_without_gtk!();
        assert!(fits(TWO_FRAMES));
    }

    #[test]
    fn huge_canvas_gif_too_big() {
        skip_without_gtk!();
        let mut bytes = TWO_FRAMES.to_vec();
        bytes[6..8].copy_from_slice(&4_000_u16.to_le_bytes());
        bytes[8..10].copy_from_slice(&4_000_u16.to_le_bytes());
        assert!(!fits(&bytes));
    }

    #[test]
    fn still_png_is_no_animation() {
        skip_without_gtk!();
        let png = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4)
            .expect("a test pixbuf")
            .save_to_bufferv("png", &[])
            .expect("the pixbuf saves as PNG");
        let context = glib::MainContext::default();
        assert!(context.block_on(decode_animated(&png)).is_none());
    }

    #[test]
    fn animated_avatar_follows_motion_setting() {
        skip_without_gtk!();
        let context = glib::MainContext::default();
        set_avatar_motion(false);
        let paintable = context
            .block_on(super::super::decode_avatar(TWO_FRAMES.to_vec()))
            .expect("the GIF decodes");
        let again = context
            .block_on(super::super::decode_avatar(TWO_FRAMES.to_vec()))
            .expect("the GIF decodes again");
        assert_eq!(paintable, again, "same paintable");
        let avatar = paintable
            .downcast::<AnimatedPaintable>()
            .expect("a two-frame GIF stays animated");
        assert_eq!(avatar.intrinsic_width(), avatar.intrinsic_height());
        assert!(!avatar.is_playing(), "motion off");

        crate::settings::ANIMATE_AVATARS.set(false);
        set_avatar_motion(true);
        assert!(!avatar.is_playing(), "setting off");
        crate::settings::ANIMATE_AVATARS.set(true);
        refresh_avatar_motion();
        assert!(avatar.is_playing(), "setting on");
        set_avatar_motion(false);
        assert!(!avatar.is_playing(), "reduced motion");
    }
}
