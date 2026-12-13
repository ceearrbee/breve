//! Off-screen generator for the two-minute introduction video.
//! It is ignored by default, so gate runs write no media. `just video` renders `breve-intro.mp4`.

use std::io::{BufWriter, Write};
use std::process::{Command, Stdio};

use adw::prelude::*;
use gtk::{gdk, graphene, gsk};
use matrix_sdk::ruma::RoomId;

use super::layout_pictures::{scene, scene_node};
use super::screenshots::{prepare, sample_emoji, sample_room, window_with, Pane, MORE_ROOMS, SIZE};
use super::site_pictures::{bigger_text, docked, manual, welcome, with_dialog};
use crate::appearance::figures::{frame_of, settle};
use crate::manual::figures as man_fig;
use crate::onboarding::examples;
use crate::onboarding::layouts::LAYOUTS;
use crate::onboarding::tour::OnboardingTour;

const CANVAS_W: i32 = 1920;
const CANVAS_H: i32 = 1080;
const FPS: u32 = 30;
const FADE_FRAMES: usize = 10;
const CARD_RADIUS: f32 = 12.0;
const CAPTION_W: i32 = 1440;
const WIDGET_SCALE: f32 = 1.45;
const PAIR_GAP: f32 = 36.0;

#[derive(Clone, Copy, Debug)]
enum ShotKind {
    S1MainWindow,
    S1BuddyOverview,
    S1HomeBoard,
    S2Collapse,
    S2Tabs,
    S2NoTabs,
    S2Classic,
    S3ComposerReactions,
    S3ExpressionAttachments,
    S3Voice,
    S3MediaPrivacy,
    S4ThreadsPanels,
    S4SearchHistory,
    S4Requests,
    S5Verification,
    S5RecoveryChecklist,
    S5EncryptionPeople,
    S6SkinsFonts,
    S6AeroDark,
    S6ZoomScale,
    S6Shortcuts,
    S7WelcomeProfiles,
    S7TourManual,
    S7ClosingScope,
}

#[derive(Clone, Copy, Debug)]
struct Shot {
    badge: &'static str,
    caption: &'static str,
    voiceover: &'static str,
    seconds: u32,
    dark: bool,
    kind: ShotKind,
}

type NodeBox = (gsk::RenderNode, i32, i32, bool);

