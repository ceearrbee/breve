//! Row factory of the links list: image or web icon, URL, then site, sender and count.

use adw::prelude::*;
use gtk::{gdk, gio};

use super::item::LinkObject;
use crate::room_files::factory::FileRow;
use crate::room_files::{Action, RoomFilesView};
use crate::support::widgets::{keep_bindings, keep_parts, kept_parts, list_item, unbind_all};

const GROUP: &str = "link";

pub(super) fn list(view: &RoomFilesView) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(weak!(view, move |_, item| {
        let item = list_item(item);
        let row = FileRow::new();
        row.thumb.icon.set_icon_name(Some("web-browser-symbolic"));
        attach_menu(&view, row.root.upcast_ref(), item);
        item.set_child(Some(&row.root));
        keep_parts(item, row);
    }));
    factory.connect_bind(|_, item| {
        let item = list_item(item);
        let (Some(row), Some(link)) = (
            kept_parts::<FileRow>(item),
            item.item().and_downcast::<LinkObject>(),
        ) else {
            return;
        };
        let picture = &row.thumb.picture;
        row.name
            .set_label(&crate::support::chars::visible(&link.link().url));
        row.detail.set_label(&link.subtitle());
        link.find_thumbnail();
        let binding = link
            .bind_property("thumbnail", picture, "paintable")
            .sync_create()
            .build();
        let shows = link
            .bind_property("thumbnail", picture, "visible")
            .transform_to(|_, paintable: Option<gdk::Paintable>| Some(paintable.is_some()))
            .sync_create()
            .build();
        keep_bindings(item, vec![binding, shows]);
    });
    factory.connect_unbind(|_, item| unbind_all(list_item(item)));
    factory
}

fn model() -> gio::Menu {
    let menu = gio::Menu::new();
    let link = gio::Menu::new();
    link.append(Some(&gettextrs::gettext("_Open Link")), Some("link.open"));
    link.append(Some(&gettextrs::gettext("_Copy Link")), Some("link.copy"));
    menu.append_section(None, &link);
    let log = gio::Menu::new();
    log.append(
        Some(&gettextrs::gettext("Open in _Log")),
        Some("link.open-in-log"),
    );
    menu.append_section(None, &log);
    menu
}

fn actions(view: &RoomFilesView, link: &LinkObject) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();
    for name in ["open", "copy", "open-in-log"] {
        let action = gio::SimpleAction::new(name, None);
        let (view, link) = (view.downgrade(), link.clone());
        action.connect_activate(move |_, _| {
            let Some(view) = view.upgrade() else {
                return;
            };
            match name {
                "open" => crate::support::uri::open_link_from(&view, &link.link().url),
                "copy" => copy(&view, &link.link().url),
                _ => {
                    if let Some(share) = link.link().newest() {
                        super::detail::invoke(&view, Action::Jump, share, link.link());
                    }
                }
            }
        });
        group.add_action(&action);
    }
    group
}

pub(super) fn copy(view: &RoomFilesView, url: &str) {
    view.clipboard().set_text(url);
    crate::support::widgets::toast_near(view, &gettextrs::gettext("Link copied"));
}

// Resolves the link when the menu opens, as the row can be recycled.
fn attach_menu(view: &RoomFilesView, row: &gtk::Widget, item: &gtk::ListItem) {
    let (view, item) = (view.downgrade(), item.downgrade());
    let show = std::rc::Rc::new(move |row: &gtk::Widget, x: f64, y: f64| {
        let (Some(view), Some(link)) = (
            view.upgrade(),
            item.upgrade()
                .and_then(|item| item.item())
                .and_downcast::<LinkObject>(),
        ) else {
            return;
        };
        row.insert_action_group(GROUP, Some(&actions(&view, &link)));
        crate::room_files::pop_menu(row, &model(), Some((x, y)));
    });
    let on_click = std::rc::Rc::clone(&show);
    crate::support::platform::on_context_press(row, move |row, x, y| on_click(row, x, y));
    let keyed = std::cell::Cell::new(false);
    row.connect_realize(move |row| {
        let Some(holder) = row.parent().filter(|_| !keyed.replace(true)) else {
            return;
        };
        let (weak, show) = (row.downgrade(), std::rc::Rc::clone(&show));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(row) = weak
                .upgrade()
                .filter(|_| super::super::row_menu::opens_menu(key, state))
            else {
                return glib::Propagation::Proceed;
            };
            show(
                &row,
                f64::from(row.width()) / 2.0,
                f64::from(row.height()) / 2.0,
            );
            glib::Propagation::Stop
        });
        holder.add_controller(keys);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_row_starts_without_image() {
        skip_without_gtk!();
        let row = FileRow::new();
        assert!(!row.thumb.picture.is_visible());
        assert!(row.name.label().is_empty() && row.detail.label().is_empty());
    }

    #[test]
    fn link_menu_open_copy_log() {
        let menu = model();
        let mut actions = Vec::new();
        for section in 0..menu.n_items() {
            let Some(items) = menu.item_link(section, gio::MENU_LINK_SECTION) else {
                continue;
            };
            for at in 0..items.n_items() {
                if let Some(action) = items
                    .item_attribute_value(at, gio::MENU_ATTRIBUTE_ACTION, None)
                    .and_then(|value| value.get::<String>())
                {
                    actions.push(action);
                }
            }
        }
        assert_eq!(actions, ["link.open", "link.copy", "link.open-in-log"]);
    }
}
