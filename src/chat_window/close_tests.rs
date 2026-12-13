use adw::prelude::*;
use adw::subclass::prelude::*;

#[test]
fn closed_window_remembers_each_tab() {
    skip_without_gtk!();
    let app = crate::application::MatrixClientApplication::new(
        "io.github.ceearrbee.Breve.Test",
        gtk::gio::ApplicationFlags::NON_UNIQUE,
    );
    app.set_default();
    let (_runtime, _server, room) = crate::test_support::mock_room();
    let window = super::ChatWindow::new(&app);
    let tab: crate::room_tab::RoomTab = glib::Object::new();
    tab.imp()
        .room
        .replace(Some(crate::models::RoomObject::new(&room)));
    window.imp().tab_view.append(&tab);
    // `close()` is a no-op on an unmapped window, so emit the signal a window-manager close sends.
    let _: bool = window.emit_by_name("close-request", &[]);
    let remembered: Vec<String> = app
        .imp()
        .closed_rooms
        .borrow()
        .iter()
        .map(|closed| closed.room_id.clone())
        .collect();
    assert_eq!(remembered, [room.room_id().to_string()]);
}
