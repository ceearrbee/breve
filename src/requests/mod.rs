//! Requests to join in both directions, in a [`crate::dialogs::sidebar_window`] with four pages.
//! A page loads on first selection, as each lookup is a request.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Client;

use crate::dialogs::sidebar_window;
use crate::support::widgets::load_on_first_selection;

mod context;
pub(crate) mod incoming;
mod knock;
mod knock_banner;
mod outgoing;
mod spam_bulk;
mod user_rows;

pub(crate) use incoming::knock_row;
pub(crate) use knock_banner::KnockBanner;

/// Raises the window if one is open.
pub(crate) fn present(parent: &impl IsA<gtk::Widget>, client: &Client) {
    use crate::support::one_window;
    if one_window::raise::<adw::Window>("requests").is_some() {
        return;
    }
    let shell = build(client);
    shell.present_for(parent);
    one_window::remember("requests", &shell.window);
}

pub(crate) fn build(client: &Client) -> sidebar_window::SidebarWindow {
    let shell = sidebar_window::build(&gettextrs::gettext("Requests"));
    incoming::add_invitations_page(&shell, client);
    incoming::add_knocks_page(&shell, client);
    outgoing::add_sent_knocks_page(&shell, client);
    outgoing::add_sent_invites_page(&shell, client);
    shell.refresh_sidebar();
    crate::onboarding::walks::watch_sidebar(
        crate::onboarding::walks::WalkId::Requests,
        &shell.sidebar_list,
        &shell.stack,
        &shell.split,
        &shell.walk_button,
    );
    shell
}

struct PageText {
    group_title: String,
    description: String,
    page_title: String,
    icon: &'static str,
}

fn page_group(text: &PageText) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder()
        .title(text.group_title.as_str())
        .description(text.description.as_str())
        .build()
}

// `fill` runs on the first selection and again, in a new group, whenever the requests change. A
// page that hasn't been shown yet sends no request.
fn add_live_page<C: Clone + 'static>(
    shell: &sidebar_window::SidebarWindow,
    client: &C,
    text: PageText,
    fill: fn(&adw::PreferencesGroup, &C),
) {
    let page = adw::PreferencesPage::new();
    let group = page_group(&text);
    page.add(&group);
    shell.add_page(&page, &text.page_title, text.icon);

    let held = Rc::new(RefCell::new(group));
    let loaded = Rc::new(Cell::new(false));
    load_on_first_selection(&shell.stack, &page, {
        let (held, loaded, client) = (Rc::clone(&held), Rc::clone(&loaded), client.clone());
        move || {
            loaded.set(true);
            let group = held.borrow().clone();
            fill(&group, &client);
        }
    });
    let (weak, client) = (page.downgrade(), client.clone());
    crate::application::listen(&page, crate::application::Signal::Knocks, move || {
        let Some(page) = weak.upgrade() else {
            return;
        };
        if !loaded.get() {
            return;
        }
        let fresh = page_group(&text);
        let old = held.replace(fresh.clone());
        page.remove(&old);
        page.add(&fresh);
        fill(&fresh, &client);
    });
}

// A click disables the button. On success, `owner` is passed to `settled`. On failure, `failure`
// is logged and the button is enabled again. `owner` and the button stay weak across the round
// trip (see [`crate::support::widgets::when_ready`]).
fn connect_response_click<W, F, Fut, T, E>(
    button: &gtk::Button,
    owner: &W,
    work: F,
    settled: impl Fn(&W, T) + 'static,
    failure: &'static str,
) where
    W: glib::object::ObjectType,
    F: Fn() -> Fut + 'static,
    Fut: std::future::Future<Output = Result<T, E>> + Send + 'static,
    T: Send + 'static,
    E: std::fmt::Display + Send + 'static,
{
    let owner = owner.downgrade();
    let settled = std::rc::Rc::new(settled);
    button.add_css_class(RESPONSE_CLASS);
    button.connect_clicked(move |button| {
        // The answers beside it wait too, so an invite and a removal of the same knock never both
        // go out.
        let held = responses_beside(button);
        set_buttons(&held, false);
        let (owner, weak_button) = (owner.clone(), button.downgrade());
        let (settled, work) = (std::rc::Rc::clone(&settled), work());
        glib::spawn_future_local(async move {
            match crate::support::runtime::spawn_tokio(work).await {
                Ok(Ok(value)) => {
                    if let Some(owner) = owner.upgrade() {
                        settled(&owner, value);
                    }
                }
                Err(_) => set_buttons(&held, true),
                Ok(Err(error)) => {
                    tracing::warn!(%error, "{failure}");
                    set_buttons(&held, true);
                    if let Some(button) = weak_button.upgrade() {
                        crate::support::widgets::refocus(&button);
                        crate::support::widgets::toast_near(
                            &button,
                            &gettextrs::gettext("The homeserver refused the request. Try again."),
                        );
                    }
                }
            }
        });
    });
}

