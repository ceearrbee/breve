//! Sheet before joining a room. It tells what members see, what can happen to the user's messages,
//! who runs the room and the name used to join. A ban-list match makes Do Not Join the default.

use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::{OwnedRoomOrAliasId, OwnedServerName};

use crate::domain::join_sheet::{self, Line, Tone};
use crate::matrix::join_sheet::SheetLoad;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choices {
    /// A name for this room only.
    pub nick: Option<String>,
    /// What a request to join tells the room's members.
    pub reason: Option<String>,
    /// Others can't see when the user reads.
    pub private_receipts: bool,
    /// Risk lines the sheet showed, for the note shown when the room first opens.
    pub risks: Vec<String>,
    /// The room only takes a request to join.
    pub ask: bool,
    /// After a refused join, the room still takes a request.
    pub ask_if_refused: bool,
}

impl Choices {
    /// A new room keeps read receipts private until the user turns the switch on.
    pub(crate) fn fresh() -> Self {
        Self {
            nick: None,
            reason: None,
            private_receipts: true,
            risks: Vec::new(),
            ask: false,
            ask_if_refused: false,
        }
    }
}

type Held = Rc<std::cell::RefCell<Choices>>;

// Trimmed, or `None` for blank text.
fn reason_of(typed: &str) -> Option<String> {
    let typed = typed.trim();
    (!typed.is_empty()).then(|| typed.to_owned())
}

pub(crate) struct Target {
    pub room_or_alias_id: OwnedRoomOrAliasId,
    pub via: Vec<OwnedServerName>,
    /// The name known before the summary loads.
    pub name: String,
    /// The join rule only lets the user ask to join.
    pub ask: bool,
}

type Go = Rc<dyn Fn(Choices)>;

/// Names the room to keep a sheet over another sheet clear.
pub(crate) fn go_label(name: &str, ask: bool, flagged: bool) -> String {
    match (flagged, ask) {
        (true, _) => gettextrs::gettext("Join Anyway…"),
        (false, true) => gettextrs::gettext("Ask to Join"),
        // The button treats `_` as a mnemonic marker. Double the underscores in the name.
        (false, false) => {
            gettextrs::gettext("Join {room}").replace("{room}", &name.replace('_', "__"))
        }
    }
}

pub(crate) fn present(
    parent: &impl IsA<gtk::Widget>,
    client: matrix_sdk::Client,
    target: Target,
    go: impl Fn(Choices) + 'static,
) -> adw::Dialog {
    let go: Go = Rc::new(go);
    let choices: Held = Rc::new(std::cell::RefCell::new(Choices::fresh()));
    let form = crate::support::dialog::Form::new(
        &target.name,
        "",
        &go_label(&target.name, target.ask, false),
    );
    form.dialog.set_content_height(620);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let page = adw::PreferencesPage::new();
    let waiting = adw::PreferencesGroup::new();
    waiting.add(&crate::support::widgets::loading_row());
    page.add(&waiting);
    body.append(&page);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&body));
    form.set_body(&toasts);
    let lists = crate::moderation::bot::list::list_rooms(&client);
    let (held, via, address) = (
        client.clone(),
        target.via.clone(),
        target.room_or_alias_id.clone(),
    );
    let dialog = form.dialog.clone();
    let action = form.action.clone();
    let cancel = form.cancel.clone();
    let parent_widget = parent.upcast_ref::<gtk::Widget>().clone();
    let held_choices = choices.clone();
    crate::support::widgets::on_tokio(
        &form.dialog,
        async move { crate::matrix::join_sheet::sheet_load(&held, address, via, lists).await },
        move |_, load| {
            page.remove(&waiting);
            // A stopped load has no facts to show and the sheet offers no join.
            let Ok(load) = load else {
                dialog.close();
                return;
            };
            let rule = load.summary.as_ref().map(|summary| summary.join_rule);
            let membership = load.summary.as_ref().and_then(|summary| summary.membership);
            let ask = join_sheet::asks(target.ask, rule, membership);
            {
                let mut choices = held_choices.borrow_mut();
                choices.ask = ask;
                choices.ask_if_refused = join_sheet::asks_after_refusal(rule, membership);
            }
            fill(&page, &client, &target, ask, &load, &held_choices);
            held_choices.borrow_mut().risks = join_sheet::lines(&load.facts)
                .into_iter()
                .filter(|line| matches!(line.tone, Tone::Risk | Tone::Stop))
                .map(|line| line.title)
                .collect();
            let flagged = load.facts.flagged.is_some();
            let name = load
                .summary
                .as_ref()
                .map_or_else(|| target.name.clone(), |summary| summary.name.clone());
            action.set_label(&go_label(&name, ask, flagged));
            action.set_sensitive(true);
            if flagged {
                // A ban list names the room, so the safe choice is the default and Enter picks it.
                action.remove_css_class("suggested-action");
                action.add_css_class("destructive-action");
                cancel.set_label(&gettextrs::gettext("Do Not Join"));
                cancel.add_css_class("suggested-action");
                dialog.set_default_widget(Some(&cancel));
            }
            let all = gtk::Button::with_label(&gettextrs::gettext("Show All Facts"));
            all.add_css_class("flat");
            let (client, address) = (client.clone(), target.room_or_alias_id.clone());
            let parent_widget = parent_widget.clone();
            all.connect_clicked(weak!(dialog, move |_| {
                dialog.close();
                show_all_facts(&parent_widget, &client, address.as_str());
            }));
            all.set_halign(gtk::Align::Start);
            all.set_margin_start(12);
            all.set_margin_bottom(12);
            body.append(&all);
        },
    );
    // The button lives inside the dialog and its handler holds only a weak reference.
    let dialog = form.dialog.downgrade();
    form.action.connect_clicked(move |_| {
        let chosen = choices.borrow().clone();
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
        go(chosen);
    });
    form.dialog.present(Some(parent));
    form.dialog
}

