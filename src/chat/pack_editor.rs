//! Edit Pack window for the personal sticker pack. The rules are in `crate::domain::pack_edit`.
//! Each change reads the pack from the homeserver first.

use crate::support::generation::Generation;
use adw::prelude::*;
use matrix_sdk::Client;

use crate::domain::image_packs::{pack_name, AccountImagePackEventContent, PackImage};
use crate::domain::pack_edit::{self, Usage};
use crate::new_conversation::{form_window, set_page};

const ZIP_BUDGET: u64 = 300 * 1024 * 1024;

pub(crate) fn present(parent: &impl IsA<gtk::Widget>, client: Client) {
    let window = form_window(&gettextrs::gettext("Edit Pack"));
    let holder = adw::Bin::new();
    set_page(&window, &holder);
    load(&holder, client);
    window.present(Some(parent));
}

thread_local! {
    // Newest pack read, so an older answer shows nothing.
    static ROUND: crate::support::generation::Generation = const { crate::support::generation::Generation::new() };
}

fn load(page: &adw::Bin, client: Client) {
    let reading = client.clone();
    let round = ROUND.with(Generation::bump);
    crate::support::widgets::on_tokio_ok(
        page,
        async move { crate::chat::stickers::fetch_personal_pack(&reading).await },
        move |page, pack| match pack {
            _ if !ROUND.with(|now| now.is_current(round)) => {}
            Ok(pack) => fill(page, &client, &pack),
            Err(error) => {
                tracing::warn!(%error, "failed to read personal pack");
                crate::support::widgets::toast_near(
                    page,
                    &gettextrs::gettext("Breve couldn't read your stickers. Try again."),
                );
            }
        },
    );
}

fn fill(holder: &adw::Bin, client: &Client, pack: &AccountImagePackEventContent) {
    let page = adw::PreferencesPage::new();
    page.add(&pack_group(holder, client, pack));
    page.add(&stickers_group(holder, client, pack));
    holder.set_child(Some(&page));
}

fn change(
    page: &adw::Bin,
    client: &Client,
    change: impl FnOnce(&mut AccountImagePackEventContent) -> Result<bool, String> + Send + 'static,
) {
    let writing = client.clone();
    let client = client.clone();
    crate::support::widgets::on_tokio_ok(
        page,
        async move { crate::chat::stickers::edit_personal(&writing, change).await },
        move |page, result| {
            if let Err(error) = result {
                crate::support::widgets::toast_near(page, &error);
            }
            load(page, client);
        },
    );
}

fn pack_group(
    page: &adw::Bin,
    client: &Client,
    pack: &AccountImagePackEventContent,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Pack"))
        .build();
    let name = adw::EntryRow::builder()
        .title(gettextrs::gettext("Name"))
        .text(pack_name(&pack.rest).unwrap_or_default())
        .show_apply_button(true)
        .build();
    name.connect_apply(glib::clone!(
        #[weak]
        page,
        #[strong]
        client,
        move |row| {
            let text = row.text().to_string();
            change(&page, &client, move |content| {
                pack_edit::set_pack_name(&mut content.rest, &text);
                Ok(true)
            });
        }
    ));
    group.add(&name);
    let import = gtk::Button::with_label(&gettextrs::gettext("Import ZIP…"));
    let export = gtk::Button::with_label(&gettextrs::gettext("Export ZIP…"));
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for button in [&import, &export] {
        button.add_css_class("flat");
        buttons.append(button);
    }
    group.set_header_suffix(Some(&buttons));
    import.connect_clicked(glib::clone!(
        #[weak]
        page,
        #[strong]
        client,
        move |button| ask_import(&page, button, client.clone())
    ));
    export.connect_clicked(glib::clone!(
        #[weak]
        page,
        #[strong]
        client,
        move |button| ask_export(&page, button, client.clone())
    ));
    group
}

fn stickers_group(
    page: &adw::Bin,
    client: &Client,
    pack: &AccountImagePackEventContent,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Stickers"))
        .description(gettextrs::gettext(
            "Type a shortcode between colons, as in :shortcode:, to insert it as a picture. Press Enter to save a new shortcode.",
        ))
        .build();
    if pack.images.is_empty() {
        group.add(&crate::support::widgets::note_row(&gettextrs::gettext(
            "No stickers yet. Import a ZIP file, or add a sticker from a message.",
        )));
    }
    for (code, image) in &pack.images {
        group.add(&sticker_row(page, client, code, image));
    }
    group
}

