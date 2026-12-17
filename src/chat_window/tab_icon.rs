//! A room's avatar or initials on its tab, in the avatar's shape. The `tab-room-pictures` setting
//! and high contrast turn it off, in the timeline and the header too.

use adw::prelude::*;
use gtk::{gdk, graphene, gsk, pango};

use crate::models::RoomObject;

const TAB_ICON: i32 = 16;

// Initials colors of `Adw.Avatar`: text, gradient top, gradient bottom. A copy of libadwaita's
// `$avatarcolorlist`, which makes a tab match the buddy list.
#[expect(
    clippy::unreadable_literal,
    reason = "hex colors, as in the stylesheet"
)]
const AVATAR_COLORS: [(u32, u32, u32); 14] = [
    (0xcfe1f5, 0x83b6ec, 0x337fdc),
    (0xcaeaf2, 0x7ad9f1, 0x0f9ac8),
    (0xcef8d8, 0x8de6b1, 0x29ae74),
    (0xe6f9d7, 0xb5e98a, 0x6ab85b),
    (0xf9f4e1, 0xf8e359, 0xd29d09),
    (0xffead1, 0xffcb62, 0xd68400),
    (0xffe5c5, 0xffa95a, 0xed5b00),
    (0xf8d2ce, 0xf78773, 0xe62d42),
    (0xfac7de, 0xe973ab, 0xe33b6a),
    (0xe7c2e8, 0xcb78d4, 0x9945b5),
    (0xd5d2f5, 0x9e91e8, 0x7a59ca),
    (0xf2eade, 0xe3cf9c, 0xb08952),
    (0xe5d6ca, 0xbe916d, 0x785336),
    (0xd8d7d3, 0xc0bfbc, 0x6e6d71),
];

// As `Adw.Avatar` picks it: `g_str_hash`, which reads each byte as a signed char.
fn color_index(name: &str) -> usize {
    let hash = name.bytes().fold(5381u32, |hash, byte| {
        #[expect(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
        let byte = i32::from(byte as i8) as u32;
        hash.wrapping_mul(33).wrapping_add(byte)
    });
    hash as usize % AVATAR_COLORS.len()
}

fn initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default()
}

fn rgba(hex: u32) -> gdk::RGBA {
    let channel = |shift: u32| f32::from(u8::try_from((hex >> shift) & 0xff).unwrap_or(0)) / 255.0;
    gdk::RGBA::new(channel(16), channel(8), channel(0), 1.0)
}

// GTK aborts on a renderer that is dropped while realized, where its assertions are on (FreeBSD).
struct Realized(gsk::CairoRenderer);

impl Drop for Realized {
    fn drop(&mut self) {
        self.0.unrealize();
    }
}

thread_local! {
    static RENDERER: std::cell::RefCell<Option<Realized>> =
        const { std::cell::RefCell::new(None) };
    // Set at quit after the renderer is released, so no avatar creates another one then.
    static RELEASED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn with_renderer<R>(with: impl FnOnce(&gsk::Renderer) -> R) -> Option<R> {
    if RELEASED.get() {
        return None;
    }
    RENDERER.with(|held| {
        if held.borrow().is_none() {
            let renderer = gsk::CairoRenderer::new();
            if renderer.realize(None).is_err() {
                return None;
            }
            held.replace(Some(Realized(renderer)));
        }
        held.borrow().as_ref().map(|held| with(held.0.upcast_ref()))
    })
}

/// Call at quit while GDK is still up, or the thread local drops it in the exit handlers.
pub(crate) fn release_renderer() {
    RELEASED.set(true);
    RENDERER.take();
}

/// `None` without a renderer, as after the quit.
pub(crate) fn tab_avatar(room: &RoomObject, scale: i32) -> Option<gdk::Texture> {
    #[expect(clippy::cast_precision_loss)]
    let size = (TAB_ICON * scale.max(1)) as f32;
    let bounds = graphene::Rect::new(0.0, 0.0, size, size);
    // The buddy list rounds a room by 6 px of 32.
    let radius = if room.is_direct() {
        size / 2.0
    } else {
        size * 6.0 / 32.0
    };
    let snapshot = gtk::Snapshot::new();
    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, radius));
    match room.avatar() {
        Some(picture) => draw_cover(&snapshot, &picture, size),
        None => draw_initial(&snapshot, &room.display_name(), size),
    }
    snapshot.pop();
    let node = snapshot.to_node()?;
    with_renderer(|renderer| renderer.render_texture(&node, Some(&bounds)))
}

fn draw_cover(snapshot: &gtk::Snapshot, picture: &gdk::Paintable, size: f32) {
    #[expect(clippy::cast_precision_loss)]
    let (width, height) = (
        picture.intrinsic_width().max(1) as f32,
        picture.intrinsic_height().max(1) as f32,
    );
    let fit = (size / width).max(size / height);
    let (width, height) = (width * fit, height * fit);
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        (size - width) / 2.0,
        (size - height) / 2.0,
    ));
    picture.snapshot(snapshot, f64::from(width), f64::from(height));
    snapshot.restore();
}

