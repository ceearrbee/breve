use super::*;

/// A 2x2 GIF with two frames of 30 ms.
pub(super) const GIF: &[u8] = &[
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x21, 0xff, 0x0b, 0x4e, 0x45, 0x54, 0x53,
    0x43, 0x41, 0x50, 0x45, 0x32, 0x2e, 0x30, 0x03, 0x01, 0x00, 0x00, 0x00, 0x21, 0xf9, 0x04, 0x00,
    0x03, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x00, 0x08, 0x06,
    0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0x00, 0x21, 0xf9, 0x04, 0x01, 0x03, 0x00, 0x01, 0x00, 0x2c,
    0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x02, 0x00, 0x81, 0x00, 0x00, 0xff, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x06, 0x00, 0x01, 0x08, 0x04, 0x10, 0x10, 0x00, 0x3b,
];

pub(super) fn animation() -> gdk_pixbuf::PixbufAnimation {
    let stream = gtk::gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(GIF));
    gdk_pixbuf::PixbufAnimation::from_stream(&stream, gtk::gio::Cancellable::NONE)
        .expect("the fixture is a valid animated GIF")
}

#[test]
fn parks_while_nothing_draws_it() {
    skip_without_gtk!();
    let animation = animation();
    assert!(!animation.is_static_image(), "fixture must be animated");
    let paintable = AnimatedPaintable::new(&animation, &glib::Bytes::from_static(GIF));
    assert!(paintable.is_ticking(), "starts playing");

    for _ in 0..20 {
        crate::test_support::pump();
        if !paintable.is_ticking() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!paintable.is_ticking(), "undrawn animation not ticking");

    assert!(paintable.is_playing(), "park keeps playing");

    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, 2.0, 2.0);
    assert!(paintable.is_ticking(), "a drawn animation resumes");
}

#[test]
fn new_paused_never_schedules_frame() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    assert!(!paintable.is_playing());
    assert!(!paintable.is_ticking(), "paused, no frame");
    assert!(paintable.imp().frame.borrow().is_some());
}

#[test]
fn paused_draw_starts_nothing() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, 2.0, 2.0);
    assert!(!paintable.is_ticking(), "a repaint restarted a paused GIF");
    assert!(!paintable.is_playing());
}

#[test]
fn playing_true_starts_paused() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    paintable.set_playing(true);
    assert!(paintable.is_playing());
    assert!(paintable.is_ticking(), "resume schedules frame");
}

#[test]
fn toggling_never_schedules_frame_twice() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    for _ in 0..3 {
        paintable.set_playing(true);
        assert!(paintable.is_ticking(), "resume schedules frame");
        paintable.set_playing(true);
        assert!(paintable.is_ticking());

        paintable.set_playing(false);
        assert!(!paintable.is_playing());
        // The pending timeout fires once and bails rather than advance.
        for _ in 0..20 {
            crate::test_support::pump();
            if !paintable.is_ticking() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!paintable.is_ticking(), "stop ends timer");
    }
}

#[test]
fn idle_animation_frees_decoded_frames() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new(&animation(), &glib::Bytes::from_static(GIF));
    for _ in 0..20 {
        crate::test_support::pump();
        if !paintable.is_ticking() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!paintable.is_ticking(), "parked first");
    let long_ago = std::time::Instant::now()
        .checked_sub(RELEASE_AFTER)
        .expect("the machine has been up longer than the release floor");
    paintable.imp().idle_since.set(Some(long_ago));
    paintable.release_check();
    assert!(
        paintable.imp().iter.borrow().is_none(),
        "decoded frames freed"
    );
    assert!(paintable.imp().frame.borrow().is_some(), "the poster stays");
    assert!(paintable.is_playing(), "release keeps playing");
    assert!(
        paintable.imp().source.borrow().is_some(),
        "encoded bytes kept"
    );
}