fn fill(
    page: &adw::PreferencesPage,
    client: &matrix_sdk::Client,
    target: &Target,
    ask: bool,
    load: &SheetLoad,
    choices: &Held,
) {
    let head = adw::PreferencesGroup::new();
    let (name, members, topic, public) = load.summary.as_ref().map_or_else(
        || (target.name.clone(), None, String::new(), false),
        |summary| {
            (
                summary.name.clone(),
                Some(summary.members),
                summary.topic.clone(),
                summary.join_rule == crate::domain::directory::JoinRule::Public,
            )
        },
    );
    let mut facts: Vec<String> = Vec::new();
    if let Some(members) = members {
        facts.push(crate::domain::counts::people(members));
    }
    if public {
        facts.push(gettextrs::gettext("public"));
    }
    if !load.spaces.is_empty() {
        facts.push(gettextrs::gettext("in {spaces}").replace("{spaces}", &load.spaces.join(", ")));
    }
    let via: Vec<&str> = target.via.iter().map(|server| server.as_str()).collect();
    facts.extend(join_sheet::via_line(&via));
    head.set_title(&glib::markup_escape_text(&name));
    head.set_description(Some(&glib::markup_escape_text(&facts.join(" · "))));
    if !topic.trim().is_empty() {
        let label = gtk::Label::builder()
            .label(crate::support::chars::prefix(&topic, 400))
            .wrap(true)
            .xalign(0.0)
            .build();
        head.add(&label);
    }
    page.add(&head);
    let lines = join_sheet::lines(&load.facts);
    if !lines.is_empty() {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Your messages"))
            .build();
        for line in &lines {
            group.add(&line_row(line));
        }
        page.add(&group);
    }
    if !load.runners.is_empty() {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Who runs it"))
            .build();
        for (user, shared) in &load.runners {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(
                    crate::domain::matrix_uri::localpart(user),
                ))
                .subtitle(glib::markup_escape_text(&format!(
                    "{user} · {}",
                    join_sheet::shared_line(*shared)
                )))
                .build();
            group.add(&row);
        }
        page.add(&group);
    }
    page.add(&join_as_group(client, public, ask, choices));
}

fn line_row(line: &Line) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&line.title))
        .build();
    if let Some(detail) = &line.detail {
        row.set_subtitle(&glib::markup_escape_text(detail));
    }
    let (icon, class) = match line.tone {
        Tone::Safe => ("security-high-symbolic", "success"),
        Tone::Risk => ("dialog-warning-symbolic", "warning"),
        Tone::Stop => ("process-stop-symbolic", "error"),
        Tone::Note => ("document-open-recent-symbolic", "dimmed"),
    };
    let image = gtk::Image::from_icon_name(icon);
    image.add_css_class(class);
    row.add_prefix(&image);
    row.add_css_class(class);
    row
}

fn join_as_group(
    client: &matrix_sdk::Client,
    public: bool,
    ask: bool,
    choices: &Held,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("You join as"))
        .build();
    if public {
        group.set_description(Some(&gettextrs::gettext(
            "Anyone can join this room and see your name.",
        )));
    }
    let own = client
        .user_id()
        .map(ToString::to_string)
        .unwrap_or_default();
    let nick = adw::EntryRow::builder()
        .title(gettextrs::gettext("Name in this room only (optional)"))
        .build();
    let held = choices.clone();
    nick.connect_changed(move |row| {
        let text = row.text().trim().to_owned();
        held.borrow_mut().nick = (!text.is_empty()).then_some(text);
    });
    let reason = adw::EntryRow::builder()
        .title(gettextrs::gettext(
            "Message to the room's members (optional)",
        ))
        .build();
    let held = choices.clone();
    reason.connect_changed(move |row| {
        held.borrow_mut().reason = reason_of(&row.text());
    });
    let id = adw::ActionRow::builder()
        .title(gettextrs::gettext("Your Matrix ID"))
        .subtitle(glib::markup_escape_text(&own))
        .css_classes(["property"])
        .build();
    let note = adw::ActionRow::builder()
        .subtitle(gettextrs::gettext(
            "Your default name shows briefly when you join before switching to this room name. Your Matrix ID is visible in every room.",
        ))
        .build();
    let reads = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Show others that you read"))
        .subtitle(gettextrs::gettext(
            "Off: your read receipts stay private. Only your devices can see them.",
        ))
        .active(false)
        .build();
    let held = choices.clone();
    reads.connect_active_notify(move |row| {
        held.borrow_mut().private_receipts = !row.is_active();
    });
    group.add(&id);
    // A per-room name needs a joined room and a request to join doesn't offer it. The members
    // read the message with the request and only a request offers that.
    if ask {
        group.add(&reason);
    } else {
        group.add(&nick);
        group.add(&note);
    }
    group.add(&reads);
    group
}

