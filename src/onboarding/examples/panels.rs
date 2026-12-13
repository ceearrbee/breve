//! Interactive examples of a conversation's side panels and a room's settings. Each is a small
//! working copy with sample content that plays until the user clicks it.

use adw::prelude::*;

use super::{autoplay, heading, padded, text, with_hint};
use crate::shell::samples;

struct Panel {
    icon: &'static str,
    name: String,
    build: fn() -> gtk::Widget,
}

fn panel_list() -> Vec<Panel> {
    vec![
        Panel {
            icon: "system-users-symbolic",
            name: gettextrs::gettext("Members"),
            build: members,
        },
        Panel {
            icon: "mail-reply-all-symbolic",
            name: gettextrs::gettext("Threads"),
            build: threads,
        },
        Panel {
            icon: "view-pin-symbolic",
            name: gettextrs::gettext("Pins"),
            build: pinned,
        },
    ]
}

fn panel_stack(panels: &[Panel]) -> gtk::Stack {
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .hhomogeneous(true)
        .build();
    for (index, panel) in panels.iter().enumerate() {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 6);
        page.set_margin_top(10);
        page.set_margin_start(10);
        page.set_margin_end(10);
        page.append(&heading(&panel.name));
        page.append(&(panel.build)());
        stack.add_named(&page, Some(&index.to_string()));
    }
    stack.set_size_request(170, -1);
    stack
}

fn bar() -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.set_margin_top(6);
    bar.set_margin_bottom(6);
    bar.set_margin_start(10);
    bar.set_margin_end(6);
    let name = gettextrs::gettext("Book Club");
    bar.append(&adw::Avatar::new(24, Some(&name), true));
    let title = text(&name, &["heading"]);
    title.set_hexpand(true);
    bar.append(&title);
    bar
}

// A second click on the active panel's button closes it.
fn panel_button(
    index: usize,
    panel: &Panel,
    first: Option<&gtk::ToggleButton>,
    stack: &gtk::Stack,
    revealer: &gtk::Revealer,
) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .icon_name(panel.icon)
        .tooltip_text(panel.name.as_str())
        .build();
    button.add_css_class("flat");
    button.update_property(&[gtk::accessible::Property::Label(&panel.name)]);
    if let Some(first) = first {
        button.set_group(Some(first));
    }
    let (open_stack, open_revealer) = (stack.clone(), revealer.clone());
    button.connect_toggled(move |button| {
        if button.is_active() {
            open_stack.set_visible_child_name(&index.to_string());
            open_revealer.set_reveal_child(true);
        }
    });
    let close = revealer.clone();
    let click = gtk::GestureClick::new();
    // Weak reference: the button owns the gesture.
    let this = button.downgrade();
    click.connect_released(move |_, _, _, _| {
        let Some(this) = this.upgrade() else {
            return;
        };
        if this.is_active() && close.reveals_child() && close.is_child_revealed() {
            this.set_active(false);
            close.set_reveal_child(false);
        }
    });
    button.add_controller(click);
    button
}

pub(crate) fn panels() -> gtk::Widget {
    let panels = panel_list();
    let stack = panel_stack(&panels);
    // GTK propagates a row's expand flag to the revealer. Without `hexpand(false)`, a closed panel
    // takes half of the spare width.
    let revealer = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideLeft)
        .child(&stack)
        .hexpand(false)
        .build();
    revealer.add_css_class("onboarding-panel");

    let bar = bar();
    let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
    for (index, panel) in panels.iter().enumerate() {
        let button = panel_button(index, panel, buttons.first(), &stack, &revealer);
        bar.append(&button);
        buttons.push(button);
    }

    let chat = gtk::Box::new(gtk::Orientation::Vertical, 0);
    chat.set_hexpand(true);
    chat.append(&bar);
    chat.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    chat.append(&samples::still_messages(&samples::THREAD));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.append(&chat);
    row.append(&revealer);
    let frame = samples::framed_live(&row);

    let count = buttons.len();
    let (auto_buttons, auto_revealer) = (buttons, revealer);
    autoplay(&frame, 1800, move |step| {
        let index = step % (count + 1);
        if let Some(button) = auto_buttons.get(index) {
            button.set_active(true);
        } else {
            for button in &auto_buttons {
                button.set_active(false);
            }
            auto_revealer.set_reveal_child(false);
        }
    });
    with_hint(
        &frame,
        &gettextrs::gettext("Try it: select a header button to open a panel."),
    )
}

fn member(name: &str, role: Option<String>) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&adw::Avatar::new(24, Some(name), true));
    let label = text(name, &["caption"]);
    label.set_hexpand(true);
    row.append(&label);
    if let Some(role) = role {
        row.append(&text(&role, &["caption", "dimmed"]));
    }
    row
}

