//! Per-room look on the Appearance page of Room Settings. Color, skin and background image are
//! stored per device in `GSettings`. The image is copied into the user data directory.

use adw::prelude::*;
use gtk::gio;

use crate::models::RoomObject;

pub(crate) fn groups(room: &RoomObject) -> Vec<adw::PreferencesGroup> {
    vec![color_group(room), background_group(room), skin_group(room)]
}

fn color_group(room: &RoomObject) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Color"))
        .description(gettextrs::gettext(
            "The background color of the messages and the room header. It stays on this device.",
        ))
        .build();

    let swatches = adw::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .build();
    let room_id = room.room_id();
    let chosen = crate::settings::room_chat_colour(&room_id);

    // "None" comes first. The way back to the plain look is then the first swatch the user sees.
    let plain = gtk::ToggleButton::builder()
        .icon_name("edit-clear-symbolic")
        .active(chosen.is_none())
        .build();
    crate::support::widgets::name_control(&plain, &gettextrs::gettext("No color"));
    plain.add_css_class("flat");
    plain.add_css_class("circular");
    swatches.append(&plain);

    for (id, label) in crate::appearance::ROOM_TINTS {
        let swatch = gtk::ToggleButton::builder()
            .active(chosen.as_deref() == Some(*id))
            .group(&plain)
            .build();
        crate::support::widgets::name_control(&swatch, &gettextrs::gettext(*label));
        swatch.add_css_class("tint-swatch");
        if let Some(class) = crate::appearance::tint_class(id) {
            swatch.add_css_class(&class);
        }
        let room = room.clone();
        let id = (*id).to_owned();
        swatch.connect_toggled(move |button| {
            if button.is_active() {
                pick(&room, Some(&id));
            }
        });
        swatches.append(&swatch);
    }
    let room = room.clone();
    plain.connect_toggled(move |button| {
        if button.is_active() {
            pick(&room, None);
        }
    });

    group.add(&swatches);
    group
}

// A conversation with no skin class looks plain, even inside a skinned window.
const PLAIN_SKIN: &str = crate::appearance::PLAIN_SKIN;

// Row 0 follows the application setting. The other rows are skins.
fn skin_choices() -> Vec<Option<&'static str>> {
    let mut choices = vec![None, Some(PLAIN_SKIN)];
    choices.extend(crate::appearance::SKIN_IDS.iter().map(|id| Some(*id)));
    choices
}

fn skin_group(room: &RoomObject) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Skin"))
        .description(gettextrs::gettext(
            "The look of the messages and the composer in this conversation. It stays on this device.",
        ))
        .build();

    let choices = skin_choices();
    let names = gtk::StringList::new(&[]);
    for choice in &choices {
        names.append(&skin_label(*choice));
    }
    let chosen = crate::settings::room_skin(&room.room_id());
    let selected = choices
        .iter()
        .position(|choice| *choice == chosen.as_deref())
        .unwrap_or(0);

    let row = adw::ComboRow::builder()
        .title(gettextrs::gettext("Conversation skin"))
        .model(&names)
        .selected(u32::try_from(selected).unwrap_or(0))
        .build();
    let room = room.clone();
    row.connect_selected_notify(move |row| {
        let skin = skin_choices()
            .get(usize::try_from(row.selected()).unwrap_or(0))
            .copied()
            .flatten();
        crate::settings::set_room_skin(&room.room_id(), skin);
        repaint(&room.room_id());
    });
    group.add(&row);
    group
}

struct BackgroundRows {
    image_row: adw::ActionRow,
    fit: adw::ComboRow,
    veil: adw::SwitchRow,
    choose: gtk::Button,
    clear: gtk::Button,
}

