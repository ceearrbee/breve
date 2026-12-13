use super::*;
use crate::support::surfaces::catalog::CATALOG;

#[gtk::test]
fn surface_without_window_explains_refusal() {
    skip_without_gtk!();
    let _app = crate::test_support::registered_app();
    for surface in CATALOG {
        let outcome = surface.steps.iter().try_for_each(|step| run(*step, &[]));
        match outcome {
            Err(why) => assert!(!why.trim().is_empty(), "{} gave no reason", surface.id),
            Ok(()) => panic!("{} opened with no window", surface.id),
        }
    }
}

#[gtk::test]
fn app_action_runs_on_application() {
    skip_without_gtk!();
    let app = crate::test_support::registered_app();
    let ran = std::rc::Rc::new(std::cell::Cell::new(None::<String>));
    let action = gio::SimpleAction::new("show-around", Some(glib::VariantTy::STRING));
    action.connect_activate(glib::clone!(
        #[strong]
        ran,
        move |_, target| ran.set(target.and_then(|t| t.str().map(str::to_owned)))
    ));
    app.add_action(&action);
    run(Step::AppWith("show-around", "home"), &[]).unwrap();
    assert_eq!(ran.take().as_deref(), Some("home"));
    let missing = run(Step::App("about"), &[]).unwrap_err();
    assert!(missing.contains("app.about"), "{missing}");
}

#[gtk::test]
fn menu_step_uses_builder_id() {
    skip_without_gtk!();
    let builder = gtk::Builder::from_string(
        r#"<interface>
          <object class="GtkWindow" id="window">
            <child>
              <object class="GtkMenuButton" id="main_menu_button">
                <property name="popover">
                  <object class="GtkPopover" id="popover">
                    <child><object class="GtkLabel"><property name="label">Inside</property></object></child>
                  </object>
                </property>
              </object>
            </child>
          </object>
        </interface>"#,
    );
    let window: gtk::Window = builder.object("window").unwrap();
    let popover: gtk::Popover = builder.object("popover").unwrap();
    window.present();
    crate::test_support::pump_until(|| window.is_mapped());
    let absent = run(Step::Menu("no_such_button"), &[]).unwrap_err();
    assert!(absent.contains("no_such_button"), "{absent}");
    run(Step::Menu("main_menu_button"), &[]).unwrap();
    assert!(crate::test_support::pump_until(|| popover.is_visible()));
    window.destroy();
}

#[gtk::test]
fn page_step_uses_icon() {
    skip_without_gtk!();
    let shell = crate::dialogs::sidebar_window::build("Test");
    let first = gtk::Label::new(Some("First"));
    let second = gtk::Label::new(Some("Second"));
    shell.add_page(&first, "One", "avatar-default-symbolic");
    shell.add_page(&second, "Two", "computer-symbolic");
    shell.refresh_sidebar();
    shell.window.present();
    crate::test_support::pump_until(|| shell.window.is_mapped());
    run(Step::Page("AdwWindow", "computer-symbolic"), &[]).unwrap();
    crate::test_support::pump();
    assert_eq!(
        shell.stack.visible_child().as_ref(),
        Some(second.upcast_ref::<gtk::Widget>())
    );
    assert!(run(Step::Page("AdwWindow", "no-such-icon"), &[]).is_err());
    shell.window.destroy();
}

// Another window kind with the same page icon (the pins list, the side panel) stays untouched.
#[gtk::test]
fn page_step_named_window() {
    skip_without_gtk!();
    let shell = crate::dialogs::sidebar_window::build("Test");
    let wanted = gtk::Label::new(Some("Wanted"));
    shell.add_page(
        &gtk::Label::new(Some("First")),
        "One",
        "avatar-default-symbolic",
    );
    shell.add_page(&wanted, "Two", "system-users-symbolic");
    shell.refresh_sidebar();
    shell.window.present();
    let decoy = gtk::Window::new();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.append(&gtk::Label::new(Some("A pin")));
    let activated = std::rc::Rc::new(std::cell::Cell::new(0));
    list.connect_row_activated(glib::clone!(
        #[strong]
        activated,
        move |_, _| activated.set(activated.get() + 1)
    ));
    let stack = adw::ViewStack::new();
    stack
        .add_titled(&gtk::Label::new(None), None, "Members")
        .set_icon_name(Some("system-users-symbolic"));
    column.append(&list);
    column.append(&stack);
    decoy.set_child(Some(&column));
    decoy.present();
    crate::test_support::pump_until(|| shell.window.is_mapped() && decoy.is_mapped());
    // The decoy is new and comes first, but it isn't the named kind.
    run(
        Step::Page("AdwWindow", "system-users-symbolic"),
        std::slice::from_ref(&shell.window.clone().upcast()),
    )
    .unwrap();
    crate::test_support::pump();
    assert_eq!(activated.get(), 0, "other window's row activated");
    assert_eq!(
        shell.stack.visible_child().as_ref(),
        Some(wanted.upcast_ref::<gtk::Widget>())
    );
    decoy.destroy();
    shell.window.destroy();
}

#[test]
fn second_request_waits_for_none() {
    let first = Busy::begin().expect("the first request");
    assert!(Busy::begin().is_none(), "two requests at once");
    drop(first);
    assert!(Busy::begin().is_some());
}

#[gtk::test]
fn new_window_before_old() {
    skip_without_gtk!();
    let old = gtk::Window::new();
    old.present();
    let new = gtk::Window::new();
    new.present();
    crate::test_support::pump_until(|| old.is_mapped() && new.is_mapped());
    let order = windows_in_front(std::slice::from_ref(&old));
    assert_eq!(order.first(), Some(&new));
    old.destroy();
    new.destroy();
}

#[test]
fn empty_surface_says_so() {
    let why = something_new(Vec::new()).unwrap_err();
    assert!(why.contains("Nothing new"), "{why}");
    assert_eq!(
        something_new(vec!["About".to_owned()]),
        Ok(vec!["About".to_owned()])
    );
}
