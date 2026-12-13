//! Add, change and remove a widget. Room writes use the legacy event type, removal empty content.
//! Room widgets need the state event's power level, while a widget of your own is account data.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::{Place, RoomWidgetsView};
use crate::matrix::{normalize_url, template_url, RoomWidget, TemplateFields, UrlProblem};

const DEFAULT_TYPE: &str = "m.custom";

mod imp {
    use adw::prelude::*;
    use adw::subclass::prelude::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/widget_form.ui")]
    pub struct WidgetForm {
        #[template_child]
        pub form_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub form_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub cancel: TemplateChild<gtk::Button>,
        #[template_child]
        pub save: TemplateChild<gtk::Button>,
        #[template_child]
        pub name_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub url_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub scope_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub problem: TemplateChild<gtk::Label>,
    }

    impl std::fmt::Debug for WidgetForm {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("WidgetForm").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for WidgetForm {
        const NAME: &'static str = "WidgetForm";
        type Type = super::WidgetForm;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for WidgetForm {
        fn constructed(&self) {
            self.parent_constructed();
            self.url_row
                .set_input_hints(crate::support::widgets::IDENTIFIER);
        }
    }
    impl WidgetImpl for WidgetForm {}
    impl AdwDialogImpl for WidgetForm {}
}

glib::wrapper! {
    pub struct WidgetForm(ObjectSubclass<imp::WidgetForm>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

pub(crate) fn present_form(view: &RoomWidgetsView, existing: Option<(&RoomWidget, Place)>) {
    let place = existing.map(|(_, place)| place);
    let existing = existing.map(|(widget, _)| widget);
    let dialog: WidgetForm = glib::Object::new();
    let title = if existing.is_some() {
        gettextrs::gettext("Edit Widget")
    } else {
        gettextrs::gettext("Add Widget")
    };
    dialog.set_title(&title);
    let imp = dialog.imp();
    imp.form_title.set_title(&title);
    imp.form_title.set_subtitle(&view.imp().room_name.borrow());
    crate::support::dialog::close_on_ctrl_w(&dialog);
    let (name_row, url_row, problem) = (imp.name_row.get(), imp.url_row.get(), imp.problem.get());
    if let Some(widget) = existing {
        name_row.set_text(&widget.name);
        url_row.set_text(&widget.url);
    }
    let target = Target::of(place, view.imp().can_manage.get());
    let scope = imp.scope_row.get();
    scope.set_visible(target == Target::Ask);
    let group = imp.form_group.get();
    group.set_description(Some(&reach(target, scope.selected())));
    scope.connect_selected_notify(weak!(group, move |scope| group
        .set_description(Some(&reach(target, scope.selected())))));
    // The type is protocol data. A change keeps it and a new widget is custom.
    let widget_type = existing.map_or_else(|| DEFAULT_TYPE.to_owned(), |w| w.widget_type.clone());

    imp.cancel.connect_clicked(weak!(dialog, move |_| {
        dialog.close();
    }));

    let state_key = existing.map_or_else(
        || glib::uuid_string_random().to_string(),
        |widget| widget.state_key.clone(),
    );
    imp.save.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[weak]
        dialog,
        #[weak]
        name_row,
        #[weak]
        url_row,
        #[weak]
        problem,
        #[weak]
        scope,
        move |_| {
            let url = url_row.text().trim().to_owned();
            if let Err(refused) = check_url(&url) {
                problem.set_label(&gettextrs::gettext(refused.message()));
                problem.set_visible(true);
                return;
            }
            let name = name_row.text().trim().to_owned();
            let account = target.is_account(scope.selected());
            dialog.close();
            view.save_widget(&state_key, &url, &name, &widget_type, account);
        }
    ));

    dialog.present(Some(view));
}

// Position of "All your rooms" in `scope_row` of `widget_form.blp`.
const ALL_ROOMS: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    // A new widget, for a user with the room power. The form asks where it goes.
    Ask,
    Room,
    Account,
}

impl Target {
    // Without the room power only the account takes a new widget.
    fn of(place: Option<Place>, can_manage: bool) -> Self {
        match place {
            Some(Place::Room { .. }) => Self::Room,
            None if can_manage => Self::Ask,
            Some(Place::Account) | None => Self::Account,
        }
    }

