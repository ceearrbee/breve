//! Images, animations, link previews, the image viewer and the picker tiles.

use std::cell::RefCell;
use std::rc::Rc;

use adw::subclass::prelude::*;
use gtk::prelude::*;

#[test]
fn pending_preview_reserves_height() {
    use crate::chat::preview_slot;
    use crate::models::TimelineItemObject as Item;

    assert_eq!(preview_slot(Item::PREVIEW_UNKNOWN), (false, false, -1));
    // A request is in progress. The card is blank space and the row does not grow.
    let (visible, skeleton, height) = preview_slot(Item::PREVIEW_PENDING);
    assert!(visible && skeleton);
    assert!(height > 0, "slot reserves height");
    assert_eq!(preview_slot(Item::PREVIEW_READY), (true, false, -1));
    assert_eq!(preview_slot(Item::PREVIEW_ABSENT), (false, false, -1));
}

// The URL often has no file name, and with no extension the recipient would get an untyped "image".
#[test]
fn searched_image_name_from_type() {
    use crate::chat::expression_search::{extension_for_mime, image_file_name};

    assert_eq!(extension_for_mime("image/png"), ".png");
    assert_eq!(extension_for_mime("image/jpeg"), ".jpg");
    assert_eq!(extension_for_mime("application/octet-stream"), "");

    assert_eq!(
        image_file_name("https://e.com/photos/cat.JPG?w=200", "image/jpeg"),
        "cat.JPG"
    );
    assert_eq!(
        image_file_name("https://e.com/thumb.php?id=99", "image/png"),
        "image.png"
    );
    assert_eq!(
        image_file_name("https://e.com/i/48219", "image/webp"),
        "image.webp"
    );
    // Unknown content: a bare name rather than a misleading extension.
    assert_eq!(
        image_file_name("https://e.com/i/48219", "text/html"),
        "image"
    );
    // A traversal attempt in the segment is reduced to a bare filename.
    assert_eq!(
        image_file_name("https://e.com/../../etc/evil.png", "image/png"),
        "evil.png"
    );
}

#[test]
fn closed_picker_leaves_no_tile() {
    skip_without_gtk!();
    let gif = gtk::FlowBox::new();
    gif.append(&gtk::Label::new(Some("tile")));
    let image = gtk::FlowBox::new();
    image.append(&gtk::Label::new(Some("tile")));
    let sticker = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sticker.append(&gtk::Label::new(Some("pack")));
    let web = gtk::ListBox::new();
    web.append(&gtk::Label::new(Some("row")));
    let status = gtk::Label::new(Some("30 results"));

    crate::chat::expression::empty_picker_grids(&gif, &image, &sticker, &web, &status);

    assert!(gif.first_child().is_none(), "the GIF grid empties");
    assert!(sticker.first_child().is_none(), "the sticker grid empties");
    assert!(image.first_child().is_none(), "the image grid empties");
    assert!(web.first_child().is_none(), "the web results empty");
    assert_eq!(status.text(), "", "status cleared");
}

// The `Clamp` sets the maximum width, and the height follows from it.
#[test]
fn large_inline_image_fits_box() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let metrics = crate::appearance::metrics();
    let imp = row.imp();

    // An almost square image and a tall image, both larger than the box. A width cap
    // alone doesn't constrain the tall one.
    for (w, h) in [(1200, 1180), (600, 1600), (1920, 1080)] {
        let paintable = super::solid_paintable(w, h);
        let (width, height) = crate::chat::media::inline_image_dimensions(&paintable, false);
        crate::chat::media::cap_media_width(&imp.extras().media_clamp, width);
        imp.extras().media_picture.set_size_request(-1, height);
        imp.extras().media_picture.set_paintable(Some(&paintable));
        imp.extras().media_clamp.set_visible(true);

        let (min_w, nat_w, _, _) = imp
            .extras()
            .media_clamp
            .measure(gtk::Orientation::Horizontal, -1);
        // Measure the `Picture`: the `Clamp`'s margin isn't part of the image.
        let (_, nat_h, _, _) = imp
            .extras()
            .media_picture
            .measure(gtk::Orientation::Vertical, nat_w);
        assert!(nat_w <= metrics.image_max_w, "{w}x{h}: width {nat_w}");
        assert!(nat_h <= metrics.image_max_h, "{w}x{h}: height {nat_h}");
        // A narrow pane scales the image down rather than being held open by it.
        assert_eq!(min_w, 0, "{w}x{h}: image is unshrinkable");
        let _ = paintable;
    }
}