impl BackgroundRows {
    // Without an image, the fit and fade rows are insensitive but stay visible.
    fn build(room_id: &str) -> Self {
        let current = crate::settings::room_background(room_id).unwrap_or_default();
        let has = !current.is_empty();

        let image_row = adw::ActionRow::builder()
            .title(gettextrs::gettext("Picture"))
            .subtitle(background_subtitle(&current))
            // A file name can hold "&" or "<".
            .use_markup(false)
            .build();
        let choose = gtk::Button::builder()
            .label(gettextrs::gettext("Choose…"))
            .valign(gtk::Align::Center)
            .build();
        let clear = gtk::Button::builder()
            .icon_name("edit-clear-symbolic")
            .valign(gtk::Align::Center)
            .visible(has)
            .build();
        crate::support::widgets::name_control(&clear, &gettextrs::gettext("No picture"));
        clear.add_css_class("flat");
        image_row.add_suffix(&choose);
        image_row.add_suffix(&clear);

        let fits = gtk::StringList::new(&[]);
        for (_, label) in crate::appearance::FITS {
            fits.append(&gettextrs::gettext(*label));
        }
        let stored_fit = crate::settings::room_background_fit(room_id).unwrap_or_default();
        let fit = adw::ComboRow::builder()
            .title(gettextrs::gettext("Picture mode"))
            .model(&fits)
            .selected(fit_position(&stored_fit))
            .sensitive(has)
            .build();

        let veil = adw::SwitchRow::builder()
            .title(gettextrs::gettext("Fade the picture"))
            .subtitle(gettextrs::gettext(
                "Cover the picture with the window color",
            ))
            .active(crate::settings::room_background_veil(room_id))
            .sensitive(has)
            .build();

        Self {
            image_row,
            fit,
            veil,
            choose,
            clear,
        }
    }

    // Holds the rows weakly: each row holds its own handler, so a strong reference would form a
    // cycle.
    fn shower(&self) -> std::rc::Rc<dyn Fn(&str)> {
        let (picture, fit, veil, clear) = (
            self.image_row.downgrade(),
            self.fit.downgrade(),
            self.veil.downgrade(),
            self.clear.downgrade(),
        );
        std::rc::Rc::new(move |path| {
            if let (Some(picture), Some(fit), Some(veil), Some(clear)) = (
                picture.upgrade(),
                fit.upgrade(),
                veil.upgrade(),
                clear.upgrade(),
            ) {
                show_background(&picture, &fit, &veil, &clear, path);
            }
        })
    }
}

fn show_background(
    image_row: &adw::ActionRow,
    fit: &adw::ComboRow,
    veil: &adw::SwitchRow,
    clear: &gtk::Button,
    path: &str,
) {
    let has = !path.is_empty();
    image_row.set_subtitle(&background_subtitle(path));
    fit.set_sensitive(has);
    veil.set_sensitive(has);
    clear.set_visible(has);
}

// The chosen image is copied into the user data directory, which lets it survive a restart even
// when it came from a portal.
fn background_group(room: &RoomObject) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Background picture"))
        .description(gettextrs::gettext(
            "A picture behind the messages in this conversation. It stays on this device.",
        ))
        .build();
    let rows = BackgroundRows::build(&room.room_id());
    group.add(&rows.image_row);
    group.add(&rows.fit);
    group.add(&rows.veil);
    connect_background_rows(room, &rows);
    group
}

// Each change stores the choice, re-applies the room backgrounds and repaints every open tab of
// the conversation. Handlers reach the rows only through [`BackgroundRows::shower`].
fn connect_background_rows(room: &RoomObject, rows: &BackgroundRows) {
    let show = rows.shower();
    rows.fit.connect_selected_notify({
        let room = room.clone();
        move |row| {
            let fit = crate::appearance::FITS
                .get(usize::try_from(row.selected()).unwrap_or(0))
                .map_or("fill", |(id, _)| *id);
            crate::settings::set_room_background_fit(&room.room_id(), Some(fit));
            paint_again(&room.room_id());
        }
    });
    rows.veil.connect_active_notify({
        let room = room.clone();
        move |row| {
            crate::settings::set_room_background_veil(&room.room_id(), row.is_active());
            paint_again(&room.room_id());
        }
    });
    rows.choose.connect_clicked({
        let (room, show) = (room.clone(), show.clone());
        move |button| {
            let show = show.clone();
            pick_background(button, &room, move |path| show(&path));
        }
    });
    rows.clear.connect_clicked({
        let room = room.clone();
        move |_| {
            let room_id = room.room_id();
            drop_the_copy(crate::settings::room_background(&room_id).as_deref());
            crate::settings::set_room_background(&room_id, None);
            paint_again(&room_id);
            show("");
        }
    });
}