    // `selected` is the position in the choice.
    fn is_account(self, selected: u32) -> bool {
        match self {
            Self::Ask => selected == ALL_ROOMS,
            Self::Room => false,
            Self::Account => true,
        }
    }
}

fn reach(target: Target, selected: u32) -> String {
    if target.is_account(selected) {
        gettextrs::gettext(
            "Must use a secure (https) address. Only you can see this widget across your rooms.",
        )
    } else {
        gettextrs::gettext("Must use a secure (https) address. Visible to everyone in this room.")
    }
}

fn remove_body(place: Place) -> String {
    match place {
        Place::Account => {
            gettextrs::gettext("This removes the widget from all your rooms, for you only.")
        }
        Place::Room { .. } => {
            gettextrs::gettext("This removes the widget for everybody in the room.")
        }
    }
}

/// Room state applies to everyone, account data only to the user.
pub(crate) fn confirm_remove(view: &RoomWidgetsView, widget: &RoomWidget, place: Place) {
    let heading = gettextrs::gettext("Remove {}?").replace("{}", &widget.name);
    let state_key = widget.state_key.clone();
    crate::support::widgets::confirm(
        view,
        &heading,
        &remove_body(place),
        &gettextrs::gettext("Remove"),
        weak!(view, move || view.remove_widget(&state_key, place)),
    );
}

// The user types a template. The placeholders get the external values first.
fn check_url(raw: &str) -> Result<(), UrlProblem> {
    if raw.is_empty() {
        return Err(UrlProblem::Malformed);
    }
    let fields = TemplateFields::external("w", "!room:example.org", "light", "en");
    let filled = template_url(raw, &fields)?;
    normalize_url(&filled).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_form_refuses_insecure_url() {
        skip_without_gtk!();
        let window = adw::Window::new();
        let view = RoomWidgetsView::default();
        window.set_content(Some(&view));
        present_form(&view, None);
        let form = window
            .visible_dialog()
            .and_downcast::<WidgetForm>()
            .expect("the form shows");
        let imp = form.imp();
        assert_eq!(form.title(), "Add Widget");
        imp.url_row.set_text("http://call.example.org/");
        imp.save.emit_clicked();
        assert!(imp.problem.get_visible());
        assert!(window.visible_dialog().is_some(), "the form stays");
        window.destroy();
    }

    #[test]
    fn removal_says_who_loses_widget() {
        assert!(remove_body(Place::Account).contains("for you only"));
        assert!(remove_body(Place::Room { pinned: true }).contains("everybody"));
    }

    #[test]
    fn powerless_member_adds_to_account() {
        assert_eq!(Target::of(None, false), Target::Account);
        assert_eq!(Target::of(None, true), Target::Ask);
        assert_eq!(Target::of(Some(Place::Account), true), Target::Account);
        assert_eq!(
            Target::of(Some(Place::Room { pinned: false }), true),
            Target::Room
        );
        assert!(Target::Account.is_account(0));
        assert!(!Target::Room.is_account(ALL_ROOMS));
        assert!(Target::Ask.is_account(ALL_ROOMS));
        assert!(!Target::Ask.is_account(0));
        assert!(reach(Target::Account, 0).contains("Only you"));
        assert!(reach(Target::Ask, 0).contains("everyone in this room"));
        assert!(reach(Target::Ask, ALL_ROOMS).contains("Only you"));
    }

    #[test]
    fn no_room_power_hides_choice() {
        skip_without_gtk!();
        let window = adw::Window::new();
        let view = RoomWidgetsView::default();
        window.set_content(Some(&view));
        present_form(&view, None);
        let form = window
            .visible_dialog()
            .and_downcast::<WidgetForm>()
            .expect("the form shows");
        assert!(!form.imp().scope_row.is_visible());
        assert!(form
            .imp()
            .form_group
            .description()
            .is_some_and(|text| text.contains("Only you")));
        window.destroy();
    }

    #[test]
    fn new_widget_asks_destination() {
        skip_without_gtk!();
        let window = adw::Window::new();
        let view = RoomWidgetsView::default();
        view.imp().can_manage.set(true);
        window.set_content(Some(&view));
        present_form(&view, None);
        let form = window
            .visible_dialog()
            .and_downcast::<WidgetForm>()
            .expect("the form shows");
        let scope = &form.imp().scope_row;
        assert!(scope.get_visible(), "room choice shows");
        let model = scope.model().and_downcast::<gtk::StringList>();
        assert_eq!(
            model.and_then(|list| list.string(ALL_ROOMS)).as_deref(),
            Some("All your rooms")
        );
        window.destroy();
    }

    #[test]
    fn check_url_refuses_bad_input() {
        assert!(check_url("https://call.example.org/?r=$matrix_room_id").is_ok());
        assert_eq!(
            check_url("http://call.example.org/"),
            Err(UrlProblem::Insecure)
        );
        assert_eq!(check_url("javascript:alert(1)"), Err(UrlProblem::Dangerous));
        assert_eq!(check_url(""), Err(UrlProblem::Malformed));
    }
}
