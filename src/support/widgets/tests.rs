use super::*;

#[test]
fn request_calls_back_after_drop() {
    let landed = std::rc::Rc::new(std::cell::Cell::new(""));
    for keep in [true, false] {
        let owner = glib::Object::new::<glib::Object>();
        let (then, gone) = (landed.clone(), landed.clone());
        after_request(
            &owner,
            async { 7 },
            move |_, value| then.set(if value == 7 { "then" } else { "?" }),
            move |value| gone.set(if value == 7 { "gone" } else { "?" }),
        );
        let owner = keep.then_some(owner);
        crate::test_support::pump();
        assert_eq!(landed.get(), if keep { "then" } else { "gone" });
        drop(owner);
    }
}

#[test]
fn only_secret_itself_leaves_clipboard() {
    assert!(still_the_secret(Ok(Some("EsTc key")), false, "EsTc key"));
    assert!(!still_the_secret(
        Ok(Some("something else")),
        true,
        "EsTc key"
    ));
    assert!(!still_the_secret(Ok(None), true, "EsTc key"));
}

#[test]
fn failed_read_clears_own_clipboard() {
    assert!(still_the_secret(Err(()), true, "EsTc key"));
    assert!(!still_the_secret(Err(()), false, "EsTc key"));
}

#[test]
fn held_value_lives_until_close() {
    if !crate::test_support::gtk_init_or_skip() {
        return;
    }
    let value = std::rc::Rc::new(());
    let window = gtk::Window::new();
    window.present();
    hold_while_open(&window, value.clone());
    assert_eq!(std::rc::Rc::strong_count(&value), 2);
    window.close();
    assert_eq!(std::rc::Rc::strong_count(&value), 1);
}

// A hide only unmaps a `GtkWindow`. It stays realized; `unrealize` doesn't fire and the
// value lives through a hide and a show.
#[test]
fn held_value_survives_hide() {
    skip_without_gtk!();
    let value = std::rc::Rc::new(());
    let weak = std::rc::Rc::downgrade(&value);
    let window = gtk::Window::new();
    hold_while_open(&window, value);
    window.present();
    crate::test_support::pump();
    window.set_visible(false);
    crate::test_support::pump();
    assert!(weak.upgrade().is_some(), "hide keeps value");
    window.present();
    crate::test_support::pump();
    assert!(weak.upgrade().is_some(), "show keeps value");
    window.close();
    crate::test_support::pump();
    assert!(weak.upgrade().is_none(), "close drops value");
}

// A hide keeps the window open, so only the close runs the callback, and only once.
#[test]
fn close_callback_runs_once_after_close() {
    skip_without_gtk!();
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let window = gtk::Window::new();
    let seen = calls.clone();
    on_close(&window, move || seen.set(seen.get() + 1));
    window.present();
    crate::test_support::pump();
    window.set_visible(false);
    crate::test_support::pump();
    assert_eq!(calls.get(), 0, "hide is no close");
    window.present();
    crate::test_support::pump();
    window.close();
    crate::test_support::pump();
    window.present();
    crate::test_support::pump();
    window.close();
    crate::test_support::pump();
    assert_eq!(calls.get(), 1);
}

#[test]
fn window_hold_released_on_close() {
    skip_without_gtk!();
    let window = gtk::Window::new();
    let value = std::rc::Rc::new(window.clone());
    let weak = std::rc::Rc::downgrade(&value);
    hold_while_open(&window, value);
    window.present();
    crate::test_support::pump();
    window.close();
    drop(window);
    crate::test_support::pump();
    assert!(weak.upgrade().is_none(), "close breaks cycle");
}