fn paint_again(room_id: &str) {
    crate::appearance::apply_room_backgrounds();
    repaint(room_id);
}

fn background_subtitle(path: &str) -> String {
    if path.is_empty() {
        return gettextrs::gettext("No picture");
    }
    std::path::Path::new(path).file_name().map_or_else(
        || path.to_owned(),
        |name| name.to_string_lossy().to_string(),
    )
}

// An unknown value (a newer build can write one) falls back to the first option.
fn fit_position(fit: &str) -> u32 {
    let index = crate::appearance::FITS
        .iter()
        .position(|(id, _)| *id == fit)
        .unwrap_or(0);
    u32::try_from(index).unwrap_or(0)
}

// `done` receives the stored path: the new copy, or the previous one if saving failed.
fn pick_background(
    anchor: &impl IsA<gtk::Widget>,
    room: &RoomObject,
    done: impl Fn(String) + 'static,
) {
    let parent = anchor.as_ref().root().and_downcast::<gtk::Window>();
    let room = room.clone();
    let done: std::rc::Rc<dyn Fn(String)> = std::rc::Rc::new(done);
    let anchor = anchor.as_ref().downgrade();
    crate::support::files::ask_one(
        parent.as_ref(),
        &gettextrs::gettext("Choose a background picture"),
        &crate::support::files::Kinds::new(&gettextrs::gettext("Pictures"), &["image/*"]),
        move |chosen| {
            let Some(at) = anchor.upgrade() else {
                return;
            };
            let (room, done, anchor) = (room.clone(), std::rc::Rc::clone(&done), anchor.clone());
            let then =
                move |file: gio::File| keep_the_pick(&room, &file, done.clone(), anchor.clone());
            crate::dialogs::crop::offer(
                &at,
                &chosen.gio_file(),
                crate::domain::crop::Aspect::Free,
                false,
                then,
            );
        },
    );
}

fn keep_the_pick(
    room: &RoomObject,
    file: &gio::File,
    done: std::rc::Rc<dyn Fn(String)>,
    anchor: glib::WeakRef<gtk::Widget>,
) {
    let (room, file) = (room.clone(), file.clone());
    glib::spawn_future_local(async move {
        let room_id = room.room_id();
        let old = crate::settings::room_background(&room_id);
        // Keep the old copy until the new one is written. A failed write then changes nothing.
        if let Some(path) = keep_a_copy(&room_id, &file).await {
            if old.as_deref() != Some(path.as_str()) {
                drop_the_copy(old.as_deref());
            }
            crate::settings::set_room_background(&room_id, Some(&path));
            paint_again(&room_id);
            done(path);
        } else {
            tracing::warn!("failed to keep copy of background picture");
            if let Some(anchor) = anchor.upgrade() {
                crate::support::widgets::toast_near(
                    &anchor,
                    &gettextrs::gettext("Couldn't save this picture."),
                );
            }
            done(old.unwrap_or_default());
        }
    });
}

// Copies `file` into the app data directory, scaled down to the stored-image size limit.
// `None` if the read or write fails. Scaling and writing run on the blocking pool.
async fn keep_a_copy(room_id: &str, file: &gio::File) -> Option<String> {
    // The copy is scaled down, but an image over the upload budget is still accepted.
    let (bytes, _) =
        crate::support::files::read_image_within(file, crate::support::files::CHOSEN_BUDGET)
            .await?;
    let dir = crate::appearance::backgrounds_dir();
    let name = crate::appearance::background_class(room_id);
    let path = dir.join(format!("{name}.picture"));
    crate::support::runtime::spawn_decode(move || {
        let bytes = crate::appearance::fit_image(bytes)?;
        crate::support::paths::create_private_dir(&dir).ok()?;
        crate::support::paths::write_private(&path, &bytes).ok()?;
        Some(path.to_string_lossy().to_string())
    })
    .await
    .unwrap_or_default()
}