const SHOTS: &[Shot] = &[
    Shot {
        badge: "Scene 1 of 7  |  0:00 - 0:05",
        caption: "Breve: Instant messenger for Matrix on GNOME",
        voiceover: "Breve is a Matrix instant messenger built for the GNOME desktop with GTK4, libadwaita, and Rust.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S1MainWindow,
    },
    Shot {
        badge: "Scene 1 of 7  |  0:05 - 0:10",
        caption: "Buddy list sections, space color rings, status lines, and recency tint",
        voiceover: "It pairs modern desktop geometry with a classic buddy list, status lines, and live typing dots.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S1BuddyOverview,
    },
    Shot {
        badge: "Scene 1 of 7  |  0:10 - 0:15",
        caption: "Home catch-up board for unread mentions, requests, and spaces",
        voiceover: "Start on Home to see unread mentions, requests, and active rooms across your spaces.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S1HomeBoard,
    },
    Shot {
        badge: "Scene 2 of 7  |  0:15 - 0:20",
        caption: "Foldable buddy list: full list, names, conversation faces, or hidden",
        voiceover: "Drag the divider to fold the buddy list down to names, faces, or hide it completely.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S2Collapse,
    },
    Shot {
        badge: "Scene 2 of 7  |  0:20 - 0:25",
        caption: "Tabs layout: one window with conversation tabs beside the buddy list",
        voiceover: "Keep conversations in tabs inside one window, or open another view of the same room.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S2Tabs,
    },
    Shot {
        badge: "Scene 2 of 7  |  0:25 - 0:30",
        caption: "No tabs layout: switch conversations directly from the buddy list",
        voiceover: "Choose No tabs for a single clean pane switched directly from the buddy list.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S2NoTabs,
    },
    Shot {
        badge: "Scene 2 of 7  |  0:30 - 0:35",
        caption: "Classic layout: separate buddy-list window and conversation windows",
        voiceover: "Or switch to Classic to give your buddy list and each conversation its own window.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S2Classic,
    },
    Shot {
        badge: "Scene 3 of 7  |  0:35 - 0:40",
        caption: "Dense conversations with replies, reactions, and mention pills",
        voiceover: "Conversations stay dense and readable with inline replies, reactions, and mention autocomplete.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S3ComposerReactions,
    },
    Shot {
        badge: "Scene 3 of 7  |  0:40 - 0:45",
        caption: "Four-tab expression picker, image crop, and automatic EXIF stripping",
        voiceover: "Pick emoji, GIFs, stickers, or web images, crop attachments, and strip EXIF metadata automatically.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S3ExpressionAttachments,
    },
    Shot {
        badge: "Scene 3 of 7  |  0:45 - 0:50",
        caption: "Ogg Opus voice messages with live recording and playback waveforms",
        voiceover: "Record Ogg Opus voice messages with a live waveform bar and play them back inline.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S3Voice,
    },
    Shot {
        badge: "Scene 3 of 7  |  0:50 - 0:55",
        caption: "Persistent local drafts, pinned messages, and room export",
        voiceover: "Keep local drafts per room, pin important messages, and export history whenever you need it.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S3MediaPrivacy,
    },
    Shot {
        badge: "Scene 4 of 7  |  0:55 - 1:01",
        caption: "Threads side panel, cross-room All Threads, and member panels",
        voiceover: "Follow side discussions in the thread panel or browse active threads across every room.",
        seconds: 6,
        dark: false,
        kind: ShotKind::S4ThreadsPanels,
    },
    Shot {
        badge: "Scene 4 of 7  |  1:01 - 1:07",
        caption: "Search and History: server search, This Device archive, and Jump to Date",
        voiceover: "Search messages on the homeserver or in your local device archive, and jump straight to any date.",
        seconds: 6,
        dark: false,
        kind: ShotKind::S4SearchHistory,
    },
    Shot {
        badge: "Scene 4 of 7  |  1:07 - 1:12",
        caption: "Requests window and continuous history across upgraded rooms",
        voiceover: "Review room invites with spam checks, and scroll straight across upgraded room history.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S4Requests,
    },
    Shot {
        badge: "Scene 5 of 7  |  1:12 - 1:18",
        caption: "End-to-end encryption with matrix-rust-sdk and vodozemac",
        voiceover: "End-to-end encryption runs on matrix-rust-sdk and vodozemac with emoji and QR device verification.",
        seconds: 6,
        dark: false,
        kind: ShotKind::S5Verification,
    },
    Shot {
        badge: "Scene 5 of 7  |  1:18 - 1:23",
        caption: "Recovery key backup, Sign-Out guards, and First Steps checklist",
        voiceover: "Keep your recovery key backed up, guard against losing keys on sign out, and check trust shields.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S5RecoveryChecklist,
    },
    Shot {
        badge: "Scene 5 of 7  |  1:23 - 1:28",
        caption: "Trust shields, private Contact Cards, and local Account Linking",
        voiceover: "Save private contact notes and link multiple Matrix accounts under one person locally.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S5EncryptionPeople,
    },
    Shot {
        badge: "Scene 6 of 7  |  1:28 - 1:33",
        caption: "Breve, GNOME, and Aero skins, custom accents, and bundled fonts",
        voiceover: "Choose Breve, plain GNOME, or the Aero skin, and turn on Atkinson Hyperlegible for clear reading.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S6SkinsFonts,
    },
    Shot {
        badge: "Scene 6 of 7  |  1:33 - 1:37",
        caption: "Adaptive light, dark, and high-contrast modes with Aero styling",
        voiceover: "Switch cleanly between light, dark, and high-contrast themes without losing readability.",
        seconds: 4,
        dark: true,
        kind: ShotKind::S6AeroDark,
    },
    Shot {
        badge: "Scene 6 of 7  |  1:37 - 1:41",
        caption: "Per-room zoom and interface scaling with Ctrl plus and Ctrl minus",
        voiceover: "Scale the whole interface or zoom individual rooms up and down with Ctrl plus and Ctrl minus.",
        seconds: 4,
        dark: false,
        kind: ShotKind::S6ZoomScale,
    },
    Shot {
        badge: "Scene 6 of 7  |  1:41 - 1:45",
        caption: "Full keyboard navigation (F6, Ctrl+?) and screen-reader labels",
        voiceover: "Move across every pane and control by keyboard, with accessible labels verified for screen readers.",
        seconds: 4,
        dark: true,
        kind: ShotKind::S6Shortcuts,
    },
    Shot {
        badge: "Scene 7 of 7  |  1:45 - 1:50",
        caption: "Multi-account isolated profiles (--profile) and first-run setup",
        voiceover: "Run multiple Matrix accounts side by side in isolated profiles with separate keyrings and processes.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S7WelcomeProfiles,
    },
    Shot {
        badge: "Scene 7 of 7  |  1:50 - 1:55",
        caption: "Interactive 21-chapter Tour and offline F1 Mallard Manual",
        voiceover: "Explore every feature inside the built-in 21-chapter Tour or open the offline manual with F1.",
        seconds: 5,
        dark: false,
        kind: ShotKind::S7TourManual,
    },
    Shot {
        badge: "Scene 7 of 7  |  1:55 - 2:00",
        caption: "Active development  |  MSC4186 sliding sync  |  AGPL-3.0-or-later",
        voiceover: "Breve is in active development for homeservers with sliding sync, and opens voice or video calls in your browser.",
        seconds: 5,
        dark: true,
        kind: ShotKind::S7ClosingScope,
    },
];