#[test]
fn failed_refetch_not_per_repaint() {
    skip_without_gtk!();
    let fetches = std::rc::Rc::new(Cell::new(0));
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    paintable.set_refetch({
        let fetches = std::rc::Rc::clone(&fetches);
        move || {
            fetches.set(fetches.get() + 1);
            Box::pin(async { None })
        }
    });
    let long_ago = Instant::now().checked_sub(RELEASE_AFTER).expect("uptime");
    paintable.imp().idle_since.set(Some(long_ago));
    paintable.release_check();
    paintable.set_playing(true);
    assert!(crate::test_support::pump_until(|| !paintable
        .imp()
        .reloading
        .get()));
    assert_eq!(fetches.get(), 1);
    let snapshot = gtk::Snapshot::new();
    for _ in 0..5 {
        paintable.snapshot(&snapshot, 2.0, 2.0);
        crate::test_support::pump();
    }
    assert_eq!(fetches.get(), 1, "one fetch");
}

#[test]
fn release_drops_bytes_then_refetches() {
    skip_without_gtk!();
    let fetches = std::rc::Rc::new(Cell::new(0));
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    paintable.set_refetch({
        let fetches = std::rc::Rc::clone(&fetches);
        move || {
            fetches.set(fetches.get() + 1);
            Box::pin(async { Some(glib::Bytes::from_static(GIF)) })
        }
    });
    let long_ago = std::time::Instant::now()
        .checked_sub(RELEASE_AFTER)
        .expect("the machine has been up longer than the release floor");
    paintable.imp().idle_since.set(Some(long_ago));
    paintable.release_check();
    assert!(paintable.imp().iter.borrow().is_none());
    assert!(
        paintable.imp().source.borrow().is_none(),
        "the bytes go too"
    );

    paintable.set_playing(true);
    assert!(crate::test_support::pump_until(|| paintable
        .imp()
        .iter
        .borrow()
        .is_some()));
    assert_eq!(fetches.get(), 1);
    assert!(paintable.is_ticking());
}

#[test]
fn released_rebuilds_when_drawn() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new(&animation(), &glib::Bytes::from_static(GIF));
    for _ in 0..20 {
        crate::test_support::pump();
        if !paintable.is_ticking() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    paintable.imp().iter.replace(None);
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, 2.0, 2.0);
    assert!(
        crate::test_support::pump_until(|| paintable.imp().iter.borrow().is_some()),
        "frames rebuild from bytes"
    );
    assert!(paintable.is_ticking(), "playback resumes");
}

#[test]
fn released_paused_rebuilds_on_start() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    paintable.imp().iter.replace(None);
    paintable.set_playing(true);
    assert!(crate::test_support::pump_until(|| paintable
        .imp()
        .iter
        .borrow()
        .is_some()));
    assert!(paintable.is_ticking());
}

#[test]
fn rebuilt_frames_get_timer() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new_paused(&animation(), &glib::Bytes::from_static(GIF));
    paintable.imp().iter.replace(None);
    // The timer already ran and found no frames.
    paintable.imp().release_pending.set(false);
    paintable.reload();
    assert!(crate::test_support::pump_until(|| paintable
        .imp()
        .iter
        .borrow()
        .is_some()));
    assert!(!paintable.is_ticking());
    assert!(paintable.imp().release_pending.get(), "the frames can go");
}

#[test]
fn set_playing_false_stops_animation() {
    skip_without_gtk!();
    let paintable = AnimatedPaintable::new(&animation(), &glib::Bytes::from_static(GIF));
    assert!(paintable.is_ticking());

    paintable.set_playing(false);
    assert!(!paintable.is_playing());
    // The pending timeout fires once and bails rather than advance.
    for _ in 0..20 {
        crate::test_support::pump();
        if !paintable.is_ticking() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!paintable.is_ticking(), "paused, no timer");

    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, 2.0, 2.0);
    assert!(!paintable.is_ticking(), "a repaint restarted a paused GIF");
}

fn canvas_gif(side: u16) -> Vec<u8> {
    let mut bytes = GIF.to_vec();
    bytes[6..8].copy_from_slice(&side.to_le_bytes());
    bytes[8..10].copy_from_slice(&side.to_le_bytes());
    bytes
}

fn huge_gif() -> Vec<u8> {
    canvas_gif(30_000)
}

#[test]
fn canvas_cap_sets_240ms_floor() {
    skip_without_gtk!();
    assert!(crate::models::animatable_size(&canvas_gif(1_224)));
    assert!(!crate::models::animatable_size(&canvas_gif(1_225)));
    let delay = min_frame_delay(1_224, 1_224);
    assert!(delay > Duration::from_millis(239) && delay <= Duration::from_millis(240));
}

