//! Inline video player of a row, built on first play. A player costs more than the rest of a
//! row, and a room opens with up to 200 rows.

use gtk::prelude::*;
use gtk::{gdk, gio};
use std::cell::OnceCell;

use crate::player::Player;

const NOTICE: &str = "no-frame";

/// A video that doesn't decode gets a notice, with a button for `open_action` if the row has one.
/// `enlarge_action` adds a player-bar button that opens the viewer.
pub(crate) fn play(
    slot: &gtk::Box,
    player: &OnceCell<Player>,
    file: &gio::File,
    open_action: Option<&'static str>,
    enlarge_action: Option<&'static str>,
) {
    let player = player.get_or_init(|| {
        let player = Player::default();
        player.set_halign(gtk::Align::Start);
        player.connect_no_frame(weak!(slot, move |player| show_notice(
            &slot,
            player.open_action()
        )));
        slot.append(&player);
        player
    });
    // The player outlives recycling, so set the actions for the new event.
    player.set_enlarge_action(enlarge_action);
    player.set_open_action(open_action);
    let metrics = crate::appearance::metrics();
    player.set_bounds(Some((metrics.image_max_w, metrics.image_max_h)));
    remove_notice(slot);
    show_only(slot, player.upcast_ref());
    player.set_file(Some(file));
    player.play();
    slot.set_visible(true);
}

/// Length and size, as "0:42 · 12.3 MiB". Empty if the video has neither.
pub(crate) fn video_card_label(duration: Option<std::time::Duration>, size: Option<u64>) -> String {
    let parts: Vec<String> = [
        duration.map(crate::chat::voice::waveform::elapsed_label),
        size.map(crate::matrix::format_size),
    ]
    .into_iter()
    .flatten()
    .collect();
    parts.join(" · ")
}

/// Fills the inline image box at the video's aspect; 16:9 before the first frame.
pub(crate) fn player_size(width: i32, height: i32) -> (i32, i32) {
    let metrics = crate::appearance::metrics();
    crate::player::state::fill_box(width, height, metrics.image_max_w, metrics.image_max_h)
}

/// Only the height is a size request, so a narrow pane still shrinks the player.
pub(crate) fn fit_in(frame: &adw::Clamp, widget: &impl IsA<gtk::Widget>, width: i32, height: i32) {
    let (width, height) = player_size(width, height);
    frame.set_maximum_size(width);
    frame.set_tightening_threshold(width);
    widget.set_size_request(-1, height);
}

/// Empty paintable the size of the player, so the card keeps its size without a poster.
pub(crate) fn placeholder(width: i32, height: i32) -> gdk::Paintable {
    let (width, height) = player_size(width, height);
    gdk::Paintable::new_empty(width, height)
}

pub(crate) fn fit_paintable(
    frame: &adw::Clamp,
    widget: &impl IsA<gtk::Widget>,
    paintable: &gdk::Paintable,
) {
    fit_in(
        frame,
        widget,
        paintable.intrinsic_width(),
        paintable.intrinsic_height(),
    );
}

/// Adds at most one notice per slot.
pub(crate) fn show_notice(slot: &gtk::Box, open_action: Option<&'static str>) {
    if notice(slot).is_some() {
        return;
    }
    let text = if open_action.is_some() {
        gettextrs::gettext(
            "Breve can't show a preview of this video. Open it in another app to watch it.",
        )
    } else {
        gettextrs::gettext(
            "Breve can't show a preview of this video. Open the link in a web browser to watch it.",
        )
    };
    let label = gtk::Label::new(Some(&text));
    label.set_wrap(true);
    label.set_xalign(0.0);
    label.add_css_class("dim-label");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
    card.set_widget_name(NOTICE);
    card.set_margin_top(4);
    card.append(&label);
    if let Some(action) = open_action {
        let button = gtk::Button::with_label(&gettextrs::gettext("Open in Another App"));
        button.set_action_name(Some(action));
        button.set_halign(gtk::Align::Start);
        card.append(&button);
    }
    slot.append(&card);
}

fn notice(slot: &gtk::Box) -> Option<gtk::Widget> {
    let mut child = slot.first_child();
    while let Some(widget) = child {
        if widget.widget_name() == NOTICE {
            return Some(widget);
        }
        child = widget.next_sibling();
    }
    None
}

fn remove_notice(slot: &gtk::Box) {
    if let Some(widget) = notice(slot) {
        slot.remove(&widget);
    }
}

/// Controls only, kept in view, with no image to frame. Built on first play.
pub(crate) fn play_audio(slot: &gtk::Box, player: &OnceCell<gtk::MediaControls>, file: &gio::File) {
    let controls = player.get_or_init(|| {
        let controls = gtk::MediaControls::new(None::<&gtk::MediaStream>);
        slot.append(&controls);
        controls
    });
    show_only(slot, controls.upcast_ref());
    stop_audio(player);
    let stream = crate::support::audio_stream::AudioStream::for_file(file);
    controls.set_media_stream(Some(&stream));
    stream.play();
    slot.set_visible(true);
}

pub(super) fn show_only(slot: &gtk::Box, shown: &gtk::Widget) {
    let mut child = slot.first_child();
    while let Some(widget) = child {
        widget.set_visible(&widget == shown);
        child = widget.next_sibling();
    }
}

pub(crate) fn stop(slot: &gtk::Box, player: &OnceCell<Player>) {
    if let Some(player) = player.get() {
        player.set_file(None);
    }
    remove_notice(slot);
    slot.set_visible(false);
}

pub(crate) fn stop_audio(player: &OnceCell<gtk::MediaControls>) {
    let Some(controls) = player.get() else {
        return;
    };
    if let Some(stream) = controls
        .media_stream()
        .and_downcast::<crate::support::audio_stream::AudioStream>()
    {
        controls.set_media_stream(None::<&gtk::MediaStream>);
        crate::support::media::retire(stream);
    }
}

#[cfg(test)]
mod card_tests {
    use std::time::Duration;

    use super::video_card_label;

    #[test]
    fn card_says_length_and_size() {
        assert_eq!(
            video_card_label(Some(Duration::from_secs(42)), Some(1_536)),
            "0:42 · 1.5\u{a0}KiB"
        );
        assert_eq!(
            video_card_label(Some(Duration::from_secs(125)), None),
            "2:05"
        );
        assert_eq!(video_card_label(None, None), "");
    }
}