// A `Gtk.Picture` measures at its natural size, and an `OpenGraph` image can be very wide.
#[test]
fn preview_thumbnail_fixed_square() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    imp.extras()
        .url_preview_image
        .set_paintable(Some(&super::solid_paintable(1200, 630)));
    imp.extras().url_preview_thumb.set_visible(true);

    let (_, nat_w, _, _) = imp
        .extras()
        .url_preview_thumb
        .measure(gtk::Orientation::Horizontal, -1);
    let (_, nat_h, _, _) = imp
        .extras()
        .url_preview_thumb
        .measure(gtk::Orientation::Vertical, -1);
    assert_eq!((nat_w, nat_h), (72, 72));
}

#[test]
fn late_thumbnail_old_link_hidden() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    imp.stack.set_visible_child_name("chat");
    let png = super::solid_paintable(4, 4)
        .downcast::<gtk::gdk::Texture>()
        .expect("a texture")
        .save_to_png_bytes()
        .to_vec();
    let preview = crate::models::PreviewData {
        url: "https://a.example.org".to_owned(),
        title: "A".to_owned(),
        description: String::new(),
        image_bytes: Some(png),
    };

    view.apply_link_preview(&preview, imp.composer.preview_generation.bump());
    assert!(
        crate::test_support::pump_until(|| imp.composer_preview_thumb.is_visible()),
        "a current thumbnail shows"
    );

    imp.composer_preview_thumb.set_visible(false);
    let stale = imp.composer.preview_generation.bump();
    view.apply_link_preview(&preview, stale);
    imp.composer.preview_generation.bump();
    assert!(
        !crate::test_support::pump_until(|| imp.composer_preview_thumb.is_visible()),
        "old thumbnail hidden"
    );
}

// The badge state comes from the paintable, as rows are recycled.
#[test]
fn badge_toggles_animation_both_ways() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let animation = super::paused_animation();
    imp.extras().media_picture.set_paintable(Some(&animation));

    row.refresh_animation_badge();
    assert!(
        imp.extras().media_animation_play.get_visible(),
        "still animation offers play"
    );
    assert_eq!(
        imp.extras().media_animation_play.icon_name().as_deref(),
        Some("media-playback-start-symbolic")
    );

    row.toggle_animation();
    assert!(animation.is_playing());
    assert!(
        imp.extras().media_animation_play.get_visible(),
        "moving animation offers stop"
    );
    assert_eq!(
        imp.extras().media_animation_play.icon_name().as_deref(),
        Some("media-playback-pause-symbolic")
    );

    row.toggle_animation();
    assert!(!animation.is_playing(), "second click stops");
    assert_eq!(
        imp.extras().media_animation_play.icon_name().as_deref(),
        Some("media-playback-start-symbolic")
    );
}

#[test]
fn static_image_no_play_badge() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();

    // Start from a visible badge to keep the test from passing by accident.
    imp.extras().media_animation_play.set_visible(true);
    imp.extras()
        .media_picture
        .set_paintable(Some(&super::solid_paintable(40, 40)));
    row.refresh_animation_badge();
    assert!(!imp.extras().media_animation_play.get_visible());

    imp.extras().media_animation_play.set_visible(true);
    imp.extras()
        .media_picture
        .set_paintable(gtk::gdk::Paintable::NONE);
    row.refresh_animation_badge();
    assert!(!imp.extras().media_animation_play.get_visible());
}

#[test]
fn hover_plays_only_unpinned_animations() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let animation = super::paused_animation();
    imp.extras().media_picture.set_paintable(Some(&animation));

    row.apply_hover_animation(true, false);
    assert!(!animation.is_playing(), "hover ignored when off");

    row.apply_hover_animation(true, true);
    assert!(animation.is_playing(), "pointer starts");
    assert_eq!(
        imp.extras().media_animation_play.icon_name().as_deref(),
        Some("media-playback-pause-symbolic"),
        "badge shows pause"
    );
    row.apply_hover_animation(false, true);
    assert!(!animation.is_playing(), "pointer stops");

    // An explicit toggle pins the animation, and hover now leaves it alone.
    row.toggle_animation();
    assert!(animation.is_playing());
    row.apply_hover_animation(false, true);
    assert!(animation.is_playing(), "still playing after hover");
    row.apply_hover_animation(true, true);
    assert!(animation.is_playing());

    imp.animation_pinned.set(false);
    row.apply_hover_animation(false, true);
    assert!(!animation.is_playing());
}