#[test]
fn small_canvas_floor_20_ms() {
    assert_eq!(min_frame_delay(2, 2), MIN_FRAME_DELAY);
    assert_eq!(min_frame_delay(360, 340), MIN_FRAME_DELAY);
    assert_eq!(min_frame_delay(0, 0), MIN_FRAME_DELAY);
    assert_eq!(min_frame_delay(-5, 400), MIN_FRAME_DELAY);
}

#[test]
fn floor_grows_with_area() {
    assert_eq!(min_frame_delay(500, 500), Duration::from_millis(40));
    assert_eq!(min_frame_delay(1_000, 1_000), Duration::from_millis(160));
    assert_eq!(min_frame_delay(2_000, 2_000), Duration::from_millis(640));
    assert!(min_frame_delay(600, 400) < min_frame_delay(600, 800));
}

#[test]
fn frame_delay_respects_upload_rate() {
    for side in [1_i32, 100, 361, 500, 800, 1_224, 2_000, 4_000] {
        let bytes = u128::try_from(side * side * 4).expect("a positive size");
        let micros = min_frame_delay(side, side).as_micros();
        assert!(
            bytes * 1_000_000 <= u128::from(MAX_FRAME_BYTES_PER_SECOND) * micros,
            "{side}x{side} goes over the rate"
        );
    }
}

#[test]
fn frame_delay_not_below_floor() {
    let floor = min_frame_delay(1_000, 1_000);
    assert_eq!(frame_delay(Duration::ZERO, 1_000, 1_000), floor);
    assert_eq!(frame_delay(Duration::from_millis(30), 1_000, 1_000), floor);
    assert_eq!(
        frame_delay(Duration::from_millis(500), 1_000, 1_000),
        Duration::from_millis(500)
    );
    assert_eq!(frame_delay(Duration::ZERO, 2, 2), MIN_FRAME_DELAY);
}

#[test]
fn huge_canvas_floor_no_overflow() {
    assert!(min_frame_delay(i32::MAX, i32::MAX) > MIN_FRAME_DELAY);
}

#[test]
fn only_gif_or_webp_animate() {
    assert!(may_animate(GIF));
    assert!(may_animate(b"RIFF\0\0\0\0WEBPVP8X"));
    assert!(!may_animate(b"\x89PNG\r\n\x1a\n"));
    assert!(!may_animate(b"RIFF\0\0\0\0WAVE"));
    assert!(!may_animate(b"GIF"));
    assert!(!may_animate(b""));
}

#[test]
fn huge_canvas_gif_not_decoded() {
    skip_without_gtk!();
    let context = glib::MainContext::default();
    let huge = glib::Bytes::from_owned(huge_gif());
    assert!(context.block_on(load(&huge)).is_none());
    assert!(context
        .block_on(animated_paintable_from_bytes(huge, true))
        .is_none());
    let small = glib::Bytes::from_static(GIF);
    assert!(context.block_on(load(&small)).is_some());
}

// Animations keep every frame at full size. Their canvas cap is lower than a still's.
#[test]
fn large_animation_is_not_animated() {
    skip_without_gtk!();
    let mut large = GIF.to_vec();
    large[6..8].copy_from_slice(&3_000_u16.to_le_bytes());
    large[8..10].copy_from_slice(&3_000_u16.to_le_bytes());
    let large = glib::Bytes::from_owned(large);
    assert!(glib::MainContext::default()
        .block_on(load(&large))
        .is_none());
}

// Builds a `side` x `side` GIF of `frames` 20 ms frames. The LZW stream resets every 200
// pixels. No dictionary is needed.
fn big_gif(side: u16, frames: u16) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend(side.to_le_bytes());
    out.extend(side.to_le_bytes());
    out.extend([0xf7, 0, 0]);
    for index in 0..=255_u8 {
        out.extend([index, index.wrapping_mul(3), 255 - index]);
    }
    out.extend([0x21, 0xff, 0x0b]);
    out.extend(b"NETSCAPE2.0");
    out.extend([3, 1, 0, 0, 0]);
    for frame in 0..frames {
        out.extend([0x21, 0xf9, 0x04, 0x00, 2, 0, 0, 0, 0x2c, 0, 0, 0, 0]);
        out.extend(side.to_le_bytes());
        out.extend(side.to_le_bytes());
        out.extend([0, 8]);
        let mut packer = BitPacker::default();
        let mut count = 0;
        packer.put(256);
        for y in 0..side {
            for x in 0..side {
                if count == 200 {
                    packer.put(256);
                    count = 0;
                }
                packer.put(u32::from(x.wrapping_add(y).wrapping_add(frame * 37) & 0xff));
                count += 1;
            }
        }
        packer.put(257);
        for block in packer.finish().chunks(255) {
            out.push(u8::try_from(block.len()).expect("a block is 255 bytes at most"));
            out.extend(block);
        }
        out.push(0);
    }
    out.push(0x3b);
    out
}