#[expect(clippy::cast_precision_loss)]
const fn px(value: i32) -> f32 {
    value as f32
}

#[expect(clippy::cast_sign_loss)]
const fn byte_len(w: i32, h: i32) -> usize {
    (w as usize) * (h as usize) * 4
}

fn prepare_video() {
    prepare();
    let display = gdk::Display::default().expect("a display");
    gtk::IconTheme::for_display(&display).add_search_path("data/icons");
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_decoration_layout(Some(":close"));
    }
    let still = gtk::CssProvider::new();
    still.load_from_string("* { animation: none; transition: none; }");
    gtk::style_context_add_provider_for_display(
        &display,
        &still,
        gtk::STYLE_PROVIDER_PRIORITY_USER,
    );
}

fn set_look(skin: &str, dark: bool) {
    crate::settings::SKIN.set(skin);
    crate::appearance::apply_room_looks();
    let scheme = if dark {
        adw::ColorScheme::ForceDark
    } else {
        adw::ColorScheme::ForceLight
    };
    adw::StyleManager::default().set_color_scheme(scheme);
    crate::appearance::apply();
    settle();
}

fn carded(widget: &gtk::Widget) -> gtk::Widget {
    let frame = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["card"])
        .build();
    widget.set_margin_top(18);
    widget.set_margin_bottom(18);
    widget.set_margin_start(18);
    widget.set_margin_end(18);
    frame.append(widget);
    frame.upcast()
}

fn capture_window(build: impl Fn() -> gtk::Window) -> NodeBox {
    for _ in 0..3 {
        let window = build();
        let size = (window.width(), window.height());
        let node = frame_of(&window);
        let actual = (window.width(), window.height());
        window.destroy();
        settle();
        if let Some(rendered) = node {
            let (w, h) = if actual.0 > 0 { actual } else { size };
            return (rendered, w, h, false);
        }
    }
    panic!("window produced no render node after three tries");
}

fn capture_widget(widget: &gtk::Widget, scale: f32) -> NodeBox {
    let (node, w, h) = man_fig::widget_node(widget, scale).expect("widget produced a node");
    (node, w, h, true)
}

fn capture_card(widget: &gtk::Widget, scale: f32) -> NodeBox {
    capture_widget(&carded(widget), scale)
}

fn capture_layout(idx: usize, rooms: &[matrix_sdk::Room]) -> NodeBox {
    LAYOUTS[idx].apply();
    for _ in 0..3 {
        let windows = scene(LAYOUTS[idx], rooms);
        let node = scene_node(&windows);
        for (window, _) in windows {
            window.destroy();
        }
        settle();
        if let Some(rendered) = node {
            LAYOUTS[1].apply();
            return (rendered, SIZE.0, SIZE.1, false);
        }
    }
    panic!("layout {idx} produced no render node");
}

