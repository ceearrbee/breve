//! Runs work that needs a widget's layout. An idle can fire before the first layout of a
//! just-mapped widget and read a size of zero. The frame clock ticks after each layout.

use std::cell::Cell;

use gtk::prelude::*;

/// Frames to wait for a size before dropping the work: about one second at 60 fps.
pub(crate) const MAX_FRAMES: u32 = 60;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Frame {
    Run,
    Wait,
    GiveUp,
}

/// The step of [`when_laid_out`] for one frame. Pure.
pub(crate) fn frame(ready: bool, frames: u32) -> Frame {
    if ready {
        Frame::Run
    } else if frames >= MAX_FRAMES {
        Frame::GiveUp
    } else {
        Frame::Wait
    }
}

/// Runs `then` on the first frame after layout where `ready` holds for `widget`. The work is
/// dropped if the widget isn't ready within [`MAX_FRAMES`].
pub(crate) fn when_laid_out<W: IsA<gtk::Widget>>(
    widget: &W,
    ready: impl Fn(&W) -> bool + 'static,
    then: impl FnOnce(&W) + 'static,
) {
    let then = Cell::new(Some(then));
    let frames = Cell::new(0u32);
    widget.add_tick_callback(move |widget, _| {
        frames.set(frames.get() + 1);
        match frame(ready(widget), frames.get()) {
            Frame::Run => {
                if let Some(then) = then.take() {
                    then(widget);
                }
                glib::ControlFlow::Break
            }
            Frame::Wait => glib::ControlFlow::Continue,
            Frame::GiveUp => glib::ControlFlow::Break,
        }
    });
}

pub(crate) fn has_size(widget: &impl IsA<gtk::Widget>) -> bool {
    widget.is_mapped() && widget.width() > 0 && widget.height() > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_runs_waits_gives_up() {
        assert_eq!(frame(true, 1), Frame::Run);
        assert_eq!(frame(true, MAX_FRAMES + 5), Frame::Run);
        assert_eq!(frame(false, 1), Frame::Wait);
        assert_eq!(frame(false, MAX_FRAMES - 1), Frame::Wait);
        assert_eq!(frame(false, MAX_FRAMES), Frame::GiveUp);
    }
}