// An invite or knock someone answered first: nothing was sent.
fn settle_answered(row: &adw::ExpanderRow) {
    row.set_subtitle(&gettextrs::gettext("Already answered"));
    row.set_sensitive(false);
}

// Marks a button that [`connect_response_click`] wired. No style uses it.
const RESPONSE_CLASS: &str = "request-answer";

// `button` and each answer beside it in its parent, held weakly. Another button there, such as the
// knock banner's profile button, isn't an answer.
fn responses_beside(button: &gtk::Button) -> Vec<glib::WeakRef<gtk::Button>> {
    let Some(parent) = button.parent() else {
        return vec![button.downgrade()];
    };
    let mut child = parent.first_child();
    let mut found = Vec::new();
    while let Some(widget) = child {
        if let Some(beside) = widget
            .downcast_ref::<gtk::Button>()
            .filter(|beside| *beside == button || beside.has_css_class(RESPONSE_CLASS))
        {
            found.push(beside.downgrade());
        }
        child = widget.next_sibling();
    }
    found
}

fn set_buttons(buttons: &[glib::WeakRef<gtk::Button>], sensitive: bool) {
    for button in buttons.iter().filter_map(glib::WeakRef::upgrade) {
        button.set_sensitive(sensitive);
    }
}

// A request's context costs a request of its own and waits until the user asks.
fn expand_once(row: &adw::ExpanderRow, fill: impl Fn(&adw::ExpanderRow) + 'static) {
    let filled = std::rc::Rc::new(std::cell::Cell::new(false));
    row.connect_expanded_notify(move |row| {
        if !row.is_expanded() || filled.replace(true) {
            return;
        }
        fill(row);
    });
}

// On a narrow window the buttons wrap to two lines so the row name keeps its width.
fn response_box() -> adw::WrapBox {
    adw::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .valign(gtk::Align::Center)
        .build()
}

fn action_button(label: &str, destructive: bool) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.add_css_class("pill");
    button.set_valign(gtk::Align::Center);
    if destructive {
        button.add_css_class("destructive-action");
    } else {
        button.add_css_class("suggested-action");
    }
    button
}

#[cfg(test)]
mod tests {
    use super::{action_button, connect_response_click};
    use adw::prelude::*;