// Packs 9-bit LZW codes, low bit first.
#[derive(Default)]
struct BitPacker {
    bytes: Vec<u8>,
    held: u32,
    bits: u32,
}

impl BitPacker {
    fn put(&mut self, code: u32) {
        self.held |= code << self.bits;
        self.bits += 9;
        while self.bits >= 8 {
            self.bytes.push((self.held & 0xff) as u8);
            self.held >>= 8;
            self.bits -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.bytes.push((self.held & 0xff) as u8);
        }
        self.bytes
    }
}

#[test]
fn built_gif_decodes_as_animation() {
    skip_without_gtk!();
    let bytes = glib::Bytes::from_owned(big_gif(64, 3));
    let animation = glib::MainContext::default()
        .block_on(load(&bytes))
        .expect("the builder writes a valid GIF");
    assert!(!animation.is_static_image());
    assert_eq!((animation.width(), animation.height()), (64, 64));
}

// Timing probe for one frame of a large GIF on the GTK thread. Run with
// `--run-ignored only --no-capture`; `BREVE_GIF_SIDE` sets the canvas side (under the cap).
#[test]
#[ignore = "timing probe, not a check"]
fn measure_large_gif_frame_cost() {
    skip_without_gtk!();
    let side: u16 = std::env::var("BREVE_GIF_SIDE")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_200);
    let bytes = glib::Bytes::from_owned(big_gif(side, 4));
    let start = Instant::now();
    let animation = glib::MainContext::default()
        .block_on(load(&bytes))
        .expect("a GIF within the animation limit");
    println!(
        "{side}x{side}: {} bytes, decode {:?}",
        bytes.len(),
        start.elapsed()
    );
    let origin = SystemTime::now();
    let iter = animation.iter(Some(origin));
    let (mut step, mut pick, mut upload) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let runs = 20_u32;
    for run in 1..=runs {
        let clock = Instant::now();
        iter.advance(origin + Duration::from_millis(20) * run);
        step += clock.elapsed();
        let clock = Instant::now();
        let pixbuf = iter.pixbuf();
        pick += clock.elapsed();
        let clock = Instant::now();
        let texture = gdk::Texture::for_pixbuf(&pixbuf);
        upload += clock.elapsed();
        std::hint::black_box(texture);
    }
    println!(
        "per frame: advance {:?}, pixbuf {:?}, texture {:?}",
        step / runs,
        pick / runs,
        upload / runs
    );
    let paintable = AnimatedPaintable::new(&animation, &bytes);
    let renderer = gtk::gsk::CairoRenderer::new();
    if renderer.realize(None).is_ok() {
        let mut total = Duration::ZERO;
        for _ in 0..runs {
            let snapshot = gtk::Snapshot::new();
            paintable.snapshot(&snapshot, 400.0, 400.0);
            let node = snapshot.to_node().expect("a node");
            let clock = Instant::now();
            std::hint::black_box(renderer.render_texture(&node, None));
            total += clock.elapsed();
        }
        println!(
            "software render of the frame at 400x400: {:?}",
            total / runs
        );
    }
}

#[test]
fn still_png_not_animation() {
    skip_without_gtk!();
    let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 4)
        .expect("a test pixbuf");
    let png = pixbuf
        .save_to_bufferv("png", &[])
        .expect("the pixbuf saves as PNG");
    let paintable = glib::MainContext::default().block_on(animated_paintable_from_bytes(
        glib::Bytes::from_owned(png),
        true,
    ));
    assert!(paintable.is_none());
}
