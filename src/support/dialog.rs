//! Close keys, widths and the form header shared by all dialogs ([`close_on_ctrl_w`], [`Form`]).

use adw::prelude::*;

pub(crate) const FORM_WIDTH: i32 = 460;
pub(crate) const BROWSER_WIDTH: i32 = 940;

/// Ctrl+W closes `dialog` like Escape. An alert gets its close response.
pub(crate) fn close_on_ctrl_w(dialog: &impl IsA<adw::Dialog>) {
    let close = gtk::ShortcutController::new();
    close.set_propagation_phase(gtk::PropagationPhase::Capture);
    let dialog = dialog.upcast_ref::<adw::Dialog>();
    let weak = dialog.downgrade();
    close.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("<Control>w"),
        Some(gtk::CallbackAction::new(move |_, _| {
            if let Some(dialog) = weak.upgrade() {
                dialog.close();
            }
            glib::Propagation::Stop
        })),
    ));
    dialog.add_controller(close);
}

/// Form dialog: Cancel at the header start, title and subtitle, action at the end. The action
/// is the default widget; Enter in an activating field runs it. It starts insensitive.
pub(crate) struct Form {
    pub(crate) dialog: adw::Dialog,
    pub(crate) title: adw::WindowTitle,
    pub(crate) cancel: gtk::Button,
    pub(crate) action: gtk::Button,
    pub(crate) toolbar: adw::ToolbarView,
}

impl Form {
    /// `subtitle` may be empty. `action` is the label of the button.
    pub(crate) fn new(title: &str, subtitle: &str, action: &str) -> Self {
        let dialog = adw::Dialog::builder()
            .title(title)
            .content_width(FORM_WIDTH)
            .build();
        let window_title = adw::WindowTitle::new(title, subtitle);
        let cancel = gtk::Button::with_mnemonic(&gettextrs::gettext("_Cancel"));
        let action = gtk::Button::builder()
            .label(action)
            .use_underline(true)
            .sensitive(false)
            .css_classes(["suggested-action"])
            .build();
        let header = adw::HeaderBar::builder()
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .title_widget(&window_title)
            .build();
        header.pack_start(&cancel);
        header.pack_end(&action);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        dialog.set_child(Some(&toolbar));
        dialog.set_default_widget(Some(&action));
        close_on_ctrl_w(&dialog);
        let form = Self {
            dialog,
            title: window_title,
            cancel,
            action,
            toolbar,
        };
        let weak = form.dialog.downgrade();
        form.cancel.connect_clicked(move |_| {
            if let Some(dialog) = weak.upgrade() {
                dialog.close();
            }
        });
        form
    }

    pub(crate) fn set_body(&self, body: &impl IsA<gtk::Widget>) {
        self.toolbar.set_content(Some(body));
    }

    /// For actions that lose data. Uses the destructive style, and Enter doesn't run it. Only a
    /// click or Space on the button does.
    pub(crate) fn set_destructive(&self) {
        self.action.remove_css_class("suggested-action");
        self.action.add_css_class("destructive-action");
        self.dialog.set_default_widget(None::<&gtk::Widget>);
    }

    pub(crate) fn enter_runs(&self) -> bool {
        self.dialog.default_widget().is_some()
    }
}

/// CSS class of the navigation view of a form that hosts pages (such as Crop).
pub(crate) const PAGE_HOST: &str = "page-host";
/// Tag of the first page (header and body) of a page-hosting form.
pub(crate) const FORM_PAGE: &str = "form";

impl Form {
    /// Moves the header and body into the first page of a navigation view. Crop then pushes a page
    /// of this dialog instead of a dialog over it. Call before the dialog shows.
    pub(crate) fn host_pages(&self) -> adw::NavigationView {
        self.dialog.set_child(None::<&gtk::Widget>);
        let first = adw::NavigationPage::builder()
            .tag(FORM_PAGE)
            .title(self.dialog.title())
            .child(&self.toolbar)
            .build();
        let pages = adw::NavigationView::new();
        pages.add_css_class(PAGE_HOST);
        pages.add(&first);
        self.dialog.set_child(Some(&pages));
        pages
    }
}

#[cfg(test)]
pub(crate) fn closes_on_ctrl_w(dialog: &impl IsA<adw::Dialog>) -> bool {
    let wanted: Option<glib::GString> =
        gtk::ShortcutTrigger::parse_string("<Control>w").map(|trigger| trigger.to_str());
    let controllers = dialog.upcast_ref::<adw::Dialog>().observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)
                .and_downcast::<gtk::ShortcutController>()
        })
        .any(|controller| {
            crate::support::list_model::items::<gtk::Shortcut>(&controller)
                .any(|shortcut| shortcut.trigger().map(|trigger| trigger.to_str()) == wanted)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_has_ctrl_w_shortcut() {
        skip_without_gtk!();
        // The list isn't ordered, so count the controllers that capture.
        let capturing = |dialog: &adw::Dialog| {
            let controllers = dialog.observe_controllers();
            (0..controllers.n_items())
                .filter_map(|index| {
                    controllers
                        .item(index)
                        .and_downcast::<gtk::ShortcutController>()
                })
                .filter(|added| added.propagation_phase() == gtk::PropagationPhase::Capture)
                .count()
        };
        let dialog = adw::Dialog::new();
        let before = capturing(&dialog);
        close_on_ctrl_w(&dialog);
        assert_eq!(capturing(&dialog), before + 1);
    }

    #[test]
    fn new_form_default_disabled() {
        skip_without_gtk!();
        let form = Form::new("New Room", "", "Create");
        assert_eq!(form.dialog.content_width(), FORM_WIDTH);
        assert!(!form.action.is_sensitive(), "disabled until valid");
        assert!(form.action.has_css_class("suggested-action"));
        assert_eq!(
            form.dialog.default_widget().as_ref(),
            Some(form.action.upcast_ref::<gtk::Widget>()),
            "Enter runs the action"
        );
        assert_eq!(form.title.title(), "New Room");
        assert_eq!(form.title.subtitle(), "");
    }

    #[test]
    fn destructive_form_ignores_enter() {
        skip_without_gtk!();
        let form = Form::new("Ban", "Room", "Ban");
        assert!(form.enter_runs());
        form.set_destructive();
        assert_eq!(form.dialog.default_widget(), None, "Enter does not ban");
        assert!(!form.enter_runs());
    }

    #[test]
    fn destructive_form_drops_accent() {
        skip_without_gtk!();
        let form = Form::new("Ban", "Room", "Ban");
        form.set_destructive();
        assert!(form.action.has_css_class("destructive-action"));
        assert!(!form.action.has_css_class("suggested-action"));
    }

    #[test]
    fn paged_form_first_page_header() {
        skip_without_gtk!();
        let form = Form::new("Send Picture", "", "Send");
        let nav = form.host_pages();
        assert!(nav.has_css_class(PAGE_HOST));
        assert_eq!(
            form.dialog.child().as_ref(),
            Some(nav.upcast_ref::<gtk::Widget>())
        );
        let first = nav.visible_page().expect("the first page");
        assert_eq!(first.tag().as_deref(), Some(FORM_PAGE));
        assert!(form.toolbar.is_ancestor(&first));
        assert_eq!(
            form.dialog.default_widget().as_ref(),
            Some(form.action.upcast_ref::<gtk::Widget>())
        );
    }
}
