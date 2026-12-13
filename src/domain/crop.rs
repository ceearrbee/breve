pub(crate) const MIN_SIDE: u32 = 16;

/// Only still images that gdk-pixbuf reads qualify. A crop would drop an animation's frames.
pub(crate) fn can_crop(mime: &str) -> bool {
    matches!(
        mime,
        "image/png"
            | "image/jpeg"
            | "image/jpg"
            | "image/pjpeg"
            | "image/bmp"
            | "image/tiff"
            | "image/x-icon"
            | "image/avif"
            | "image/heif"
            | "image/heic"
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aspect {
    Free,
    /// Width equals height, for user and room avatars.
    Square,
    Original,
}

impl Aspect {
    // Width over height for a `width` by `height` picture; `None` for [`Aspect::Free`].
    fn ratio(self, width: u32, height: u32) -> Option<f64> {
        match self {
            Self::Free => None,
            Self::Square => Some(1.0),
            Self::Original => Some(f64::from(width.max(1)) / f64::from(height.max(1))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CropRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl CropRect {
    pub(crate) fn whole(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            w: width.max(1),
            h: height.max(1),
        }
    }

    pub(crate) fn is_whole(self, width: u32, height: u32) -> bool {
        self == Self::whole(width, height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grip {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Body,
}

impl Grip {
    fn moves_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::Left | Self::BottomLeft)
    }
    fn moves_right(self) -> bool {
        matches!(self, Self::TopRight | Self::Right | Self::BottomRight)
    }
    fn moves_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::Top | Self::TopRight)
    }
    fn moves_bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::Bottom | Self::BottomRight)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crop {
    pub width: u32,
    pub height: u32,
    pub aspect: Aspect,
    pub rect: CropRect,
}

impl Crop {
    pub(crate) fn new(width: u32, height: u32, aspect: Aspect) -> Self {
        let mut crop = Self {
            width: width.max(1),
            height: height.max(1),
            aspect,
            rect: CropRect::whole(width, height),
        };
        crop.set_aspect(aspect);
        crop
    }

    // The smallest allowed side, [`MIN_SIDE`] or the picture's short side if that's smaller. Both
    // sides use one value, which keeps a square square at its smallest.
    fn min_side(&self) -> (u32, u32) {
        let side = MIN_SIDE.min(self.width).min(self.height);
        (side, side)
    }

    /// Resizes the rect to the largest rect of the new shape that fits in the current one, around
    /// the same center.
    pub(crate) fn set_aspect(&mut self, aspect: Aspect) {
        self.aspect = aspect;
        let Some(ratio) = aspect.ratio(self.width, self.height) else {
            return;
        };
        let rect = self.rect;
        let (w, h) = fit(rect.w, rect.h, ratio);
        let cx = f64::from(rect.x) + f64::from(rect.w) / 2.0;
        let cy = f64::from(rect.y) + f64::from(rect.h) / 2.0;
        self.rect = self.clamped(CropRect {
            x: to_px(cx - f64::from(w) / 2.0),
            y: to_px(cy - f64::from(h) / 2.0),
            w,
            h,
        });
    }

    pub(crate) fn reset(&mut self) {
        self.rect = CropRect::whole(self.width, self.height);
        self.set_aspect(self.aspect);
    }

    fn clamped(&self, rect: CropRect) -> CropRect {
        let (min_w, min_h) = self.min_side();
        let w = rect.w.clamp(min_w, self.width);
        let h = rect.h.clamp(min_h, self.height);
        CropRect {
            x: rect.x.min(self.width - w),
            y: rect.y.min(self.height - h),
            w,
            h,
        }
    }

    /// `start` is the rect when the drag began; `dx` and `dy` are in image pixels.
    pub(crate) fn drag(&mut self, grip: Grip, start: CropRect, dx: f64, dy: f64) {
        if grip == Grip::Body {
            let x = (f64::from(start.x) + dx).clamp(0.0, f64::from(self.width - start.w));
            let y = (f64::from(start.y) + dy).clamp(0.0, f64::from(self.height - start.h));
            self.rect = CropRect {
                x: to_px(x),
                y: to_px(y),
                ..start
            };
            return;
        }
        let (min_w, min_h) = self.min_side();
        let (min_w, min_h) = (f64::from(min_w), f64::from(min_h));
        let mut left = f64::from(start.x);
        let mut top = f64::from(start.y);
        let mut right = left + f64::from(start.w);
        let mut bottom = top + f64::from(start.h);
        if grip.moves_left() {
            left = (left + dx).clamp(0.0, right - min_w);
        }
        if grip.moves_right() {
            right = (right + dx).clamp(left + min_w, f64::from(self.width));
        }
        if grip.moves_top() {
            top = (top + dy).clamp(0.0, bottom - min_h);
        }
        if grip.moves_bottom() {
            bottom = (bottom + dy).clamp(top + min_h, f64::from(self.height));
        }
        if let Some(ratio) = self.aspect.ratio(self.width, self.height) {
            (left, top, right, bottom) = self.keep_ratio(grip, ratio, (left, top, right, bottom));
        }
        self.rect = self.clamped(CropRect {
            x: to_px(left),
            y: to_px(top),
            w: to_px(right - left),
            h: to_px(bottom - top),
        });
    }

    // The edges of a rect with aspect `ratio`, anchored at the corner or edge opposite
    // `grip` and kept inside the picture.
    fn keep_ratio(
        &self,
        grip: Grip,
        ratio: f64,
        (left, top, right, bottom): (f64, f64, f64, f64),
    ) -> (f64, f64, f64, f64) {
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let horizontal = grip.moves_left() || grip.moves_right();
        let vertical = grip.moves_top() || grip.moves_bottom();
        let (mut w, mut h) = (right - left, bottom - top);
        // An edge drag sets one side, and a corner keeps the side that fits.
        let set_width = (vertical && !horizontal) || (horizontal == vertical && w / h > ratio);
        if set_width {
            w = h * ratio;
        } else {
            h = w / ratio;
        }
        // Space toward the moved side, measured from the anchored side. An edge drag on the
        // other axis leaves this one free.
        let (free_w, free_h) = (vertical && !horizontal, horizontal && !vertical);
        let room_w = room(left, right, width, grip.moves_left(), free_w);
        let room_h = room(top, bottom, height, grip.moves_top(), free_h);
        if w > room_w {
            w = room_w;
            h = w / ratio;
        }
        if h > room_h {
            h = room_h;
            w = h * ratio;
        }
        let moves_x = (grip.moves_left(), grip.moves_right());
        let moves_y = (grip.moves_top(), grip.moves_bottom());
        let (left, right) = axis(left, right, w, moves_x, width);
        let (top, bottom) = axis(top, bottom, h, moves_y, height);
        (left, top, right, bottom)
    }

    /// An arrow key moves the rect by one step. With `resize` it moves the bottom-right
    /// corner instead.
    pub(crate) fn nudge(&mut self, dx: i32, dy: i32, resize: bool) {
        let start = self.rect;
        let grip = if resize {
            Grip::BottomRight
        } else {
            Grip::Body
        };
        self.drag(grip, start, f64::from(dx), f64::from(dy));
    }
}

fn room(lo: f64, hi: f64, extent: f64, moves_lo: bool, free: bool) -> f64 {
    if free {
        extent
    } else if moves_lo {
        hi
    } else {
        extent - lo
    }
}

// Anchored opposite the moved side, or centered on the old span when neither side moves.
fn axis(lo: f64, hi: f64, len: f64, (moves_lo, moves_hi): (bool, bool), extent: f64) -> (f64, f64) {
    if moves_lo {
        (hi - len, hi)
    } else if moves_hi {
        (lo, lo + len)
    } else {
        let start = (f64::midpoint(lo, hi) - len / 2.0).clamp(0.0, extent - len);
        (start, start + len)
    }
}

fn fit(max_w: u32, max_h: u32, ratio: f64) -> (u32, u32) {
    let (wide, tall) = (f64::from(max_w), f64::from(max_h));
    if wide / tall > ratio {
        (to_px(tall * ratio).max(1), max_h)
    } else {
        (max_w, to_px(wide / ratio).max(1))
    }
}

fn to_px(value: f64) -> u32 {
    // An image pixel value always fits in a u32.
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pixel = value.round().max(0.0) as u32;
    pixel
}

/// Fits an image of `width` by `height` in a view of `view_w` by `view_h`, scaled and centered.
/// Maps between view points and image pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

impl Fit {
    /// A view of no size gets the smallest positive scale, so `to_image_distance` never divides
    /// by zero.
    pub(crate) fn new(width: u32, height: u32, view_w: f64, view_h: f64) -> Self {
        let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
        let scale = (view_w / width).min(view_h / height).max(f64::MIN_POSITIVE);
        Self {
            scale,
            offset_x: (view_w - width * scale) / 2.0,
            offset_y: (view_h - height * scale) / 2.0,
        }
    }

    pub(crate) fn to_view(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.offset_x + x * self.scale,
            self.offset_y + y * self.scale,
        )
    }

    pub(crate) fn to_image_distance(self, d: f64) -> f64 {
        d / self.scale
    }

    /// The grip of `rect` at view point `px`, `py`, where each corner and edge grabs within
    /// `reach` view points. `None` outside the rect.
    pub(crate) fn grip_at(self, rect: CropRect, px: f64, py: f64, reach: f64) -> Option<Grip> {
        let (left, top) = self.to_view(f64::from(rect.x), f64::from(rect.y));
        let (right, bottom) = self.to_view(f64::from(rect.x + rect.w), f64::from(rect.y + rect.h));
        // A small frame shrinks the reach to keep its inside grabbable.
        let reach = reach.min((right - left) / 4.0).min((bottom - top) / 4.0);
        if px < left - reach || px > right + reach || py < top - reach || py > bottom + reach {
            return None;
        }
        let near_left = (px - left).abs() <= reach;
        let near_right = (px - right).abs() <= reach;
        let near_top = (py - top).abs() <= reach;
        let near_bottom = (py - bottom).abs() <= reach;
        Some(match (near_left, near_right, near_top, near_bottom) {
            (true, _, true, _) => Grip::TopLeft,
            (_, true, true, _) => Grip::TopRight,
            (true, _, _, true) => Grip::BottomLeft,
            (_, true, _, true) => Grip::BottomRight,
            (true, _, _, _) => Grip::Left,
            (_, true, _, _) => Grip::Right,
            (_, _, true, _) => Grip::Top,
            (_, _, _, true) => Grip::Bottom,
            _ if px > left && px < right && py > top && py < bottom => Grip::Body,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u32, y: u32, w: u32, h: u32) -> CropRect {
        CropRect { x, y, w, h }
    }

    #[test]
    fn only_still_pictures_crop() {
        assert!(can_crop("image/png"));
        assert!(can_crop("image/jpeg"));
        assert!(!can_crop("image/gif"), "animation loses frames");
        assert!(!can_crop("image/webp"), "a WebP can move");
        assert!(!can_crop("image/apng"));
        assert!(!can_crop("image/svg+xml"));
        assert!(!can_crop("video/mp4"));
    }

    #[test]
    fn free_crop_is_whole_picture() {
        let crop = Crop::new(800, 600, Aspect::Free);
        assert_eq!(crop.rect, rect(0, 0, 800, 600));
        assert!(crop.rect.is_whole(800, 600));
    }

    #[test]
    fn square_crop_is_largest_centered() {
        assert_eq!(
            Crop::new(800, 600, Aspect::Square).rect,
            rect(100, 0, 600, 600)
        );
        assert_eq!(
            Crop::new(300, 900, Aspect::Square).rect,
            rect(0, 300, 300, 300)
        );
    }

    #[test]
    fn original_aspect_selects_whole_picture() {
        assert!(Crop::new(800, 600, Aspect::Original)
            .rect
            .is_whole(800, 600));
    }

    #[test]
    fn corner_drag_stops_at_edge() {
        let mut crop = Crop::new(800, 600, Aspect::Free);
        let start = crop.rect;
        crop.drag(Grip::TopLeft, start, -50.0, -50.0);
        assert_eq!(crop.rect, rect(0, 0, 800, 600));
        crop.drag(Grip::BottomRight, start, -300.0, -200.0);
        assert_eq!(crop.rect, rect(0, 0, 500, 400));
    }

    #[test]
    fn drag_never_shrinks_below_minimum() {
        let mut crop = Crop::new(800, 600, Aspect::Free);
        let start = crop.rect;
        crop.drag(Grip::Right, start, -10_000.0, 0.0);
        assert_eq!(crop.rect.w, MIN_SIDE);
        crop.drag(Grip::Left, start, 10_000.0, 0.0);
        assert_eq!(crop.rect, rect(800 - MIN_SIDE, 0, MIN_SIDE, 600));
    }

    #[test]
    fn body_drag_clamped_to_image() {
        let mut crop = Crop::new(800, 600, Aspect::Free);
        crop.rect = rect(100, 100, 200, 100);
        let start = crop.rect;
        crop.drag(Grip::Body, start, 1000.0, -1000.0);
        assert_eq!(crop.rect, rect(600, 0, 200, 100));
    }

    #[test]
    fn square_drags_give_equal_sides() {
        let mut crop = Crop::new(800, 600, Aspect::Square);
        for (grip, dx, dy) in [
            (Grip::BottomRight, -123.0, -40.0),
            (Grip::Left, 77.0, 0.0),
            (Grip::Top, 0.0, 250.0),
            (Grip::TopLeft, -900.0, -900.0),
            (Grip::Right, 900.0, 0.0),
        ] {
            let start = crop.rect;
            crop.drag(grip, start, dx, dy);
            let r = crop.rect;
            assert!(r.w.abs_diff(r.h) <= 1, "{grip:?}: {r:?}");
            assert!(r.x + r.w <= 800 && r.y + r.h <= 600, "{grip:?}: {r:?}");
        }
    }

    #[test]
    fn room_follows_moved_side() {
        let rooms = [
            room(10.0, 90.0, 100.0, true, false),
            room(30.0, 90.0, 100.0, false, false),
            room(30.0, 90.0, 100.0, true, true),
        ];
        for (got, want) in rooms.into_iter().zip([90.0, 70.0, 100.0]) {
            assert!((got - want).abs() < 1e-9, "{got} != {want}");
        }
    }

    #[test]
    fn axis_anchors_or_centers() {
        assert_eq!(axis(10.0, 50.0, 20.0, (true, false), 100.0), (30.0, 50.0));
        assert_eq!(axis(10.0, 50.0, 20.0, (false, true), 100.0), (10.0, 30.0));
        assert_eq!(axis(10.0, 50.0, 20.0, (false, false), 100.0), (20.0, 40.0));
        assert_eq!(axis(0.0, 20.0, 40.0, (false, false), 100.0), (0.0, 40.0));
    }

    #[test]
    fn tiny_picture_can_crop_itself() {
        let mut crop = Crop::new(1, 1, Aspect::Free);
        assert_eq!(crop.rect, rect(0, 0, 1, 1));
        let start = crop.rect;
        crop.drag(Grip::BottomRight, start, 50.0, 50.0);
        crop.drag(Grip::TopLeft, start, -50.0, 5.0);
        crop.nudge(1, 1, false);
        assert_eq!(crop.rect, rect(0, 0, 1, 1));
        let square = Crop::new(5, 40, Aspect::Square);
        assert_eq!(square.rect, rect(0, 18, 5, 5));
    }

    #[test]
    fn zero_image_counts_one_pixel() {
        let crop = Crop::new(0, 0, Aspect::Original);
        assert_eq!(crop.rect, rect(0, 0, 1, 1));
    }

    #[test]
    fn arrow_keys_move_and_resize() {
        let mut crop = Crop::new(800, 600, Aspect::Free);
        crop.rect = rect(10, 10, 100, 100);
        crop.nudge(5, -3, false);
        assert_eq!(crop.rect, rect(15, 7, 100, 100));
        crop.nudge(-20, 10, true);
        assert_eq!(crop.rect, rect(15, 7, 80, 110));
    }

    #[test]
    fn reset_whole_picture_in_aspect() {
        let mut crop = Crop::new(800, 600, Aspect::Square);
        crop.rect = rect(0, 0, 40, 40);
        crop.reset();
        assert_eq!(crop.rect, rect(100, 0, 600, 600));
    }

    #[test]
    fn fit_centers_maps_both_ways() {
        let fit = Fit::new(800, 600, 400.0, 400.0);
        assert!((fit.scale - 0.5).abs() < 1e-9);
        assert!((fit.offset_y - 50.0).abs() < 1e-9);
        assert_eq!(fit.to_view(800.0, 600.0), (400.0, 350.0));
        assert!((fit.to_image_distance(10.0) - 20.0).abs() < 1e-9);
        let empty = Fit::new(10, 10, 0.0, 0.0);
        assert!(empty.scale > 0.0, "view of no size");
    }

    #[test]
    fn grip_at_pointer_position() {
        let fit = Fit::new(100, 100, 100.0, 100.0);
        let r = rect(20, 20, 60, 60);
        assert_eq!(fit.grip_at(r, 20.0, 20.0, 6.0), Some(Grip::TopLeft));
        assert_eq!(fit.grip_at(r, 81.0, 79.0, 6.0), Some(Grip::BottomRight));
        assert_eq!(fit.grip_at(r, 50.0, 22.0, 6.0), Some(Grip::Top));
        assert_eq!(fit.grip_at(r, 50.0, 50.0, 6.0), Some(Grip::Body));
        assert_eq!(fit.grip_at(r, 5.0, 50.0, 6.0), None);
    }

    #[test]
    fn small_frame_edge_grips_reachable() {
        let fit = Fit::new(100, 100, 100.0, 100.0);
        let r = rect(40, 40, 20, 20);
        assert_eq!(fit.grip_at(r, 50.0, 50.0, 14.0), Some(Grip::Body));
        assert_eq!(fit.grip_at(r, 59.0, 50.0, 14.0), Some(Grip::Right));
        assert_eq!(fit.grip_at(r, 41.0, 50.0, 14.0), Some(Grip::Left));
        assert_eq!(fit.grip_at(r, 59.0, 59.0, 14.0), Some(Grip::BottomRight));
    }

    #[test]
    fn whole_check_rejects_smaller_rect() {
        assert!(!rect(0, 0, 799, 600).is_whole(800, 600));
        assert!(!rect(1, 0, 800, 600).is_whole(800, 600));
        assert!(!Crop::new(800, 600, Aspect::Square).rect.is_whole(800, 600));
    }

    #[test]
    fn free_drags_move_grabbed_edges() {
        let mut crop = Crop::new(800, 600, Aspect::Free);
        let start = rect(100, 100, 200, 200);
        for (grip, dx, dy, want) in [
            (Grip::Top, 0.0, 50.0, rect(100, 150, 200, 150)),
            (Grip::Top, 0.0, 10_000.0, rect(100, 284, 200, 16)),
            (Grip::Bottom, 0.0, -10_000.0, rect(100, 100, 200, 16)),
            (Grip::Left, 10_000.0, 0.0, rect(284, 100, 16, 200)),
            (Grip::Right, -10_000.0, 0.0, rect(100, 100, 16, 200)),
            (Grip::TopLeft, -50.0, -50.0, rect(50, 50, 250, 250)),
            (Grip::TopRight, 50.0, -50.0, rect(100, 50, 250, 250)),
            (Grip::BottomLeft, -50.0, 50.0, rect(50, 100, 250, 250)),
            (Grip::BottomRight, 50.0, 50.0, rect(100, 100, 250, 250)),
        ] {
            crop.drag(grip, start, dx, dy);
            assert_eq!(crop.rect, want, "{grip:?}");
        }
    }

    #[test]
    fn half_pixel_drag_rounds_into_bounds() {
        let mut crop = Crop::new(800, 600, Aspect::Free);
        let start = crop.rect;
        // x rounds up to 1 and the width rounds up to 800. The clamp then moves x back to 0.
        crop.drag(Grip::Left, start, 0.5, 0.0);
        assert_eq!(crop.rect, rect(0, 0, 800, 600));
        crop.drag(Grip::Top, start, 0.0, 0.5);
        assert_eq!(crop.rect, rect(0, 0, 800, 600));
    }

    #[test]
    fn square_edge_drag_resizes_side() {
        let mut crop = Crop::new(800, 600, Aspect::Square);
        let start = rect(100, 100, 200, 200);
        for (grip, dx, dy, want) in [
            (Grip::Right, 100.0, 0.0, rect(100, 50, 300, 300)),
            (Grip::Bottom, 0.0, 100.0, rect(50, 100, 300, 300)),
            (Grip::Left, -50.0, 0.0, rect(50, 75, 250, 250)),
            (Grip::Top, 0.0, -50.0, rect(75, 50, 250, 250)),
            (Grip::Right, -10_000.0, 0.0, rect(100, 192, 16, 16)),
            (Grip::Bottom, 0.0, -10_000.0, rect(192, 100, 16, 16)),
            (Grip::Right, 10_000.0, 0.0, rect(100, 0, 600, 600)),
        ] {
            crop.drag(grip, start, dx, dy);
            assert_eq!(crop.rect, want, "{grip:?}");
        }
    }

    #[test]
    fn square_corner_keeps_smaller_side() {
        let mut crop = Crop::new(800, 600, Aspect::Square);
        let start = rect(100, 100, 200, 200);
        for (grip, dx, dy, want) in [
            (Grip::BottomRight, 100.0, 150.0, rect(100, 100, 300, 300)),
            (Grip::BottomRight, 150.0, 100.0, rect(100, 100, 300, 300)),
            (Grip::TopLeft, -60.0, -20.0, rect(80, 80, 220, 220)),
            (Grip::TopRight, 60.0, -20.0, rect(100, 80, 220, 220)),
            (Grip::BottomLeft, -20.0, 60.0, rect(80, 100, 220, 220)),
        ] {
            crop.drag(grip, start, dx, dy);
            assert_eq!(crop.rect, want, "{grip:?}");
        }
    }

    #[test]
    fn border_edge_drag_shifts_square() {
        let mut crop = Crop::new(800, 600, Aspect::Square);
        crop.drag(Grip::Bottom, rect(500, 100, 200, 200), 0.0, 300.0);
        assert_eq!(crop.rect, rect(300, 100, 500, 500));
        crop.drag(Grip::Right, rect(100, 400, 100, 100), 200.0, 0.0);
        assert_eq!(crop.rect, rect(100, 300, 300, 300));
    }

    #[test]
    fn ratio_beyond_room_shrinks_side() {
        let tall = Crop::new(300, 900, Aspect::Free);
        assert_eq!(
            tall.keep_ratio(Grip::Bottom, 2.0, (0.0, 300.0, 200.0, 800.0)),
            (0.0, 300.0, 300.0, 450.0)
        );
        let wide = Crop::new(800, 600, Aspect::Free);
        assert_eq!(
            wide.keep_ratio(Grip::Right, 0.25, (100.0, 100.0, 400.0, 300.0)),
            (100.0, 0.0, 250.0, 600.0)
        );
    }

    #[test]
    fn axis_clamped_to_extent() {
        assert_eq!(
            axis(80.0, 100.0, 40.0, (false, false), 100.0),
            (60.0, 100.0)
        );
    }

    #[test]
    fn original_aspect_refits_odd_rect() {
        let mut crop = Crop::new(800, 600, Aspect::Free);
        crop.rect = rect(0, 0, 800, 300);
        crop.set_aspect(Aspect::Original);
        assert_eq!(crop.rect, rect(200, 0, 400, 300));
        crop.rect = rect(0, 0, 400, 600);
        crop.set_aspect(Aspect::Original);
        assert_eq!(crop.rect, rect(0, 150, 400, 300));
    }

    #[test]
    fn grip_at_reach_limits() {
        let fit = Fit::new(100, 100, 100.0, 100.0);
        let r = rect(20, 20, 60, 60);
        for (px, py, want) in [
            (14.0, 50.0, Some(Grip::Left)),
            (86.0, 50.0, Some(Grip::Right)),
            (50.0, 14.0, Some(Grip::Top)),
            (50.0, 86.0, Some(Grip::Bottom)),
            (80.0, 20.0, Some(Grip::TopRight)),
            (20.0, 80.0, Some(Grip::BottomLeft)),
            (50.0, 80.0, Some(Grip::Bottom)),
            (13.9, 50.0, None),
            (86.1, 50.0, None),
            (50.0, 13.9, None),
            (50.0, 86.1, None),
            // Far on one axis, within reach on the other.
            (5.0, 20.0, None),
            (95.0, 20.0, None),
            (20.0, 5.0, None),
            (20.0, 95.0, None),
        ] {
            assert_eq!(fit.grip_at(r, px, py, 6.0), want, "{px}, {py}");
        }
    }

    #[test]
    fn narrow_frame_reach_short_side() {
        let fit = Fit::new(100, 100, 100.0, 100.0);
        // Tall and wide frames, 20 px on the short side. The center stays a body grab.
        assert_eq!(
            fit.grip_at(rect(40, 20, 20, 60), 50.0, 50.0, 14.0),
            Some(Grip::Body)
        );
        assert_eq!(
            fit.grip_at(rect(20, 40, 60, 20), 50.0, 50.0, 14.0),
            Some(Grip::Body)
        );
    }

    // NaN fails every reach check. Only the final guard answers.
    #[test]
    fn nan_pointer_gives_no_grip() {
        let fit = Fit::new(100, 100, 100.0, 100.0);
        let r = rect(20, 20, 60, 60);
        assert_eq!(fit.grip_at(r, f64::NAN, 50.0, 6.0), None);
        assert_eq!(fit.grip_at(r, 50.0, f64::NAN, 6.0), None);
    }
}