// A menu item activates after `closed`. The parent must still hold the popover
// then and lose it only later.
#[test]
fn closed_popover_reaches_parent_actions() {
    skip_without_gtk!();
    let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let group = gtk::gio::SimpleActionGroup::new();
    group.add_action(&gtk::gio::SimpleAction::new("probe", None));
    parent.insert_action_group("row", Some(&group));
    let item = gtk::Button::new();
    let popover = gtk::Popover::builder().child(&item).build();
    popover.set_parent(&parent);
    unparent_when_closed(&popover);

    popover.emit_by_name::<()>("closed", &[]);
    assert!(
        item.activate_action("row.probe", None).is_ok(),
        "item reaches row action"
    );

    let context = glib::MainContext::default();
    while context.iteration(false) {}
    assert!(popover.parent().is_none(), "popover has no parent");
}

// An action that rebuilds the list drops the anchor of a closed menu
// before the deferred unparent runs, and the idle must not touch a freed parent.
#[test]
fn closed_popover_releases_dropped_anchor() {
    skip_without_gtk!();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let tile = gtk::ToggleButton::new();
    list.append(&tile);
    let popover = gtk::PopoverMenu::from_model(None::<&gtk::gio::MenuModel>);
    popover.set_parent(&tile);
    unparent_when_closed(&popover);
    let weak_tile = tile.downgrade();
    drop(tile);

    popover.emit_by_name::<()>("closed", &[]);
    empty_box(&list);

    assert!(weak_tile.upgrade().is_none(), "tile freed");
    assert!(popover.parent().is_none(), "popover left anchor");
    let context = glib::MainContext::default();
    while context.iteration(false) {}
    assert!(popover.parent().is_none());
}

// An open menu whose anchor goes never emits `closed`.
#[test]
fn open_popover_releases_dropped_anchor() {
    skip_without_gtk!();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let tile = gtk::ToggleButton::new();
    list.append(&tile);
    let popover = gtk::Popover::new();
    popover.set_parent(&tile);
    unparent_when_closed(&popover);
    drop(tile);

    empty_box(&list);

    assert!(popover.parent().is_none());
}

#[test]
fn only_ctrl_w_closes_window() {
    let control = gdk::ModifierType::CONTROL_MASK;
    assert!(closes_the_window(gdk::Key::w, control));
    // A layout that needs Shift for the letter still means Ctrl+W.
    assert!(closes_the_window(
        gdk::Key::W,
        control | gdk::ModifierType::SHIFT_MASK
    ));
    assert!(!closes_the_window(gdk::Key::w, gdk::ModifierType::empty()));
    assert!(!closes_the_window(gdk::Key::t, control));
    // Alt+Ctrl+W and Super+Ctrl+W are the desktop's to define.
    assert!(!closes_the_window(
        gdk::Key::w,
        control | gdk::ModifierType::ALT_MASK
    ));
    assert!(!closes_the_window(
        gdk::Key::w,
        control | gdk::ModifierType::SUPER_MASK
    ));
}

#[test]
fn only_bare_escape_dismisses_window() {
    let none = gdk::ModifierType::empty();
    assert!(dismisses_the_window(gdk::Key::Escape, none));
    // A lock key is not a modifier the user chose.
    assert!(dismisses_the_window(
        gdk::Key::Escape,
        gdk::ModifierType::LOCK_MASK
    ));
    assert!(!dismisses_the_window(gdk::Key::w, none));
    // A modified Escape is the desktop's to define.
    for modifier in [
        gdk::ModifierType::CONTROL_MASK,
        gdk::ModifierType::ALT_MASK,
        gdk::ModifierType::SUPER_MASK,
    ] {
        assert!(!dismisses_the_window(gdk::Key::Escape, modifier));
    }
}

#[test]
fn escape_bubbles_ctrl_w_captures() {
    skip_without_gtk!();
    let window = gtk::Window::new();
    close_on_ctrl_w(&window);
    close_on_escape(&window);

    let phases: Vec<gtk::PropagationPhase> = window
        .observe_controllers()
        .into_iter()
        .filter_map(Result::ok)
        .filter_map(|c| c.downcast::<gtk::EventControllerKey>().ok())
        .map(|c| c.propagation_phase())
        .collect();
    assert!(phases.contains(&gtk::PropagationPhase::Capture));
    assert!(phases.contains(&gtk::PropagationPhase::Bubble));
}