fn closing_card() -> gtk::Widget {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .build();
    let icon = gtk::Image::builder()
        .icon_name(crate::config::APP_ID)
        .pixel_size(96)
        .halign(gtk::Align::Center)
        .build();
    let title = gtk::Label::builder()
        .label("Breve")
        .css_classes(["title-1"])
        .build();
    let subtitle = gtk::Label::builder()
        .label("Instant messenger for Matrix")
        .css_classes(["title-3", "dim-label"])
        .build();
    card.append(&icon);
    card.append(&title);
    card.append(&subtitle);
    let bullets = [
        format!(
            "Active development (version {}, AGPL-3.0-or-later)",
            crate::config::VERSION
        ),
        "Requires a homeserver with simplified sliding sync (MSC4186)".to_owned(),
        "No built-in voice or video calls yet (call widgets open in your browser)".to_owned(),
    ];
    for line in bullets {
        let label = gtk::Label::builder()
            .label(&line)
            .css_classes(["body"])
            .margin_top(4)
            .build();
        card.append(&label);
    }
    card.upcast()
}

fn build_early_shot(
    kind: ShotKind,
    trip: &matrix_sdk::Room,
    rooms: &[matrix_sdk::Room],
) -> Vec<NodeBox> {
    match kind {
        ShotKind::S1MainWindow => vec![capture_window(|| docked(trip))],
        ShotKind::S1BuddyOverview => vec![
            capture_card(&examples::buddy_list(), WIDGET_SCALE),
            capture_card(&examples::overview(), WIDGET_SCALE),
        ],
        ShotKind::S1HomeBoard => vec![capture_window(|| {
            let win = window_with(&Pane::Home, None, SIZE);
            crate::window::screenshots::let_the_pane_fill();
            crate::window::screenshots::focus_the_composer(&win);
            win.upcast()
        })],
        ShotKind::S2Collapse => vec![capture_card(&examples::collapse(), 1.6)],
        ShotKind::S2Tabs => vec![capture_layout(1, rooms)],
        ShotKind::S2NoTabs => vec![capture_layout(2, rooms)],
        ShotKind::S2Classic => vec![capture_layout(0, rooms)],
        ShotKind::S3ComposerReactions => vec![
            capture_card(&examples::composer(), WIDGET_SCALE),
            capture_card(&examples::reactions(), WIDGET_SCALE),
        ],
        ShotKind::S3ExpressionAttachments => vec![
            capture_card(&examples::expression(), WIDGET_SCALE),
            capture_card(&examples::attachments(), WIDGET_SCALE),
        ],
        ShotKind::S3Voice => vec![
            capture_card(&man_fig::voice_bar(), WIDGET_SCALE),
            capture_card(&man_fig::voice_message(), WIDGET_SCALE),
        ],
        ShotKind::S3MediaPrivacy => vec![capture_window(|| docked(trip))],
        ShotKind::S4ThreadsPanels => vec![
            capture_card(&examples::threads(), WIDGET_SCALE),
            capture_card(&examples::panels(), WIDGET_SCALE),
        ],
        ShotKind::S4SearchHistory => vec![capture_widget(&man_fig::search_history(), 1.15)],
        ShotKind::S4Requests => vec![capture_widget(&man_fig::requests(), 1.3)],
        _ => unreachable!("handled by build_late_shot"),
    }
}

