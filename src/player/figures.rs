//! Figures of the player bar in each skin and color scheme, drawn off screen by an ignored test.
//! Ignored, so a gate run writes no files. The run recipe is on the test.

use adw::prelude::*;

use super::Player;

fn spin_until(limit: u32, done: impl Fn() -> bool) {
    let context = glib::MainContext::default();
    for _ in 0..limit {
        if done() {
            return;
        }
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Run it with:
/// ```sh
/// BREVE_FIGURE_VIDEO=clip.webm BREVE_FIGURE_DIR=/tmp cargo nextest run --all-features \
///   --run-ignored only -E 'test(render_player_figures)'
/// ```
#[test]
#[ignore = "writes PNG files; run it to look at the player"]
fn render_player_figures() {
    skip_without_gtk!();
    let Ok(video) = std::env::var("BREVE_FIGURE_VIDEO") else {
        eprintln!("BREVE_FIGURE_VIDEO doesn't name a clip");
        return;
    };
    let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
    let display = gtk::gdk::Display::default().expect("a display");
    gtk::IconTheme::for_display(&display).add_resource_path("/io/github/ceearrbee/Breve/icons");
    crate::home::figures::load_style();
    crate::appearance::apply();
    let manager = adw::StyleManager::default();
    for skin in ["breve", "aero"] {
        crate::settings::SKIN.set(skin);
        for (mode, scheme) in [
            ("light", adw::ColorScheme::ForceLight),
            ("dark", adw::ColorScheme::ForceDark),
        ] {
            manager.set_color_scheme(scheme);
            crate::appearance::apply();
            let player = Player::default();
            player.set_halign(gtk::Align::Start);
            player.set_enlarge_action(Some("row.enlarge-media"));
            let metrics = crate::appearance::metrics();
            player.set_bounds(Some((metrics.image_max_w, metrics.image_max_h)));
            let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
            for margin in ["top", "bottom", "start", "end"] {
                column.set_property(&format!("margin-{margin}"), 24);
            }
            column.append(&player);
            let window = gtk::Window::builder()
                .default_width(560)
                .default_height(360)
                .child(&column)
                .build();
            window.add_css_class("view");
            player.set_file(Some(&gtk::gio::File::for_path(&video)));
            player.play();
            spin_until(5_000, || {
                player.stream().is_some_and(|s| s.timestamp() > 1_200_000)
            });
            player.pause();
            crate::appearance::figures::settle();
            let path = format!("{directory}/player-{skin}-{mode}.png");
            crate::appearance::figures::shoot(&window, &path);
            eprintln!("{path}");
            window.destroy();
        }
    }
}