fn draw_initial(snapshot: &gtk::Snapshot, name: &str, size: f32) {
    let (ink, top, bottom) = AVATAR_COLORS[color_index(name)];
    snapshot.append_linear_gradient(
        &graphene::Rect::new(0.0, 0.0, size, size),
        &graphene::Point::new(0.0, 0.0),
        &graphene::Point::new(0.0, size),
        &[
            gsk::ColorStop::new(0.0, rgba(top)),
            gsk::ColorStop::new(1.0, rgba(bottom)),
        ],
    );
    let letter = initial(name);
    if letter.is_empty() {
        return;
    }
    let layout = gtk::Label::new(None).create_pango_layout(Some(&letter));
    let mut font = pango::FontDescription::new();
    font.set_weight(pango::Weight::Bold);
    font.set_absolute_size(f64::from(size * 0.55) * f64::from(pango::SCALE));
    layout.set_font_description(Some(&font));
    let (_, extents) = layout.pixel_extents();
    #[expect(clippy::cast_precision_loss)]
    let (width, height) = (extents.width() as f32, extents.height() as f32);
    snapshot.save();
    snapshot.translate(&graphene::Point::new(
        (size - width) / 2.0,
        (size - height) / 2.0,
    ));
    snapshot.append_layout(&layout, &rgba(ink));
    snapshot.restore();
}

fn is_showing_room_avatar(setting: bool, high_contrast: bool) -> bool {
    setting && !high_contrast
}

/// Stores the handlers on `room` in `hold`, and the tab drops them on close.
pub(crate) fn bind_tab_icon(
    page: &adw::TabPage,
    room: &RoomObject,
    owner: &gtk::Widget,
    hold: impl Fn(glib::SignalHandlerId),
) {
    let apply = glib::clone!(
        #[weak]
        page,
        #[weak]
        room,
        #[weak]
        owner,
        move || {
            let high_contrast = adw::StyleManager::default().is_high_contrast();
            let icon =
                is_showing_room_avatar(crate::settings::TAB_ROOM_AVATARS.get(), high_contrast)
                    .then(|| tab_avatar(&room, owner.scale_factor()))
                    .flatten();
            page.set_icon(icon.as_ref());
        }
    );
    apply();
    for property in ["avatar", "display-name", "is-direct"] {
        let apply = apply.clone();
        hold(room.connect_notify_local(Some(property), move |_, _| apply()));
    }
    let apply_scale = apply.clone();
    owner.connect_scale_factor_notify(move |_| apply_scale());
    let apply_contrast = apply.clone();
    let style = adw::StyleManager::default();
    let contrast = style.connect_high_contrast_notify(move |_| apply_contrast());
    crate::support::widgets::on_destroy(owner, move || style.disconnect(contrast));
    crate::support::widgets::settings_listener_for(
        owner,
        "tab-room-pictures",
        crate::settings::TAB_ROOM_AVATARS_KEYS,
        move |_| apply(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn quit_releases_renderer() {
        skip_without_gtk!();
        let renderer = with_renderer(Clone::clone).expect("a renderer");
        assert!(renderer.is_realized());
        release_renderer();
        assert!(!renderer.is_realized());
        assert!(RENDERER.with(|held| held.borrow().is_none()));
        assert!(with_renderer(|_| ()).is_none());
        assert!(RENDERER.with(|held| held.borrow().is_none()));
    }

    #[test]
    fn initials_color_matches_adw_avatar() {
        for name in ["Study Group", "a", "Ünïcødé", "", "#breve:mozilla.org"] {
            let text = std::ffi::CString::new(name).unwrap();
            // SAFETY: a valid C string, which `g_str_hash` reads to its end.
            let glib_hash = unsafe { glib::ffi::g_str_hash(text.as_ptr().cast()) };
            assert_eq!(
                color_index(name),
                glib_hash as usize % AVATAR_COLORS.len(),
                "{name}"
            );
        }
    }

    #[test]
    fn high_contrast_drops_room_avatar() {
        assert!(is_showing_room_avatar(true, false));
        assert!(!is_showing_room_avatar(true, true));
        assert!(!is_showing_room_avatar(false, false));
        assert!(!is_showing_room_avatar(false, true));
    }

    #[test]
    fn initial_letter_or_digit() {
        assert_eq!(initial("study group"), "S");
        assert_eq!(initial("#breve"), "B");
        assert_eq!(initial("  42 things"), "4");
        assert_eq!(initial("ßeta"), "SS");
        assert_eq!(initial("!!!"), "");
    }

    #[test]
    fn room_without_avatar_gets_initials() {
        skip_without_gtk!();
        let room = glib::Object::new::<RoomObject>();
        room.set_display_name("Study Group");
        for scale in [1, 2] {
            let texture = tab_avatar(&room, scale).expect("a texture");
            assert_eq!(texture.width(), TAB_ICON * scale);
            assert_eq!(texture.height(), TAB_ICON * scale);
        }
    }

    #[test]
    fn room_picture_draws_into_icon() {
        skip_without_gtk!();
        let room = glib::Object::new::<RoomObject>();
        room.set_display_name("Study Group");
        let blank = tab_avatar(&room, 1).expect("a texture");
        let red = gdk::MemoryTexture::new(
            4,
            4,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(
                std::iter::repeat_n([255u8, 0, 0, 255], 16)
                    .flatten()
                    .collect::<Vec<_>>(),
            ),
            16,
        );
        room.set_avatar(Some(red.upcast::<gdk::Paintable>()));
        let texture = tab_avatar(&room, 1).expect("a texture");
        let pixels = |texture: &gdk::Texture| {
            let mut bytes = vec![0u8; 16 * 16 * 4];
            texture.download(&mut bytes, 16 * 4);
            bytes
        };
        assert_ne!(pixels(&texture), pixels(&blank));
        // The center pixel is the red of the image (BGRA in a download).
        let center = (8 * 16 + 8) * 4;
        assert_eq!(&pixels(&texture)[center..center + 4], &[0, 0, 255, 255]);
    }
}
