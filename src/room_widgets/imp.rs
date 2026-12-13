use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::OwnedRoomId;

#[derive(Default, gtk::CompositeTemplate)]
#[template(resource = "/io/github/ceearrbee/Breve/room_widgets.ui")]
pub struct RoomWidgetsView {
    #[template_child]
    pub widgets_stack: TemplateChild<gtk::Stack>,
    #[template_child]
    pub widgets_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub empty_page: TemplateChild<adw::StatusPage>,
    #[template_child]
    pub widgets_retry: TemplateChild<gtk::Button>,
    #[template_child]
    pub account_heading: TemplateChild<gtk::Label>,
    #[template_child]
    pub account_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub add_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub empty_add_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub manage_integrations_button: TemplateChild<gtk::Button>,
    pub(crate) manager: RefCell<Option<crate::matrix::integrations::discovery::Manager>>,
    /// Kept as the room ID rather than a "loaded" flag, so a room reset refreshes the panel.
    pub(crate) room_id: RefCell<Option<OwnedRoomId>>,
    pub(crate) room: RefCell<Option<matrix_sdk::Room>>,
    pub(crate) room_name: RefCell<String>,
    pub(crate) can_manage: Cell<bool>,
    pub(crate) can_edit_layout: Cell<bool>,
    pub(crate) layout: RefCell<crate::matrix::WidgetLayout>,
    pub(crate) pinned_count: Cell<usize>,
    /// Encrypted rooms get an extra consent sentence. A widget is outside the encryption.
    pub(crate) encrypted: Cell<bool>,
    pub(crate) refresh_gate: RefCell<super::RefreshGate>,
}

impl std::fmt::Debug for RoomWidgetsView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomWidgetsView").finish_non_exhaustive()
    }
}

#[glib::object_subclass]
impl ObjectSubclass for RoomWidgetsView {
    const NAME: &'static str = "RoomWidgetsView";
    type Type = super::RoomWidgetsView;
    type ParentType = adw::Bin;

    fn class_init(klass: &mut Self::Class) {
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for RoomWidgetsView {
    fn constructed(&self) {
        self.parent_constructed();
        let obj = self.obj();
        self.widgets_retry.connect_clicked(weak!(obj, move |_| {
            obj.imp().widgets_stack.set_visible_child_name("loading");
            obj.refresh();
        }));
        for button in [self.add_button.get(), self.empty_add_button.get()] {
            button.connect_clicked(weak!(obj, move |_| super::manage::present_form(&obj, None)));
        }
        self.manage_integrations_button
            .connect_clicked(weak!(obj, move |_| obj.manage_integrations()));
    }
}
impl WidgetImpl for RoomWidgetsView {}
impl BinImpl for RoomWidgetsView {}
