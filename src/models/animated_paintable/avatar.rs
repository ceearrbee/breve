//! Implements the avatar mode of `AnimatedPaintable`. The paintable is already a square crop and
//! `adw::Avatar` draws it as is. It can also hold the first frame.

use gtk::gdk;
use gtk::graphene;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::AnimatedPaintable;

// Centered rectangle that covers a `width` x `height` box, as `[x, y, width, height]`.
fn cover_rect(frame_width: f64, frame_height: f64, width: f64, height: f64) -> [f64; 4] {
    if frame_width <= 0.0 || frame_height <= 0.0 {
        return [0.0, 0.0, width, height];
    }
    let scale = (width / frame_width).max(height / frame_height);
    let (drawn_width, drawn_height) = (frame_width * scale, frame_height * scale);
    [
        (width - drawn_width) / 2.0,
        (height - drawn_height) / 2.0,
        drawn_width,
        drawn_height,
    ]
}

pub(super) fn snapshot_cover(
    frame: &gdk::Texture,
    snapshot: &gdk::Snapshot,
    width: f64,
    height: f64,
) {
    let Some(snapshot) = snapshot.downcast_ref::<gtk::Snapshot>() else {
        frame.snapshot(snapshot, width, height);
        return;
    };
    let [x, y, drawn_width, drawn_height] = cover_rect(
        f64::from(frame.width()),
        f64::from(frame.height()),
        width,
        height,
    );
    #[expect(clippy::cast_possible_truncation)]
    let (width, height, x, y) = (width as f32, height as f32, x as f32, y as f32);
    snapshot.push_clip(&graphene::Rect::new(0.0, 0.0, width, height));
    snapshot.save();
    snapshot.translate(&graphene::Point::new(x, y));
    frame.snapshot(snapshot, drawn_width, drawn_height);
    snapshot.restore();
    snapshot.pop();
}

impl AnimatedPaintable {
    /// Square avatar paintable; `playing` false holds the first frame.
    pub(crate) fn new_avatar(
        animation: &gdk_pixbuf::PixbufAnimation,
        source: &glib::Bytes,
        playing: bool,
    ) -> Self {
        let obj = Self::build(animation, source, playing);
        obj.imp().square.set(true);
        let first = obj.imp().frame.borrow().clone();
        obj.imp().first.replace(first);
        obj
    }

    /// Called on a live change of the motion setting.
    pub(crate) fn set_motion(&self, play: bool) {
        self.set_playing(play);
        if play {
            return;
        }
        let Some(first) = self.imp().first.borrow().clone() else {
            return;
        };
        if self.imp().frame.borrow().as_ref() != Some(&first) {
            self.imp().frame.replace(Some(first));
            self.invalidate_contents();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::models::animated_paintable::tests::{animation, GIF};

    fn near(got: [f64; 4], want: [f64; 4]) -> bool {
        got.iter()
            .zip(want)
            .all(|(got, want)| (got - want).abs() < 1e-6)
    }

    #[test]
    fn square_frame_fills_square_box() {
        assert!(near(
            cover_rect(64.0, 64.0, 32.0, 32.0),
            [0.0, 0.0, 32.0, 32.0]
        ));
    }

    #[test]
    fn wide_frame_centers_crops_sides() {
        assert!(near(
            cover_rect(200.0, 100.0, 50.0, 50.0),
            [-25.0, 0.0, 100.0, 50.0]
        ));
    }

    #[test]
    fn tall_frame_crops_top_bottom() {
        assert!(near(
            cover_rect(100.0, 300.0, 30.0, 30.0),
            [0.0, -30.0, 30.0, 90.0]
        ));
    }

    #[test]
    fn empty_frame_takes_box() {
        assert!(near(
            cover_rect(0.0, 10.0, 24.0, 24.0),
            [0.0, 0.0, 24.0, 24.0]
        ));
    }

    fn wait_until_parked(paintable: &AnimatedPaintable) {
        for _ in 0..20 {
            crate::test_support::pump();
            if !paintable.imp().ticking.get() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn avatar_square_with_first_frame() {
        skip_without_gtk!();
        let paintable =
            AnimatedPaintable::new_avatar(&animation(), &glib::Bytes::from_static(GIF), true);
        assert_eq!(paintable.intrinsic_width(), paintable.intrinsic_height());
        assert!(paintable.imp().first.borrow().is_some());
        assert!(paintable.imp().ticking.get(), "a playing avatar moves");
    }

    #[test]
    fn still_avatar_schedules_no_frame() {
        skip_without_gtk!();
        let paintable =
            AnimatedPaintable::new_avatar(&animation(), &glib::Bytes::from_static(GIF), false);
        assert!(!paintable.is_playing());
        assert!(!paintable.imp().ticking.get());
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, 24.0, 24.0);
        assert!(!paintable.imp().ticking.get(), "repaint does not tick");
    }

    #[test]
    fn motion_off_draws_first_frame() {
        skip_without_gtk!();
        let paintable =
            AnimatedPaintable::new_avatar(&animation(), &glib::Bytes::from_static(GIF), true);
        let first = paintable.imp().first.borrow().clone();
        // Simulate `advance` showing another frame.
        let other = gdk::MemoryTexture::new(
            2,
            2,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_static(&[0; 16]),
            8,
        );
        paintable.imp().frame.replace(Some(other.upcast()));

        paintable.set_motion(false);
        assert_eq!(
            *paintable.imp().frame.borrow(),
            first,
            "the first frame shows"
        );
        wait_until_parked(&paintable);
        assert!(!paintable.imp().ticking.get(), "holding stops the timer");

        paintable.set_motion(true);
        assert!(paintable.is_playing());
        assert!(paintable.imp().ticking.get(), "starting schedules a frame");
    }
}