fn build_late_shot(kind: ShotKind, trip: &matrix_sdk::Room) -> Vec<NodeBox> {
    match kind {
        ShotKind::S5Verification => vec![capture_window(|| {
            let dlg = crate::dialogs::verification::VerificationDialog::default();
            dlg.apply(&crate::matrix::VerificationUpdate::Sas {
                emojis: sample_emoji(),
            });
            with_dialog(trip, dlg.upcast_ref())
        })],
        ShotKind::S5RecoveryChecklist => vec![
            capture_card(&man_fig::recovery(), WIDGET_SCALE),
            capture_card(&man_fig::first_steps(), WIDGET_SCALE),
        ],
        ShotKind::S5EncryptionPeople => vec![
            capture_card(&examples::encryption(), WIDGET_SCALE),
            capture_card(&examples::people(), WIDGET_SCALE),
        ],
        ShotKind::S6SkinsFonts => vec![
            capture_widget(&man_fig::settings(), 1.0),
            capture_card(&examples::make_it_yours(), 1.25),
        ],
        ShotKind::S6AeroDark => {
            set_look("aero", true);
            let shot = vec![capture_window(|| docked(trip))];
            set_look("breve", true);
            shot
        }
        ShotKind::S6ZoomScale => vec![capture_window(|| bigger_text(trip))],
        ShotKind::S6Shortcuts => vec![capture_window(|| {
            with_dialog(trip, crate::dialogs::shortcuts::dialog().upcast_ref())
        })],
        ShotKind::S7WelcomeProfiles => vec![capture_window(welcome)],
        ShotKind::S7TourManual => vec![
            capture_window(|| with_dialog(trip, OnboardingTour::with_pages(&[]).upcast_ref())),
            capture_window(manual),
        ],
        ShotKind::S7ClosingScope => vec![capture_widget(&carded(&closing_card()), 1.45)],
        _ => unreachable!("handled by build_early_shot"),
    }
}

fn build_shot_items(
    shot: &Shot,
    trip: &matrix_sdk::Room,
    rooms: &[matrix_sdk::Room],
) -> Vec<NodeBox> {
    set_look("breve", shot.dark);
    match shot.kind {
        ShotKind::S1MainWindow
        | ShotKind::S1BuddyOverview
        | ShotKind::S1HomeBoard
        | ShotKind::S2Collapse
        | ShotKind::S2Tabs
        | ShotKind::S2NoTabs
        | ShotKind::S2Classic
        | ShotKind::S3ComposerReactions
        | ShotKind::S3ExpressionAttachments
        | ShotKind::S3Voice
        | ShotKind::S3MediaPrivacy
        | ShotKind::S4ThreadsPanels
        | ShotKind::S4SearchHistory
        | ShotKind::S4Requests => build_early_shot(shot.kind, trip, rooms),
        _ => build_late_shot(shot.kind, trip),
    }
}

fn caption_node(shot: &Shot) -> (gsk::RenderNode, i32, i32) {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .css_classes(["card"])
        .build();
    let badge = gtk::Label::builder()
        .label(shot.badge)
        .halign(gtk::Align::Start)
        .css_classes(["caption", "dim-label"])
        .margin_top(14)
        .margin_start(22)
        .margin_end(22)
        .build();
    let title = gtk::Label::builder()
        .label(shot.caption)
        .halign(gtk::Align::Start)
        .css_classes(["title-3"])
        .margin_start(22)
        .margin_end(22)
        .build();
    let body = gtk::Label::builder()
        .label(shot.voiceover)
        .halign(gtk::Align::Start)
        .wrap(true)
        .css_classes(["body"])
        .margin_bottom(14)
        .margin_start(22)
        .margin_end(22)
        .build();
    card.append(&badge);
    card.append(&title);
    card.append(&body);

    let window = gtk::Window::builder()
        .decorated(false)
        .default_width(CAPTION_W)
        .child(&card)
        .build();
    window.set_can_target(false);
    window.present();
    for _ in 0..20 {
        settle();
        if card.width() > 0 {
            break;
        }
    }
    let paintable = gtk::WidgetPaintable::new(Some(&card));
    let mut node = None;
    for _ in 0..30 {
        settle();
        let snap = gtk::Snapshot::new();
        paintable.snapshot(&snap, f64::from(card.width()), f64::from(card.height()));
        node = snap.to_node();
        if node.is_some() {
            break;
        }
    }
    let dims = (card.width(), card.height());
    window.destroy();
    settle();
    (node.expect("caption rendered"), dims.0, dims.1)
}