// Opens Join a Room with the room ID or alias filled in.
fn show_all_facts(parent: &gtk::Widget, client: &matrix_sdk::Client, room_or_alias_id: &str) {
    let Some(window) = parent.root().and_downcast::<gtk::Window>() else {
        return;
    };
    let dialog = crate::room_directory::RoomDirectoryDialog::open(&window, client.clone());
    dialog.imp().field.set_text(room_or_alias_id);
}

pub(crate) fn present_for_invite(
    parent: &impl IsA<gtk::Widget>,
    room: &matrix_sdk::Room,
    go: impl Fn(Choices) + 'static,
) -> Option<adw::Dialog> {
    let Ok(address) = OwnedRoomOrAliasId::try_from(room.room_id().as_str()) else {
        return None;
    };
    let target = Target {
        room_or_alias_id: address,
        via: Vec::new(),
        name: crate::matrix::room_label(room),
        ask: false,
    };
    Some(present(parent, room.client(), target, go))
}

/// After a refused join, offers a request where the room takes one. False shows nothing, and the
/// caller reports the failure.
pub(crate) fn offer_request(
    parent: Option<&impl IsA<gtk::Widget>>,
    choices: Choices,
    failure: crate::matrix::JoinFailure,
    ask: impl Fn(&Choices) + 'static,
) -> bool {
    let Some(parent) = parent else {
        return false;
    };
    if !choices.ask_if_refused || failure != crate::matrix::JoinFailure::Refused {
        return false;
    }
    crate::support::widgets::ask(
        parent,
        &gettextrs::gettext("Ask to Join?"),
        &gettextrs::gettext(
            "Only members of certain spaces can join this room directly. A member can accept your request to join.",
        ),
        &gettextrs::gettext("Ask to Join"),
        move || ask(&choices),
    );
    true
}

/// Saves the sheet's receipt choice for the room after a request to join.
pub(crate) fn apply_after_ask(room_id: &str, choices: &Choices) {
    crate::settings::set_private_receipts(room_id, choices.private_receipts);
}

/// Saves the receipt choice, the risk note and the room name after joining through the sheet.
pub(crate) fn apply_after_join(room: matrix_sdk::Room, choices: &Choices) {
    crate::settings::set_private_receipts(room.room_id().as_str(), choices.private_receipts);
    crate::chat::start_note::note_join(room.room_id().as_str(), choices.risks.clone());
    let Some(nick) = choices.nick.clone() else {
        return;
    };
    glib::spawn_future_local(async move {
        let done = crate::support::runtime::spawn_tokio_try(async move {
            crate::matrix::set_room_nick(&room, &nick).await
        })
        .await;
        if let Err(error) = done {
            tracing::warn!(%error, "failed to set per-room name after joining");
            crate::support::toast::toast_in_active_window(&gettextrs::gettext(
                "Couldn't set your name for this room. Your default name is shown instead; you can change it in Room Settings.",
            ));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_names_room_unflagged() {
        assert_eq!(go_label("Board Nights", false, false), "Join Board Nights");
        assert_eq!(go_label("Board Nights", true, false), "Ask to Join");
        assert_eq!(go_label("Free Crypto", false, true), "Join Anyway…");
        assert_eq!(
            go_label("dev_chat", false, false),
            "Join dev__chat",
            "underscores are doubled"
        );
    }

    #[test]
    fn blank_message_is_no_reason() {
        assert_eq!(reason_of(""), None);
        assert_eq!(reason_of("  \n "), None);
        assert_eq!(
            reason_of("  I read your blog "),
            Some("I read your blog".to_owned())
        );
    }

    #[test]
    fn new_rooms_default_private_receipts() {
        assert_eq!(
            Choices::fresh(),
            Choices {
                nick: None,
                reason: None,
                private_receipts: true,
                risks: Vec::new(),
                ask: false,
                ask_if_refused: false,
            }
        );
    }

    #[test]
    fn request_offered_only_after_refusal() {
        use crate::matrix::JoinFailure;
        skip_without_gtk!();
        let parent = gtk::Window::new();
        let offered = |ask_if_refused, failure| {
            let choices = Choices {
                ask_if_refused,
                ..Choices::fresh()
            };
            offer_request(Some(&parent), choices, failure, |_| {})
        };
        assert!(offered(true, JoinFailure::Refused));
        assert!(!offered(false, JoinFailure::Refused));
        assert!(!offered(true, JoinFailure::RateLimited));
        assert!(!offered(true, JoinFailure::Other));
        assert!(!offer_request(
            None::<&gtk::Window>,
            Choices::fresh(),
            JoinFailure::Refused,
            |_| {}
        ));
    }
}