fn sticker_row(page: &adw::Bin, client: &Client, code: &str, image: &PackImage) -> adw::EntryRow {
    let row = adw::EntryRow::builder()
        .title(gettextrs::gettext("Shortcode"))
        .text(code)
        .show_apply_button(true)
        .build();
    let old = code.to_owned();
    row.connect_apply(glib::clone!(
        #[weak]
        page,
        #[strong]
        client,
        move |row| {
            let (old, new) = (old.clone(), row.text().to_string());
            change(&page, &client, move |content| {
                pack_edit::rename(&mut content.images, &old, &new)
                    .map(|()| true)
                    .map_err(pack_edit::RenameError::words)
            });
        }
    ));
    let labels: Vec<String> = Usage::ALL.iter().map(|usage| usage.label()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let usage = gtk::DropDown::from_strings(&labels);
    usage.set_valign(gtk::Align::Center);
    usage.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Use as",
    ))]);
    let now = pack_edit::usage_of(image);
    if let Some(at) = Usage::ALL.iter().position(|usage| *usage == now) {
        usage.set_selected(u32::try_from(at).unwrap_or(0));
    }
    let key = code.to_owned();
    usage.connect_selected_notify(glib::clone!(
        #[weak]
        page,
        #[strong]
        client,
        move |usage| {
            let Some(picked) = usize::try_from(usage.selected())
                .ok()
                .and_then(|at| Usage::ALL.get(at).copied())
            else {
                return;
            };
            let key = key.clone();
            change(&page, &client, move |content| {
                let Some(image) = content.images.get_mut(&key) else {
                    return Err(pack_edit::RenameError::Missing.words());
                };
                pack_edit::set_usage(image, picked);
                Ok(true)
            });
        }
    ));
    row.add_suffix(&usage);
    let remove = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    crate::support::widgets::name_control(&remove, &gettextrs::gettext("Remove from pack"));
    let key = code.to_owned();
    remove.connect_clicked(glib::clone!(
        #[weak]
        page,
        #[strong]
        client,
        move |button| {
            let key = key.clone();
            let (page, client) = (page, client.clone());
            let dialog = crate::support::widgets::confirm_dialog(
                &gettextrs::gettext("Remove This Sticker?"),
                &gettextrs::gettext(
                    "Breve removes the sticker from your pack on all your devices.",
                ),
                &gettextrs::gettext("Remove"),
                adw::ResponseAppearance::Destructive,
                move || {
                    let key = key.clone();
                    change(&page, &client, move |content| {
                        Ok(content.images.remove(&key).is_some())
                    });
                },
            );
            dialog.present(Some(button));
        }
    ));
    row.add_suffix(&remove);
    row
}

fn ask_import(page: &adw::Bin, button: &gtk::Button, client: Client) {
    let parent = button.root().and_downcast::<gtk::Window>();
    let weak = page.downgrade();
    crate::support::files::ask_open(
        parent.as_ref(),
        &gettextrs::gettext("Import Sticker Pack ZIP"),
        &crate::support::files::Kinds::new(&gettextrs::gettext("ZIP files"), &["application/zip"]),
        false,
        move |chosen| {
            let Some(file) = chosen.first().map(crate::support::files::Chosen::gio_file) else {
                return;
            };
            glib::spawn_future_local(async move {
                let Ok(bytes) = crate::support::files::read_within(&file, ZIP_BUDGET).await else {
                    if let Some(page) = weak.upgrade() {
                        crate::support::widgets::toast_near(
                            &page,
                            &gettextrs::gettext("Breve couldn't read the file"),
                        );
                    }
                    return;
                };
                let importing = client.clone();
                let result = crate::support::runtime::spawn_tokio_try(async move {
                    crate::chat::stickers::import_zip(&importing, bytes).await
                })
                .await;
                let Some(page) = weak.upgrade() else {
                    return;
                };
                let words = match result {
                    Ok(0) => gettextrs::gettext("The file has no PNG, GIF, WebP or JPEG pictures"),
                    Ok(count) => gettextrs::ngettext(
                        "{n} sticker added",
                        "{n} stickers added",
                        u32::try_from(count).unwrap_or(u32::MAX),
                    )
                    .replace("{n}", &count.to_string()),
                    Err(error) => {
                        tracing::warn!(%error, "ZIP import failed");
                        gettextrs::gettext("Breve couldn't import the file")
                    }
                };
                crate::support::widgets::toast_near(&page, &words);
                load(&page, client);
            });
        },
    );
}

fn ask_export(page: &adw::Bin, button: &gtk::Button, client: Client) {
    let parent = button.root().and_downcast::<gtk::Window>();
    let weak = page.downgrade();
    crate::support::files::ask_save(
        parent.as_ref(),
        &gettextrs::gettext("Export Pack"),
        "stickers.zip",
        move |chosen| {
            glib::spawn_future_local(async move {
                let result = crate::support::runtime::spawn_tokio_try(async move {
                    crate::chat::stickers::export_zip(&client).await
                })
                .await;
                let written = match result {
                    Ok(bytes) => chosen.write(bytes).await.is_ok(),
                    Err(error) => {
                        tracing::warn!(%error, "ZIP export failed");
                        false
                    }
                };
                if let Some(page) = weak.upgrade() {
                    let words = if written {
                        gettextrs::gettext("The pack is saved to the file")
                    } else {
                        gettextrs::gettext("Breve couldn't write the file")
                    };
                    crate::support::widgets::toast_near(&page, &words);
                }
            });
        },
    );
}