fn members() -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    column.append(&member(
        &gettextrs::gettext("Lena Novak"),
        Some(gettextrs::gettext("Admin")),
    ));
    column.append(&member(
        &gettextrs::gettext("Sam Okafor"),
        Some(gettextrs::gettext("Moderator")),
    ));
    column.append(&member(&gettextrs::gettext("Priya Shah"), None));
    column.append(&member(&gettextrs::gettext("You"), None));
    column.upcast()
}

fn threads() -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    for (root, count) in [
        (gettextrs::gettext("Which book do we read next?"), "4"),
        (gettextrs::gettext("Snacks for Thursday"), "2"),
    ] {
        let item = gtk::Box::new(gtk::Orientation::Vertical, 2);
        item.append(&text(&root, &["caption", "heading"]));
        item.append(&text(
            &gettextrs::gettext("{n} replies").replace("{n}", count),
            &["caption", "breve-ink"],
        ));
        column.append(&item);
    }
    column.upcast()
}

fn pinned() -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    column.append(&text(
        &gettextrs::gettext("Lena Novak: The meeting is at seven on Thursday."),
        &["caption"],
    ));
    column.append(&text(
        &gettextrs::gettext("Sam Okafor: The book list is in the files."),
        &["caption"],
    ));
    column.upcast()
}

// The pages in the Room Settings walk, shared by the example and the window.
fn room_settings_pages() -> Vec<(String, String)> {
    crate::onboarding::catalog::sidebar_pages(crate::onboarding::walks::WalkId::RoomSettings)
        .into_iter()
        .map(|(_, title, body)| (title, body))
        .collect()
}

pub(crate) fn room_settings() -> gtk::Widget {
    let pages = room_settings_pages();
    let count = pages.len();
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .build();
    let sidebar = gtk::ListBox::new();
    sidebar.add_css_class("navigation-sidebar");
    for (index, (name, meaning)) in pages.iter().enumerate() {
        let row = text(name, &[]);
        row.set_margin_top(4);
        row.set_margin_bottom(4);
        row.set_margin_start(6);
        sidebar.append(&row);
        let page = padded(gtk::Orientation::Vertical, 6);
        page.append(&text(name, &["title-4"]));
        page.append(&text(meaning, &["dimmed"]));
        stack.add_named(&page, Some(&index.to_string()));
    }
    sidebar.set_size_request(130, -1);
    let target = stack.clone();
    sidebar.connect_row_selected(move |_, row| {
        if let Some(row) = row {
            target.set_visible_child_name(&row.index().to_string());
        }
    });
    sidebar.select_row(sidebar.row_at_index(0).as_ref());
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.append(&sidebar);
    row.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    stack.set_hexpand(true);
    row.append(&stack);
    let frame = samples::framed_live(&row);
    let auto = sidebar;
    autoplay(&frame, 1600, move |step| {
        let index = i32::try_from(step % count).unwrap_or(0);
        auto.select_row(auto.row_at_index(index).as_ref());
    });
    with_hint(
        &frame,
        &gettextrs::gettext("Try it: select a page in the sidebar."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn bar_button_opens_its_panel() {
        skip_without_gtk!();
        let example = panels();
        // The message rows have their own toggle buttons. The bar's buttons have an icon.
        let buttons: Vec<gtk::ToggleButton> = collect::<gtk::ToggleButton>(&example)
            .into_iter()
            .filter(|button| button.icon_name().is_some())
            .collect();
        let revealer = collect::<gtk::Revealer>(&example).remove(0);
        let stack = collect::<gtk::Stack>(&example).remove(0);
        assert_eq!(buttons.len(), 3, "Members, Threads and Pins");
        assert!(!revealer.reveals_child());
        buttons[2].set_active(true);
        assert!(revealer.reveals_child());
        assert_eq!(stack.visible_child_name().as_deref(), Some("2"));
    }

    #[gtk::test]
    fn closed_panel_takes_no_width() {
        skip_without_gtk!();
        let revealer = collect::<gtk::Revealer>(&panels()).remove(0);
        assert!(!revealer.compute_expand(gtk::Orientation::Horizontal));
    }

    #[gtk::test]
    fn selecting_settings_page_shows_it() {
        skip_without_gtk!();
        let example = room_settings();
        let list = collect::<gtk::ListBox>(&example).remove(0);
        let stack = collect::<gtk::Stack>(&example).remove(0);
        list.select_row(list.row_at_index(3).as_ref());
        assert_eq!(stack.visible_child_name().as_deref(), Some("3"));
    }

    #[test]
    fn settings_example_lists_pages() {
        let titles: Vec<String> = room_settings_pages()
            .into_iter()
            .map(|(title, _)| title)
            .collect();
        assert_eq!(titles.len(), 5);
        assert_eq!(titles.first().map(String::as_str), Some("General"));
    }

    fn collect<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Vec<T> {
        let mut out: Vec<T> = widget.clone().downcast::<T>().into_iter().collect();
        let mut child = widget.first_child();
        while let Some(current) = child {
            out.extend(collect::<T>(&current));
            child = current.next_sibling();
        }
        out
    }
}