#[test]
fn picker_previews_animate_without_autoplay() {
    skip_without_gtk!();
    assert!(
        !crate::settings::ANIMATION_AUTOPLAY.get(),
        "autoplay default off"
    );

    let preview = super::paused_animation();
    assert!(!preview.is_playing(), "the fixture starts still");
    let picker = glib::MainContext::default()
        .block_on(crate::chat::media::picker_paintable(
            super::GIF_FIXTURE.to_vec(),
        ))
        .expect("the fixture decodes")
        .downcast::<crate::models::AnimatedPaintable>()
        .expect("an animated GIF decodes to an AnimatedPaintable");
    assert!(picker.is_playing(), "picker preview plays");
}

#[test]
fn still_picker_tile_decodes_small() {
    skip_without_gtk!();
    let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 640, 320)
        .expect("a test pixbuf");
    let bytes = pixbuf
        .save_to_bufferv("png", &[])
        .expect("the pixbuf saves as PNG");
    let tile = glib::MainContext::default()
        .block_on(crate::chat::media::tile_paintable(bytes))
        .expect("the still decodes");
    assert_eq!(tile.intrinsic_width(), crate::chat::media::TILE_EDGE);
    assert_eq!(tile.intrinsic_height(), crate::chat::media::TILE_EDGE / 2);
}

// The row shares the paintable and refreshes its badge after the viewer opens.
#[test]
fn viewer_resumes_paused_animation() {
    skip_without_gtk!();
    let animation = super::paused_animation();
    assert!(!animation.is_playing());

    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    crate::chat::present_image_viewer(
        &parent,
        animation.upcast_ref(),
        "cat.gif",
        crate::chat::ViewerActions::default(),
    );
    assert!(animation.is_playing(), "viewer animation playing");
    viewer_window("cat.gif").destroy();
}

// The paintable is shared, so closing the viewer must not leave the timeline animating.
#[test]
fn viewer_restores_paused_on_close() {
    skip_without_gtk!();
    let animation = super::paused_animation();
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    crate::chat::present_image_viewer(
        &parent,
        animation.upcast_ref(),
        "restore.gif",
        crate::chat::ViewerActions::default(),
    );
    assert!(animation.is_playing());

    let window = viewer_window("restore.gif");
    window
        .activate_action("viewer.animation", None)
        .expect("the viewer offers a playback control for an animation");
    assert!(!animation.is_playing(), "viewer control stops");
    window
        .activate_action("viewer.animation", None)
        .expect("the control is a toggle");
    assert!(animation.is_playing());

    window.destroy();
    assert!(!animation.is_playing(), "row animation stopped");
}

#[test]
fn row_badge_follows_its_viewer() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    let animation = super::paused_animation();
    imp.extras().media_picture.set_paintable(Some(&animation));
    row.refresh_animation_badge();

    row.open_media_viewer();
    assert!(animation.is_playing());
    assert_eq!(
        imp.extras().media_animation_play.icon_name().as_deref(),
        Some("media-playback-pause-symbolic")
    );

    // The row passes no filename, so the viewer titles itself.
    viewer_window("Image").destroy();
    assert!(!animation.is_playing());
    assert_eq!(
        imp.extras().media_animation_play.icon_name().as_deref(),
        Some("media-playback-start-symbolic"),
        "badge shows play"
    );
}

#[test]
fn viewer_leaves_playing_animation_playing() {
    skip_without_gtk!();
    let animation = super::paused_animation();
    animation.set_playing(true);
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    crate::chat::present_image_viewer(
        &parent,
        animation.upcast_ref(),
        "keep.gif",
        crate::chat::ViewerActions::default(),
    );
    viewer_window("keep.gif").destroy();
    assert!(animation.is_playing());
}

#[test]
fn still_viewer_has_no_playback() {
    skip_without_gtk!();
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    crate::chat::present_image_viewer(
        &parent,
        super::solid_paintable(40, 40).upcast_ref(),
        "still.png",
        crate::chat::ViewerActions::default(),
    );
    let window = viewer_window("still.png");
    assert!(window.activate_action("viewer.animation", None).is_err());
    window.destroy();
}