fn draw_shadow(snapshot: &gtk::Snapshot, w: f32, h: f32) {
    let bounds = graphene::Rect::new(0.0, 0.0, w, h);
    let corner = graphene::Size::new(CARD_RADIUS, CARD_RADIUS);
    let outline = gsk::RoundedRect::new(bounds, corner, corner, corner, corner);
    let shade = gdk::RGBA::new(0.0, 0.0, 0.0, 0.24);
    snapshot.append_outset_shadow(&outline, &shade, 0.0, 8.0, 0.0, 24.0);
}

fn composite_shot(shot: &Shot, items: &[NodeBox], renderer: &gsk::CairoRenderer) -> gdk::Texture {
    let (cap_node, cap_w, cap_h) = caption_node(shot);
    let snap = gtk::Snapshot::new();
    let bg = if shot.dark {
        gdk::RGBA::new(0.094, 0.094, 0.106, 1.0)
    } else {
        gdk::RGBA::new(0.925, 0.918, 0.906, 1.0)
    };
    let canvas_rect = graphene::Rect::new(0.0, 0.0, px(CANVAS_W), px(CANVAS_H));
    snap.append_color(&bg, &canvas_rect);

    let max_w = px(CANVAS_W) - 80.0;
    let max_h = px(CANVAS_H) - px(cap_h) - 84.0;
    #[expect(clippy::cast_precision_loss)]
    let gap_count = items.len().saturating_sub(1) as f32;
    let total_w: f32 = items.iter().map(|(_, w, _, _)| px(*w)).sum::<f32>() + PAIR_GAP * gap_count;
    let max_item_h: f32 = items.iter().map(|(_, _, h, _)| px(*h)).fold(1.0, f32::max);
    let fit = (max_w / total_w).min(max_h / max_item_h).min(1.0);

    let mut cur_x = (px(CANVAS_W) - total_w * fit) * 0.5;
    for (node, w, h, shadow) in items {
        let sw = px(*w) * fit;
        let sh = px(*h) * fit;
        let top_y = 28.0 + (max_h - sh) * 0.5;
        snap.save();
        snap.translate(&graphene::Point::new(cur_x, top_y));
        if *shadow {
            draw_shadow(&snap, sw, sh);
        }
        snap.scale(fit, fit);
        snap.append_node(node);
        snap.restore();
        cur_x += sw + PAIR_GAP * fit;
    }

    let cap_x = (px(CANVAS_W) - px(cap_w)) * 0.5;
    let cap_y = px(CANVAS_H) - px(cap_h) - 24.0;
    snap.save();
    snap.translate(&graphene::Point::new(cap_x, cap_y));
    draw_shadow(&snap, px(cap_w), px(cap_h));
    snap.append_node(&cap_node);
    snap.restore();

    let root = snap.to_node().expect("composite root node");
    renderer.render_texture(&root, Some(&canvas_rect))
}

fn spawn_ffmpeg(out_path: &str) -> std::process::Child {
    let size = format!("{CANVAS_W}x{CANVAS_H}");
    let fps = FPS.to_string();
    let mut args = vec![
        "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "bgra", "-s", &size, "-r", &fps, "-i",
        "-",
    ];
    if encoder_for(out_path) == "libvpx-vp9" {
        args.extend([
            "-c:v",
            "libvpx-vp9",
            "-pix_fmt",
            "yuv420p",
            "-deadline",
            "realtime",
            "-cpu-used",
            "6",
        ]);
    } else {
        args.extend(["-c:v", "libopenh264", "-b:v", "6M", "-pix_fmt", "yuv420p"]);
    }
    args.push(out_path);
    Command::new("ffmpeg")
        .args(&args)
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg starts")
}

fn encoder_for(out_path: &str) -> &'static str {
    let is_webm = std::path::Path::new(out_path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("webm"));
    if is_webm {
        "libvpx-vp9"
    } else {
        "libopenh264"
    }
}

// Fails before rendering starts if ffmpeg or its encoder is missing.
fn check_ffmpeg(out_path: &str) {
    let encoder = encoder_for(out_path);
    let listing = Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .expect("ffmpeg is missing");
    assert!(listing.status.success(), "ffmpeg -encoders failed");
    let listing = String::from_utf8_lossy(&listing.stdout);
    assert!(
        listing.split_whitespace().any(|word| word == encoder),
        "no {encoder} encoder"
    );
}