    thread_local! {
        static FILLED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    fn record_fill(group: &adw::PreferencesGroup, _: &std::rc::Rc<()>) {
        FILLED.with(|filled| filled.borrow_mut().push(group.title().to_string()));
    }

    fn filled() -> Vec<String> {
        FILLED.with(|filled| filled.borrow().clone())
    }

    fn text(title: &str) -> super::PageText {
        super::PageText {
            group_title: title.to_owned(),
            description: String::new(),
            page_title: title.to_owned(),
            icon: "mail-unread-symbolic",
        }
    }

    #[test]
    fn shown_page_refills_on_change() {
        skip_without_gtk!();
        let app = crate::application::MatrixClientApplication::new(
            "io.github.ceearrbee.Breve.Test",
            gtk::gio::ApplicationFlags::NON_UNIQUE,
        );
        app.set_default();
        let shell = super::sidebar_window::build("Requests");
        super::add_live_page(&shell, &std::rc::Rc::new(()), text("Shown"), record_fill);
        super::add_live_page(&shell, &std::rc::Rc::new(()), text("Later"), record_fill);
        assert_eq!(filled(), ["Shown"], "first page shows");

        crate::application::emit(crate::application::Signal::Knocks);
        assert_eq!(filled(), ["Shown", "Shown"], "shown page refills");

        let later = shell
            .stack
            .pages()
            .item(1)
            .and_downcast::<adw::ViewStackPage>()
            .expect("the second page")
            .child();
        shell.stack.set_visible_child(&later);
        assert_eq!(filled(), ["Shown", "Shown", "Later"]);
        crate::application::emit(crate::application::Signal::Knocks);
        assert_eq!(filled().len(), 5, "both pages fill again");
        drop(app);
    }

    fn settle_or_give_up(done: &std::rc::Rc<std::cell::Cell<bool>>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !done.get() && std::time::Instant::now() < deadline {
            crate::test_support::pump();
        }
    }

    #[test]
    fn successful_answer_settles_button() {
        skip_without_gtk!();
        let row = adw::ActionRow::new();
        let button = gtk::Button::new();
        let settled = std::rc::Rc::new(std::cell::Cell::new(false));
        connect_response_click(
            &button,
            &row,
            || async { Ok::<(), String>(()) },
            {
                let settled = settled.clone();
                move |_: &adw::ActionRow, ()| settled.set(true)
            },
            "the test answer failed",
        );

        button.emit_clicked();
        assert!(!button.is_sensitive(), "the button stayed disabled");
        settle_or_give_up(&settled);
        assert!(settled.get(), "success reported nothing");
        assert!(!button.is_sensitive(), "settled answer re-enabled button");
    }

    #[test]
    fn settled_gets_answer_value() {
        skip_without_gtk!();
        let row = adw::ActionRow::new();
        let button = gtk::Button::new();
        let got = std::rc::Rc::new(std::cell::Cell::new(None));
        connect_response_click(
            &button,
            &row,
            || async { Ok::<bool, String>(false) },
            {
                let got = got.clone();
                move |_: &adw::ActionRow, sent: bool| got.set(Some(sent))
            },
            "the test answer failed",
        );

        button.emit_clicked();
        assert!(crate::test_support::pump_until(|| got.get().is_some()));
        assert_eq!(got.get(), Some(false), "nothing sent reads as sent");
    }

    #[test]
    fn pending_answer_disables_siblings() {
        skip_without_gtk!();
        let row = adw::ActionRow::new();
        let answers = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let profile = gtk::Button::new();
        let (invite, decline) = (gtk::Button::new(), gtk::Button::new());
        answers.append(&profile);
        answers.append(&invite);
        answers.append(&decline);
        for button in [&invite, &decline] {
            connect_response_click(
                button,
                &row,
                std::future::pending::<Result<(), String>>,
                |_: &adw::ActionRow, ()| {},
                "the test answer failed",
            );
        }
        invite.emit_clicked();
        assert!(!decline.is_sensitive(), "other answer disabled");
        assert!(profile.is_sensitive(), "non-answer button stays");
    }

    #[test]
    fn failed_answer_reenables_unsettled() {
        skip_without_gtk!();
        let row = adw::ActionRow::new();
        let button = gtk::Button::new();
        let settled = std::rc::Rc::new(std::cell::Cell::new(false));
        let back = std::rc::Rc::new(std::cell::Cell::new(false));
        button.connect_sensitive_notify({
            let back = back.clone();
            move |button| {
                if button.is_sensitive() {
                    back.set(true);
                }
            }
        });
        connect_response_click(
            &button,
            &row,
            || async { Err::<(), String>("no".to_owned()) },
            {
                let settled = settled.clone();
                move |_: &adw::ActionRow, ()| settled.set(true)
            },
            "the test answer failed",
        );

        button.emit_clicked();
        settle_or_give_up(&back);
        assert!(back.get(), "button not re-enabled");
        assert!(button.is_sensitive());
        assert!(!settled.get(), "failure reported outcome");
    }

    #[test]
    fn answer_in_flight_releases_row() {
        skip_without_gtk!();
        let row = adw::ActionRow::new();
        let weak = row.downgrade();
        let button = gtk::Button::new();
        connect_response_click(
            &button,
            &row,
            || async { Ok::<(), String>(()) },
            |_: &adw::ActionRow, ()| {
                unreachable!("the row went away, so nothing reports an outcome")
            },
            "the test answer failed",
        );

        button.emit_clicked();
        drop(row);
        assert!(weak.upgrade().is_none(), "answer kept row alive");
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
        while std::time::Instant::now() < deadline {
            crate::test_support::pump();
        }
    }

    #[test]
    fn action_button_style_follows_weight() {
        skip_without_gtk!();
        let accept = action_button("Accept", false);
        assert!(accept.has_css_class("suggested-action"));
        assert!(!accept.has_css_class("destructive-action"));

        let decline = action_button("Decline", true);
        assert!(decline.has_css_class("destructive-action"));
        assert!(!decline.has_css_class("suggested-action"));
    }
}