#[test]
fn activation_keys_return_space() {
    assert!(activates_the_control(gdk::Key::Return));
    assert!(activates_the_control(gdk::Key::KP_Enter));
    assert!(activates_the_control(gdk::Key::space));
    assert!(!activates_the_control(gdk::Key::a));
    assert!(!activates_the_control(gdk::Key::Escape));
    assert!(!activates_the_control(gdk::Key::Tab));
}

#[test]
fn click_affordance_keyboard_reachable() {
    skip_without_gtk!();
    let picture = gtk::Picture::new();
    let fired = std::rc::Rc::new(std::cell::Cell::new(0));
    make_activatable(&picture, "Open the picture", {
        let fired = fired.clone();
        move || fired.set(fired.get() + 1)
    });

    assert!(picture.is_focusable(), "control focusable");
    assert_eq!(picture.accessible_role(), gtk::AccessibleRole::Button);
    let controllers: Vec<glib::GString> = picture
        .observe_controllers()
        .into_iter()
        .filter_map(Result::ok)
        .map(|c| c.type_().name().into())
        .collect();
    assert!(controllers.iter().any(|n| n == "GtkGestureClick"));
    assert!(controllers.iter().any(|n| n == "GtkEventControllerKey"));
}

#[test]
fn walk_finds_nested_widget() {
    skip_without_gtk!();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let middle = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let target = gtk::Label::new(Some("deep"));
    middle.append(&target);
    root.append(&middle);

    let found: Option<gtk::Label> = descendant(root.upcast_ref());
    assert_eq!(
        found.as_ref().map(gtk::prelude::WidgetExt::widget_name),
        Some(target.widget_name())
    );
    let self_found: Option<gtk::Box> = descendant(root.upcast_ref());
    assert!(self_found.is_some());
    let missing: Option<gtk::Picture> = descendant(root.upcast_ref());
    assert!(missing.is_none());
}

#[test]
fn toast_finds_overlay_either_side() {
    skip_without_gtk!();
    // Above: the widget that failed is under the overlay.
    let overlay = adw::ToastOverlay::new();
    let deep = gtk::Button::new();
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.append(&deep);
    overlay.set_child(Some(&holder));
    toast_near(&deep, "it did not happen");

    // Below: a dialog holds its own overlay, and the caller has the dialog.
    let dialog = adw::Dialog::new();
    let inner = adw::ToastOverlay::new();
    inner.set_child(Some(&gtk::Label::new(Some("form"))));
    dialog.set_child(Some(&inner));
    toast_near(&dialog, "the room was not created");
    assert!(
        dialog
            .child()
            .and_then(|c| descendant::<adw::ToastOverlay>(&c))
            .is_some(),
        "dialog keeps own overlay"
    );

    // Neither: nothing to show it on must not panic.
    toast_near(&gtk::Label::new(Some("orphan")), "nowhere to say this");
}

#[test]
fn pending_work_releases_owner() {
    skip_without_gtk!();
    let owner = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let weak = owner.downgrade();
    let ran = std::rc::Rc::new(std::cell::Cell::new(false));
    when_ready(
        &owner,
        glib::timeout_future(std::time::Duration::from_millis(10)),
        {
            let ran = ran.clone();
            move |_, ()| ran.set(true)
        },
    );

    drop(owner);
    assert!(weak.upgrade().is_none(), "owner freed");

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
    while std::time::Instant::now() < deadline {
        crate::test_support::pump();
    }
    assert!(!ran.get(), "no callback after destroy");
}