fn write_crossfade(
    prev: &gdk::Texture,
    curr: &gdk::Texture,
    renderer: &gsk::CairoRenderer,
    writer: &mut impl Write,
    buf: &mut [u8],
) -> std::io::Result<()> {
    let bounds = graphene::Rect::new(0.0, 0.0, px(CANVAS_W), px(CANVAS_H));
    #[expect(clippy::cast_precision_loss)]
    let denom = (FADE_FRAMES + 1) as f64;
    for step in 1..=FADE_FRAMES {
        #[expect(clippy::cast_precision_loss)]
        let t = (step as f64) / denom;
        let snap = gtk::Snapshot::new();
        snap.push_cross_fade(t);
        snap.append_texture(prev, &bounds);
        snap.pop();
        snap.append_texture(curr, &bounds);
        snap.pop();
        let node = snap.to_node().expect("crossfade node");
        let tex = renderer.render_texture(&node, Some(&bounds));
        tex.download(buf, (CANVAS_W as usize) * 4);
        writer.write_all(buf)?;
    }
    Ok(())
}

fn encode_video(frames: &[(gdk::Texture, u32)], renderer: &gsk::CairoRenderer, out_path: &str) {
    let mut child = spawn_ffmpeg(out_path);
    let mut writer = BufWriter::new(child.stdin.take().expect("ffmpeg stdin"));
    let written = write_frames(frames, renderer, &mut writer);
    // ffmpeg reads to the end of its input, so the pipe closes before the wait.
    drop(writer);
    let status = child.wait().expect("wait for ffmpeg");
    assert!(status.success(), "ffmpeg exited with {status}");
    written.expect("write the frames to ffmpeg");
}

fn write_frames(
    frames: &[(gdk::Texture, u32)],
    renderer: &gsk::CairoRenderer,
    writer: &mut impl Write,
) -> std::io::Result<()> {
    let mut buf = vec![0u8; byte_len(CANVAS_W, CANVAS_H)];
    for (idx, (texture, seconds)) in frames.iter().enumerate() {
        let total_frames = (*seconds as usize) * (FPS as usize);
        let fade = if idx > 0 { FADE_FRAMES } else { 0 };
        if idx > 0 {
            write_crossfade(&frames[idx - 1].0, texture, renderer, writer, &mut buf)?;
        }
        texture.download(&mut buf, (CANVAS_W as usize) * 4);
        assert!(total_frames >= fade, "shot shorter than fade");
        for _ in 0..(total_frames - fade) {
            writer.write_all(&buf)?;
        }
    }
    writer.flush()
}

#[test]
fn video_scenes_total_two_minutes() {
    let total: u32 = SHOTS.iter().map(|s| s.seconds).sum();
    assert_eq!(total, 120);
    for shot in SHOTS {
        assert!(!shot.badge.is_empty());
        assert!(!shot.caption.is_empty());
        assert!(!shot.voiceover.is_empty());
        assert!(shot.seconds >= 4);
    }
}

#[test]
#[ignore = "writes a video file; `just video` renders the introduction video"]
fn render_the_intro_video() {
    skip_without_gtk!();
    let out_path =
        std::env::var("BREVE_VIDEO_PATH").unwrap_or_else(|_| "breve-intro.mp4".to_owned());
    check_ffmpeg(&out_path);
    prepare_video();
    let (_server, trip) = sample_room();
    let client = trip.client();
    let mut rooms: Vec<matrix_sdk::Room> = MORE_ROOMS
        .iter()
        .filter_map(|(id, ..)| client.get_room(<&RoomId>::try_from(*id).ok()?))
        .collect();
    rooms.push(trip.clone());

    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None).expect("an off-screen renderer");
    let mut textures = Vec::with_capacity(SHOTS.len());
    for shot in SHOTS {
        let items = build_shot_items(shot, &trip, &rooms);
        let tex = composite_shot(shot, &items, &renderer);
        textures.push((tex, shot.seconds));
    }
    encode_video(&textures, &renderer, &out_path);
    renderer.unrealize();
    let size = std::fs::metadata(&out_path)
        .expect("output video exists")
        .len();
    assert!(size > 0, "{out_path} is empty");
}
