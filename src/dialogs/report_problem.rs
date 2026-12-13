//! Builds a problem report for the issue page. The user copies it, or Breve copies it and opens
//! the page. Nothing is sent automatically, and diagnostics hold no message text or secrets.

use adw::prelude::*;

/// An empty part is left out.
pub(crate) fn report_text(happened: &str, expected: &str, diagnostics: Option<&str>) -> String {
    let mut parts = Vec::new();
    for (heading, text) in [
        (gettextrs::gettext("What happened"), happened.trim()),
        (gettextrs::gettext("What I expected"), expected.trim()),
    ] {
        if !text.is_empty() {
            parts.push(format!("### {heading}\n\n{text}"));
        }
    }
    if let Some(diagnostics) = diagnostics.map(str::trim).filter(|text| !text.is_empty()) {
        parts.push(format!(
            "### {}\n\n```\n{diagnostics}\n```",
            gettextrs::gettext("Diagnostics")
        ));
    }
    parts.join("\n\n")
}

fn text_field(label: &str) -> (gtk::Box, gtk::TextView) {
    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .accepts_tab(false)
        .build();
    view.update_property(&[gtk::accessible::Property::Label(label)]);
    let frame = gtk::ScrolledWindow::builder()
        .child(&view)
        .min_content_height(96)
        .css_classes(["card"])
        .build();
    let heading = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .css_classes(["heading"])
        .build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.append(&heading);
    column.append(&frame);
    (column, view)
}

fn text_of(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

pub(crate) fn present(parent: &impl IsA<gtk::Widget>) {
    let (happened_box, happened) = text_field(&gettextrs::gettext("What happened"));
    let (expected_box, expected) = text_field(&gettextrs::gettext("What you expected"));
    let diagnostics = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Add the diagnostics"))
        .subtitle(gettextrs::gettext(
            "The version, system information and the last lines of the log. The log contains no messages or secrets.",
        ))
        .active(true)
        .build();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).build();
    list.append(&diagnostics);
    let copy = gtk::Button::builder()
        .label(gettextrs::gettext("Copy Report"))
        .css_classes(["pill"])
        .build();
    let open = gtk::Button::builder()
        .label(gettextrs::gettext("Copy and Open Issues Page"))
        .css_classes(["pill", "suggested-action"])
        .build();
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    buttons.set_halign(gtk::Align::Center);
    buttons.append(&copy);
    buttons.append(&open);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&gtk::Label::builder()
        .label(gettextrs::gettext("Describe what happened to generate a report you can paste on the issue page. Nothing is sent automatically."))
        .wrap(true)
        .xalign(0.0)
        .build());
    content.append(&happened_box);
    content.append(&expected_box);
    content.append(&list);
    content.append(&buttons);
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    group.add(&content);
    page.add(&group);
    let window = crate::new_conversation::form_window(&gettextrs::gettext("Report a Problem"));
    crate::new_conversation::set_page(&window, &page);
    for (button, opens) in [(&copy, false), (&open, true)] {
        let (happened, expected, diagnostics) =
            (happened.clone(), expected.clone(), diagnostics.clone());
        button.connect_clicked(move |button| {
            // Disable the button until the report is ready. A second click then can't open a second
            // page.
            button.set_sensitive(false);
            let (happened, expected) = (text_of(&happened), text_of(&expected));
            let with_diagnostics = diagnostics.is_active();
            let memory = crate::support::metrics::diagnostics_line();
            let work = crate::support::runtime::spawn_blocking_tokio(move || {
                with_diagnostics.then(|| {
                    crate::logging::diagnostics::report(
                        &memory,
                        crate::logging::log_file_path().as_deref(),
                    )
                })
            });
            crate::support::widgets::when_ready(button, work, move |button, diagnostics| {
                button.set_sensitive(true);
                let diagnostics = diagnostics.unwrap_or_default();
                let text = report_text(&happened, &expected, diagnostics.as_deref());
                button.clipboard().set_text(&text);
                crate::support::widgets::toast_near(
                    button,
                    &gettextrs::gettext("Report copied. Paste it on the issue page."),
                );
                if opens {
                    crate::support::uri::open(&format!("{}/new", crate::config::ISSUES));
                }
            });
        });
    }
    window.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::report_text;

    #[test]
    fn report_leaves_out_empty_part() {
        let full = report_text("It froze", "It goes on", Some("version 1"));
        assert!(full.contains("### What happened\n\nIt froze"));
        assert!(full.contains("### What I expected\n\nIt goes on"));
        assert!(full.contains("```\nversion 1\n```"));
        let short = report_text("It froze", " ", None);
        assert!(!short.contains("expected") && !short.contains("Diagnostics"));
    }
}