// The viewer has focus, so a toast on the window beneath it would be out of sight.
#[test]
fn viewer_has_own_toast_overlay() {
    skip_without_gtk!();
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    crate::chat::present_image_viewer(
        &parent,
        &super::solid_paintable(20, 10),
        "toast.png",
        crate::chat::ViewerActions::default(),
    );
    let window = viewer_window("toast.png");
    let overlay = crate::support::widgets::toast_overlay_near(&window).expect("an overlay");
    assert_eq!(
        Some(overlay.upcast::<gtk::Widget>()),
        window.child(),
        "overlay is window child"
    );
    window.destroy();
}

// The viewer must close with its parent window, or it keeps the application running after the
// last conversation window closes.
#[test]
fn viewer_closes_with_parent() {
    skip_without_gtk!();
    let parent = gtk::Window::new();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    parent.set_child(Some(&column));
    parent.present();
    crate::chat::present_image_viewer(
        &column,
        &super::solid_paintable(20, 10),
        "with-parent.png",
        crate::chat::ViewerActions::default(),
    );
    let window = viewer_window("with-parent.png");
    assert_eq!(window.transient_for().as_ref(), Some(&parent));
    assert!(window.must_destroy_with_parent());

    assert!(window.is_realized());
    parent.destroy();
    crate::test_support::pump();
    // GTK disposes a destroyed window only after its last reference drops. The test holds the
    // viewer and checks that the viewer is off screen.
    assert!(!window.is_realized(), "viewer follows parent");
}

fn viewer_window(title: &str) -> gtk::Window {
    let toplevels = gtk::Window::toplevels();
    for index in (0..toplevels.n_items()).rev() {
        let window = toplevels
            .item(index)
            .and_downcast::<gtk::Window>()
            .expect("a toplevel is a window");
        if window.title().is_some_and(|held| held == title) {
            return window;
        }
    }
    panic!("the viewer window {title} was not presented");
}

fn viewer_picture(window: &gtk::Window) -> gtk::Picture {
    let child = window
        .child()
        .and_downcast::<adw::ToastOverlay>()
        .expect("the viewer has an overlay for toasts")
        .child()
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("the viewer scrolls")
        .child()
        .expect("the viewer has a child");
    // A `Picture` doesn't scroll itself; GTK wraps it in a viewport.
    match child.downcast::<gtk::Viewport>() {
        Ok(viewport) => viewport.child(),
        Err(child) => Some(child),
    }
    .and_downcast::<gtk::Picture>()
    .expect("the viewer shows a picture")
}

// A zoom gives the image an explicit size so the scrolled window can scroll it. Without that size
// the image shrinks to the window.
#[test]
fn viewer_zooms_from_fitted_view() {
    skip_without_gtk!();
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let image = super::solid_paintable(200, 100);
    crate::chat::present_image_viewer(
        &parent,
        &image,
        "holiday.png",
        crate::chat::ViewerActions::default(),
    );
    let window = viewer_window("holiday.png");
    let picture = viewer_picture(&window);
    assert_eq!(
        (picture.width_request(), picture.height_request()),
        (-1, -1),
        "viewer opens fitted"
    );

    window
        .activate_action("viewer.zoom-in", None)
        .expect("the viewer zooms in");
    assert_eq!(
        (picture.width_request(), picture.height_request()),
        (250, 125),
        "step in: quarter larger"
    );

    window
        .activate_action("viewer.zoom-out", None)
        .expect("the viewer zooms out");
    assert_eq!(
        (picture.width_request(), picture.height_request()),
        (200, 100),
        "step out restores size"
    );

    window
        .activate_action("viewer.fit", None)
        .expect("the viewer fits");
    assert_eq!(
        (picture.width_request(), picture.height_request()),
        (-1, -1),
        "fit releases size"
    );
    window.destroy();
}

// The image is a decoded paintable, so file actions need a source from the caller.
#[test]
fn viewer_file_actions_need_source() {
    skip_without_gtk!();
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let image = super::solid_paintable(64, 64);
    crate::chat::present_image_viewer(
        &parent,
        &image,
        "sourceless.png",
        crate::chat::ViewerActions::default(),
    );
    let window = viewer_window("sourceless.png");
    assert!(
        window.activate_action("viewer.open", None).is_err(),
        "open fails without source"
    );
    assert!(
        window.activate_action("viewer.save", None).is_err(),
        "save fails without source"
    );
    window.destroy();

    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    crate::chat::present_image_viewer(
        &parent,
        &image,
        "report.png",
        crate::chat::ViewerActions {
            save: None,
            open_external: Some(Box::new({
                let opened = std::rc::Rc::clone(&opened);
                move || opened.set(true)
            })),
        },
    );
    let window = viewer_window("report.png");
    window
        .activate_action("viewer.open", None)
        .expect("the viewer opens the file");
    assert!(opened.get(), "open runs caller flow");
    window.destroy();
}

