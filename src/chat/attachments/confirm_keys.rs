//! Enter-to-send for the attachment confirm dialog, from any widget, even a thumbnail.
//! Buttons and entries keep Enter. Multi-line fields follow the composer's send-on-Enter setting.

use super::super::helpers::should_send_on_enter;
use adw::prelude::*;
use gtk::gdk::{Key, ModifierType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnterAction {
    Send,
    NewLine,
    Ignore,
}

/// Kind of the focused widget, which decides who owns Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Focus {
    MultiLine,
    /// Single-line field. Its input method sees Enter first and the dialog leaves it alone.
    Entry,
    /// Button or popover content (menu, emoji chooser). Enter activates it.
    Button,
    /// Any other widget, such as a thumbnail, or none.
    Other,
}

pub(super) fn enter_action(
    key: Key,
    state: ModifierType,
    send_on_enter: bool,
    focus: Focus,
) -> EnterAction {
    if !matches!(key, Key::Return | Key::KP_Enter) {
        return EnterAction::Ignore;
    }
    // Alt and Super belong to window shortcuts, and lock keys are ignored.
    if super::super::helpers::has_window_modifier(state) {
        return EnterAction::Ignore;
    }
    let shift = state.contains(ModifierType::SHIFT_MASK);
    let ctrl = state.contains(ModifierType::CONTROL_MASK);
    match focus {
        Focus::MultiLine if should_send_on_enter(shift, ctrl, send_on_enter) => EnterAction::Send,
        Focus::MultiLine => EnterAction::NewLine,
        Focus::Entry if ctrl && !shift => EnterAction::Send,
        Focus::Button | Focus::Entry => EnterAction::Ignore,
        Focus::Other if shift => EnterAction::Ignore,
        Focus::Other => EnterAction::Send,
    }
}

fn focus_of(focus: Option<&gtk::Widget>) -> Focus {
    match focus {
        // Menu items and emoji aren't buttons, yet Enter on them must not send.
        Some(widget) if widget.ancestor(gtk::Popover::static_type()).is_some() => Focus::Button,
        // The Crop page has its own action.
        Some(widget) if on_crop_page(widget) => Focus::Button,
        Some(widget) if widget.is::<gtk::TextView>() => Focus::MultiLine,
        Some(widget) if widget.is::<gtk::Editable>() => Focus::Entry,
        Some(widget) if widget.is::<gtk::Button>() => Focus::Button,
        _ => Focus::Other,
    }
}

fn on_crop_page(widget: &gtk::Widget) -> bool {
    let mut at = widget.ancestor(adw::NavigationPage::static_type());
    while let Some(page) = at.and_downcast::<adw::NavigationPage>() {
        if page.tag().as_deref() == Some(crate::dialogs::crop::PAGE_TAG) {
            return true;
        }
        at = page
            .parent()
            .and_then(|parent| parent.ancestor(adw::NavigationPage::static_type()));
    }
    false
}

// Swallows the key even when `send` is insensitive.
fn handle_enter(
    focus: Option<&gtk::Widget>,
    send: &gtk::Button,
    key: Key,
    state: ModifierType,
) -> glib::Propagation {
    let action = enter_action(
        key,
        state,
        crate::settings::send_on_enter(),
        focus_of(focus),
    );
    if action != EnterAction::Send {
        return glib::Propagation::Proceed;
    }
    if send.is_sensitive() {
        send.emit_clicked();
    }
    glib::Propagation::Stop
}