// Deletes only copies inside the backgrounds directory. A path outside it is the user's own file.
fn drop_the_copy(path: Option<&str>) {
    let Some(path) = path else {
        return;
    };
    let path = std::path::Path::new(path);
    if path.starts_with(crate::appearance::backgrounds_dir()) {
        crate::logging::warn_err(
            "failed to remove old background picture",
            crate::support::files::remove_if_present(path),
        );
    }
}

fn skin_label(choice: Option<&str>) -> String {
    match choice {
        None => gettextrs::gettext("Follow the application"),
        Some(PLAIN_SKIN) => gettextrs::gettext("GNOME"),
        Some("breve") => gettextrs::gettext("Breve"),
        Some("aero") => gettextrs::gettext("Aero"),
        Some(other) => other.to_owned(),
    }
}

// Repaints every tab of the conversation at once, which shows the change behind the dialog.
fn pick(room: &RoomObject, color: Option<&str>) {
    crate::settings::set_room_chat_colour(&room.room_id(), color);
    repaint(&room.room_id());
}

fn repaint(room_id: &str) {
    let Some(app) = gtk::gio::Application::default().and_downcast::<gtk::Application>() else {
        return;
    };
    for window in app.windows() {
        for tab in crate::chat_window::room_tabs_of(&window) {
            if tab.room_id() == room_id {
                tab.apply_room_look();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_name_is_plain_text() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        let _dirs = crate::test_support::isolate_user_dirs();
        skip_without_gtk!();
        crate::settings::set_room_background("!amp:localhost", Some("/pictures/a&b<c>.png"));
        let rows = BackgroundRows::build("!amp:localhost");
        crate::settings::set_room_background("!amp:localhost", None);
        assert!(!rows.image_row.uses_markup());
        assert_eq!(rows.image_row.subtitle().as_deref(), Some("a&b<c>.png"));
    }

    fn room_for_test() -> (matrix_sdk::test_utils::mocks::MatrixMockServer, RoomObject) {
        let context = glib::MainContext::new();
        let (server, room) = context.block_on(crate::test_support::on_runtime(async {
            let server = matrix_sdk::test_utils::mocks::MatrixMockServer::new().await;
            let room = crate::test_support::mock_joined_room(
                &server,
                matrix_sdk::ruma::room_id!("!look:localhost"),
            )
            .await;
            (server, room)
        }));
        (server, RoomObject::new(&room))
    }

    #[test]
    fn picture_choice_enables_rows() {
        skip_without_gtk!();
        let rows = BackgroundRows::build("!none:localhost");
        assert!(!rows.fit.is_sensitive());
        let show = rows.shower();
        show("/home/user/wall.png");
        assert!(rows.fit.is_sensitive() && rows.veil.is_sensitive());
        assert!(rows.clear.is_visible());
        assert_eq!(rows.image_row.subtitle().as_deref(), Some("wall.png"));
        show("");
        assert!(!rows.fit.is_sensitive() && !rows.clear.is_visible());
        drop(rows);
        show("/home/user/other.png");
    }

    // Regression: a button handler held the rows and the rows held the buttons, a cycle.
    #[test]
    fn background_rows_are_freed() {
        skip_without_gtk!();
        let (_server, room) = room_for_test();
        let rows = BackgroundRows::build(&room.room_id());
        connect_background_rows(&room, &rows);
        let (choose, clear) = (rows.choose.downgrade(), rows.clear.downgrade());
        drop(rows);
        crate::test_support::pump();
        assert!(choose.upgrade().is_none(), "Choose button freed");
        assert!(clear.upgrade().is_none(), "clear button freed");
    }
}