// Tiles come from a third-party host. They load a few at a time and stop on picker close.
#[test]
fn picker_tiles_load_bounded_batches() {
    const AT_ONCE: usize = 4;

    skip_without_gtk!();
    let pictures: Vec<gtk::Picture> = (0..10).map(|_| gtk::Picture::new()).collect();
    let mut tiles: Vec<(glib::WeakRef<gtk::Picture>, String)> = pictures
        .iter()
        .enumerate()
        .map(|(index, picture)| (picture.downgrade(), format!("https://e.com/{index}")))
        .collect();
    // The user closed the picker before the last three tiles got their turn.
    let mut pictures = pictures;
    pictures.truncate(7);

    let in_flight = Rc::new(std::cell::Cell::new(0usize));
    let asked: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let peak = Rc::new(std::cell::Cell::new(0usize));
    let fetch = {
        let (in_flight, asked, peak) = (in_flight.clone(), asked.clone(), peak.clone());
        move |url: String| {
            let (in_flight, asked, peak) = (in_flight.clone(), asked.clone(), peak.clone());
            async move {
                asked.borrow_mut().push(url);
                in_flight.set(in_flight.get() + 1);
                peak.set(peak.get().max(in_flight.get()));
                glib::timeout_future(std::time::Duration::from_millis(1)).await;
                in_flight.set(in_flight.get() - 1);
                None
            }
        }
    };

    let context = glib::MainContext::new();
    let _guard = context.acquire().expect("a fresh context is free");
    context.block_on(crate::chat::expression_search::fill_image_tiles(
        std::mem::take(&mut tiles),
        AT_ONCE,
        fetch,
    ));

    assert!(peak.get() <= AT_ONCE, "in flight: {}", peak.get());
    assert_eq!(asked.borrow().len(), 7, "closed tile not fetched");
    drop(pictures);
}

// The sizes are already scaled pixels. A clamp in `sp` (scaled again by the text scale) drew
// the image wider than its reserved height.
#[test]
fn larger_interface_scales_picture_once() {
    skip_without_gtk!();
    crate::home::figures::load_style();
    crate::appearance::apply_text_scale(1.5);
    let item = super::item_of(crate::models::ItemKind::Message);
    item.set_body("cssmock1.png");
    item.set_media_image(Some(&super::solid_paintable(1404, 840)));
    let row = super::row_for(&item);
    let window = gtk::Window::builder()
        .default_width(1400)
        .default_height(900)
        .child(&row)
        .build();
    window.present();
    crate::test_support::pump();
    let imp = row.imp();
    let (want_w, want_h) = crate::chat::media::scaled_dimensions(1404, 840, false);
    let picture = imp.extras().media_picture.get();
    crate::appearance::apply_text_scale(1.0);
    assert_eq!(picture.width(), want_w, "reserved width");
    // The reserved height is the integer floor of the aspect.
    assert!(
        (picture.height() - want_h).abs() <= 1,
        "height {} for {want_h}",
        picture.height()
    );
    window.destroy();
}

#[test]
fn old_gif_page_is_dropped() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let flow = gtk::FlowBox::new();
    let provider = crate::gif::active();
    let gif = |id: &str| crate::gif::Gif {
        id: id.to_owned(),
        title: id.to_owned(),
        preview_url: String::new(),
        full_url: String::new(),
        creator: None,
    };
    let older = view.imp().picker.gif_generation.bump();
    let newer = view.imp().picker.gif_generation.bump();
    view.land_gifs(&flow, provider, newer, Ok(vec![gif("new")]));
    assert_eq!(flow.observe_children().n_items(), 1);
    view.land_gifs(&flow, provider, older, Ok(vec![gif("a"), gif("b")]));
    assert_eq!(flow.observe_children().n_items(), 1, "old page dropped");
    view.land_gifs(&flow, provider, older, Err("late".to_owned()));
    assert_eq!(flow.observe_children().n_items(), 1, "error keeps grid");
}