/// A capture-phase controller sees Enter before the focused widget. `send` takes focus and the
/// first Enter after opening sends.
pub(super) fn arm(dialog: &adw::Dialog, send: &gtk::Button) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        send,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| handle_enter(dialog.focus().as_ref(), &send, key, state)
    ));
    dialog.add_controller(keys);
    dialog.set_focus(Some(send));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    const NONE: ModifierType = ModifierType::empty();
    const SHIFT: ModifierType = ModifierType::SHIFT_MASK;
    const CTRL: ModifierType = ModifierType::CONTROL_MASK;

    const ENTERS: [Key; 2] = [Key::Return, Key::KP_Enter];

    // Ctrl+Enter users have no field to type in, so one Enter after a paste must still send.
    #[test]
    fn enter_sends_from_thumbnail_always() {
        for key in ENTERS {
            for setting in [true, false] {
                assert_eq!(
                    enter_action(key, NONE, setting, Focus::Other),
                    EnterAction::Send
                );
                assert_eq!(
                    enter_action(key, CTRL, setting, Focus::Other),
                    EnterAction::Send
                );
            }
        }
    }

    #[test]
    fn shift_enter_thumbnail_no_send() {
        for key in ENTERS {
            assert_eq!(
                enter_action(key, SHIFT, true, Focus::Other),
                EnterAction::Ignore
            );
            assert_eq!(
                enter_action(key, SHIFT | CTRL, false, Focus::Other),
                EnterAction::Ignore
            );
        }
    }

    #[test]
    fn multi_line_follows_composer_rule() {
        for key in ENTERS {
            for shift in [false, true] {
                for ctrl in [false, true] {
                    for setting in [false, true] {
                        let mut state = NONE;
                        state.set(ModifierType::SHIFT_MASK, shift);
                        state.set(ModifierType::CONTROL_MASK, ctrl);
                        let expected = if should_send_on_enter(shift, ctrl, setting) {
                            EnterAction::Send
                        } else {
                            EnterAction::NewLine
                        };
                        assert_eq!(
                            enter_action(key, state, setting, Focus::MultiLine),
                            expected,
                            "shift {shift}, ctrl {ctrl}, send {setting}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn multiline_enter_sends_shift_breaks() {
        let enter = |state, setting| enter_action(Key::Return, state, setting, Focus::MultiLine);
        assert_eq!(enter(NONE, true), EnterAction::Send);
        assert_eq!(enter(SHIFT, true), EnterAction::NewLine);
        assert_eq!(enter(NONE, false), EnterAction::NewLine);
        assert_eq!(enter(CTRL, false), EnterAction::Send);
    }

    #[test]
    fn single_line_ignores_plain_enter() {
        for key in ENTERS {
            for setting in [true, false] {
                assert_eq!(
                    enter_action(key, NONE, setting, Focus::Entry),
                    EnterAction::Ignore
                );
                assert_eq!(
                    enter_action(key, SHIFT, setting, Focus::Entry),
                    EnterAction::Ignore
                );
                assert_eq!(
                    enter_action(key, CTRL, setting, Focus::Entry),
                    EnterAction::Send
                );
                assert_eq!(
                    enter_action(key, CTRL | SHIFT, setting, Focus::Entry),
                    EnterAction::Ignore
                );
            }
        }
    }

    #[test]
    fn button_focus_ignores_enter() {
        for key in ENTERS {
            for state in [NONE, SHIFT, CTRL] {
                for setting in [true, false] {
                    assert_eq!(
                        enter_action(key, state, setting, Focus::Button),
                        EnterAction::Ignore
                    );
                }
            }
        }
    }

    #[test]
    fn alt_and_super_enter_ignored() {
        for focus in [Focus::MultiLine, Focus::Entry, Focus::Button, Focus::Other] {
            for state in [
                ModifierType::ALT_MASK,
                ModifierType::SUPER_MASK,
                ModifierType::META_MASK,
                CTRL | ModifierType::ALT_MASK,
            ] {
                assert_eq!(
                    enter_action(Key::Return, state, true, focus),
                    EnterAction::Ignore,
                    "{state:?} on {focus:?}"
                );
            }
        }
    }

    // Caps Lock is part of every key state.
    #[test]
    fn lock_key_ignored_for_enter() {
        let locks = ModifierType::LOCK_MASK;
        assert_eq!(
            enter_action(Key::KP_Enter, locks, true, Focus::Other),
            EnterAction::Send
        );
        assert_eq!(
            enter_action(Key::Return, locks | SHIFT, true, Focus::MultiLine),
            EnterAction::NewLine
        );
    }

    #[test]
    fn another_key_is_ignored() {
        for key in [Key::Escape, Key::space, Key::Tab, Key::a, Key::ISO_Enter] {
            for focus in [Focus::MultiLine, Focus::Entry, Focus::Button, Focus::Other] {
                assert_eq!(
                    enter_action(key, CTRL, true, focus),
                    EnterAction::Ignore,
                    "{key:?} on {focus:?}"
                );
            }
        }
    }

    #[test]
    fn focus_kind_comes_from_widget() {
        skip_without_gtk!();
        let kind = |widget: &gtk::Widget| focus_of(Some(widget));
        assert_eq!(kind(gtk::TextView::new().upcast_ref()), Focus::MultiLine);
        assert_eq!(kind(gtk::Entry::new().upcast_ref()), Focus::Entry);
        // Focus inside an entry goes to its inner `Text`.
        assert_eq!(kind(gtk::Text::new().upcast_ref()), Focus::Entry);
        assert_eq!(kind(gtk::Button::new().upcast_ref()), Focus::Button);
        assert_eq!(kind(gtk::Label::new(None).upcast_ref()), Focus::Other);
        assert_eq!(
            kind(gtk::ScrolledWindow::new().upcast_ref()),
            Focus::Other,
            "thumbnail scroller"
        );
        assert_eq!(focus_of(None), Focus::Other);
    }

    #[test]
    fn enter_clicks_send_when_enabled() {
        skip_without_gtk!();
        let send = gtk::Button::with_label("Send");
        let clicks = Rc::new(Cell::new(0));
        send.connect_clicked({
            let clicks = Rc::clone(&clicks);
            move |_| clicks.set(clicks.get() + 1)
        });

        send.set_sensitive(true);
        let kept = handle_enter(None, &send, Key::Return, NONE);
        assert_eq!(kept, glib::Propagation::Stop);
        assert_eq!(clicks.get(), 1);

        let kept = handle_enter(None, &send, Key::Return, SHIFT);
        assert_eq!(kept, glib::Propagation::Proceed);
        assert_eq!(clicks.get(), 1);

        send.set_sensitive(false);
        let kept = handle_enter(None, &send, Key::KP_Enter, NONE);
        assert_eq!(kept, glib::Propagation::Stop);
        assert_eq!(clicks.get(), 1, "empty batch");
    }

    #[test]
    fn enter_on_button_not_send() {
        skip_without_gtk!();
        let send = gtk::Button::with_label("Send");
        send.set_sensitive(true);
        let clicks = Rc::new(Cell::new(0));
        send.connect_clicked({
            let clicks = Rc::clone(&clicks);
            move |_| clicks.set(clicks.get() + 1)
        });
        let remove = gtk::Button::new();
        let kept = handle_enter(Some(remove.upcast_ref()), &send, Key::Return, NONE);
        assert_eq!(kept, glib::Propagation::Proceed);
        assert_eq!(clicks.get(), 0);
    }

    #[test]
    fn arming_form_focuses_send_button() {
        skip_without_gtk!();
        let form = crate::support::dialog::Form::new("Send File", "", "Send");
        form.action.set_sensitive(true);
        let capturing = |dialog: &adw::Dialog| {
            let controllers = dialog.observe_controllers();
            (0..controllers.n_items())
                .filter_map(|index| {
                    controllers
                        .item(index)
                        .and_downcast::<gtk::EventControllerKey>()
                })
                .filter(|keys| keys.propagation_phase() == gtk::PropagationPhase::Capture)
                .count()
        };
        let before = capturing(&form.dialog);
        arm(&form.dialog, &form.action);
        assert_eq!(capturing(&form.dialog), before + 1);
        assert_eq!(
            form.dialog.focus().as_ref(),
            Some(form.action.upcast_ref::<gtk::Widget>()),
            "the first Enter sends"
        );
        assert_eq!(
            form.dialog.default_widget().as_ref(),
            Some(form.action.upcast_ref::<gtk::Widget>()),
            "Send is default"
        );
    }
}

#[cfg(test)]
mod popover_tests {
    use super::{focus_of, Focus};
    use adw::prelude::*;

    #[test]
    fn popover_item_counts_as_button() {
        skip_without_gtk!();
        let item = gtk::Label::new(Some("Copy"));
        let popover = gtk::Popover::new();
        popover.set_child(Some(&item));
        assert_eq!(focus_of(Some(item.upcast_ref())), Focus::Button);
        let thumbnail = gtk::Picture::new();
        assert_eq!(focus_of(Some(thumbnail.upcast_ref())), Focus::Other);
    }

    #[test]
    fn crop_page_widget_counts_as_button() {
        skip_without_gtk!();
        let area = gtk::DrawingArea::new();
        let _page = adw::NavigationPage::builder()
            .tag(crate::dialogs::crop::PAGE_TAG)
            .title("Crop Picture")
            .child(&area)
            .build();
        assert_eq!(focus_of(Some(area.upcast_ref())), Focus::Button);
    }
}