#[test]
fn disposed_widget_unparents_popovers() {
    skip_without_gtk!();
    let host = adw::Bin::new();
    let content = gtk::Label::new(Some("row"));
    host.set_child(Some(&content));
    let menu = gtk::Popover::new();
    menu.set_parent(&host);
    assert!(host.last_child().is_some_and(|c| c.is::<gtk::Popover>()));

    unparent_popovers(&host);

    assert!(
        !host
            .observe_children()
            .into_iter()
            .filter_map(Result::ok)
            .any(|child| child.is::<gtk::Popover>()),
        "no parent after dispose"
    );
    assert_eq!(host.child().as_ref(), Some(content.upcast_ref()));
}

#[test]
fn loading_row_spins() {
    skip_without_gtk!();
    let row = loading_row();
    assert_eq!(row.title(), "Loading…");
}

#[test]
fn note_row_dimmed_inert() {
    skip_without_gtk!();
    let row = note_row("Nobody is waiting");
    assert_eq!(row.title(), "Nobody is waiting");
    assert!(row.has_css_class("dimmed"));
    assert!(!row.is_activatable());
}

#[test]
fn page_loads_once_on_select() {
    skip_without_gtk!();
    let stack = adw::ViewStack::new();
    let first = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let second = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.add(&first);
    stack.add(&second);

    let loads = std::rc::Rc::new(std::cell::Cell::new(0));
    load_on_first_selection(&stack, &second, {
        let loads = loads.clone();
        move || loads.set(loads.get() + 1)
    });
    assert_eq!(loads.get(), 0, "unselected page loaded");

    stack.set_visible_child(&second);
    assert_eq!(loads.get(), 1);
    stack.set_visible_child(&first);
    stack.set_visible_child(&second);
    assert_eq!(loads.get(), 1, "loaded twice");
}

#[test]
fn first_visible_page_loads_once() {
    skip_without_gtk!();
    let stack = adw::ViewStack::new();
    let first = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let second = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.add(&first);
    stack.add(&second);
    assert_eq!(stack.visible_child().as_ref(), Some(first.upcast_ref()));

    let loads = std::rc::Rc::new(std::cell::Cell::new(0));
    load_on_first_selection(&stack, &first, {
        let loads = loads.clone();
        move || loads.set(loads.get() + 1)
    });
    assert_eq!(loads.get(), 1, "visible page loads");
    stack.set_visible_child(&second);
    stack.set_visible_child(&first);
    assert_eq!(loads.get(), 1, "loaded twice");
}

#[test]
fn cleanup_runs_once_on_drop() {
    skip_without_gtk!();
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));

    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 0);
    on_destroy(&box_, {
        let runs = runs.clone();
        move || runs.set(runs.get() + 1)
    });
    assert_eq!(runs.get(), 0, "cleanup ran early");

    drop(box_);
    assert_eq!(runs.get(), 1, "cleanup on destroy");
}

#[test]
fn refocus_spares_claimed_focus() {
    skip_without_gtk!();
    let (first, second) = (gtk::Button::new(), gtk::Button::new());
    let both = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    both.append(&first);
    both.append(&second);
    let window = gtk::Window::builder().child(&both).build();
    window.present();
    crate::test_support::pump();
    assert!(first.grab_focus());
    first.set_sensitive(false);
    assert!(gtk::prelude::GtkWindowExt::focus(&window).is_none());
    first.set_sensitive(true);
    refocus(&first);
    assert!(first.is_focus());
    assert!(second.grab_focus());
    refocus(&first);
    assert!(second.is_focus());
}

#[test]
fn consent_runs_once_only() {
    skip_without_gtk!();
    let runs = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = runs.clone();
    let owned = String::from("moved");
    let dialog = confirm_dialog(
        "h",
        "",
        "Leave",
        adw::ResponseAppearance::Destructive,
        move || {
            drop(owned);
            counted.set(counted.get() + 1);
        },
    );
    dialog.emit_by_name::<()>("response", &[&"cancel"]);
    assert_eq!(runs.get(), 0, "cancel runs nothing");
    dialog.emit_by_name::<()>("response", &[&"confirm"]);
    dialog.emit_by_name::<()>("response", &[&"confirm"]);
    assert_eq!(runs.get(), 1);
}
