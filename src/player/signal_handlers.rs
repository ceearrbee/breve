//! Signal handlers of the player: clicks, the bar, the pointer, keys and the stream.

use std::time::Instant;

use adw::subclass::prelude::*;
use gtk::gdk;
use gtk::prelude::*;

use super::controls::Controls;
use super::Player;

/// A click toggles play. A double click opens the viewer, or toggles again without one.
pub(super) fn picture(player: &Player, offload: &gtk::GraphicsOffload) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    click.connect_pressed(weak!(player, move |click, presses, _, _| {
        click.set_state(gtk::EventSequenceState::Claimed);
        player.grab_focus();
        let action = player.enlarge_action();
        match (presses, action) {
            (2, Some(action)) => {
                let _ = player.activate_action(&action, None);
            }
            (1 | 2, _) => player.toggle(),
            _ => {}
        }
    }));
    offload.add_controller(click);
}

pub(super) fn bar(player: &Player, controls: &Controls) {
    controls
        .play
        .connect_clicked(weak!(player, move |_| player.toggle()));
    controls.seek.connect_change_value(glib::clone!(
        #[weak]
        player,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, _, value| {
            if let Some(stream) = player.stream() {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "the scale holds µs of the stream"
                )]
                stream.seek(value.max(0.0) as i64);
            }
            glib::Propagation::Proceed
        }
    ));
    controls
        .sound_off
        .connect_clicked(weak!(player, move |button| player.set_muted(button.is_active())));
    controls.level.connect_change_value(glib::clone!(
        #[weak]
        player,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, _, value| {
            player.set_volume(value);
            glib::Propagation::Proceed
        }
    ));
    controls
        .sound
        .connect_active_notify(weak!(player, move |_| player.imp().update_controls()));
    let focus = gtk::EventControllerFocus::new();
    focus.connect_contains_focus_notify(weak!(player, move |focus| {
        player.imp().bar_focus.set(focus.contains_focus());
        player.imp().update_controls();
    }));
    controls.bar.add_controller(focus);
}

pub(super) fn pointer_and_keys(player: &Player) {
    let motion = gtk::EventControllerMotion::new();
    let moved = weak!(player, move |_: &gtk::EventControllerMotion,
                                    _: f64,
                                    _: f64| {
        player.imp().motion.set(Some(Instant::now()));
        player.imp().update_controls();
    });
    motion.connect_enter(moved.clone());
    motion.connect_motion(moved);
    motion.connect_leave(weak!(player, move |_| {
        player.imp().motion.set(None);
        player.imp().update_controls();
    }));
    player.add_controller(motion);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        player,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, modifiers| {
            if modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            player.imp().key(key)
        }
    ));
    player.add_controller(keys);
}

/// Follows `stream` for the bar, size and a missing video frame. A retired stream still sends
/// signals. Each handler acts only while `stream` is the current one.
pub(super) fn stream(player: &Player, stream: &gtk::MediaFile) {
    let owned = |player: &Player, stream: &gtk::MediaFile| player.imp().owns(stream);
    let refresh = weak!(player, move |stream: &gtk::MediaFile| {
        if owned(&player, stream) {
            player.imp().refresh();
        }
    });
    stream.connect_playing_notify(refresh.clone());
    stream.connect_duration_notify(refresh);
    stream.connect_timestamp_notify(weak!(player, move |stream| {
        if owned(&player, stream) {
            player.imp().refresh();
            player
                .imp()
                .check_video_frame(stream.upcast_ref(), stream.timestamp());
        }
    }));
    stream.connect_prepared_notify(weak!(player, move |stream| {
        stream.set_loop(super::state::loops(stream.duration(), stream.has_audio()));
        if owned(&player, stream) {
            let touched = player.imp().sound_touched.get();
            if stream.is_prepared()
                && super::state::sound_on_at_prepare(stream.has_video(), touched)
            {
                stream.set_muted(false);
            }
            player.imp().refresh();
        }
    }));
    // A video shorter than the wait ends first.
    stream.connect_ended_notify(weak!(player, move |stream| {
        if !owned(&player, stream) {
            return;
        }
        if stream.is_ended() {
            player
                .imp()
                .check_video_frame(stream.upcast_ref(), super::state::NO_FRAME_AFTER);
        }
        player.imp().refresh();
    }));
    stream.connect_error_notify(weak!(player, move |stream| {
        if stream.error().is_some() && owned(&player, stream) {
            tracing::debug!("video stream failed");
            if !player.imp().no_frame_reported.replace(true) {
                player.emit_by_name::<()>("no-frame", &[]);
            }
        }
    }));
    stream.connect_invalidate_size(weak!(player, move |stream| {
        if owned(&player, stream) {
            player.queue_resize();
        }
    }));
}
