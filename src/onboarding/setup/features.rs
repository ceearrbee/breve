//! The Features step of Welcome Setup: master-detail area list with uncropped figures.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use super::ui::{clamp, on_style_change};

const AREAS: [(&str, &str, &str); 6] = [
    ("Windows and tabs", "tabs", "window-new-symbolic"),
    ("Conversations", "threads", "breve-conversation-symbolic"),
    ("Composer and media", "expression", "face-smile-symbolic"),
    ("Buddy list and Home", "home", "user-home-symbolic"),
    ("People and rooms", "profile", "system-users-symbolic"),
    (
        "Look and size",
        "appearance",
        "preferences-desktop-appearance-symbolic",
    ),
];

const FIGURES: &str = "/io/github/ceearrbee/Breve/help/figures/";

fn figure_resource(figure: &str, dark: bool) -> String {
    if dark {
        format!("resource://{FIGURES}dark/{figure}.png")
    } else {
        format!("resource://{FIGURES}{figure}.png")
    }
}

fn bullet_row(text: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let icon = gtk::Image::builder()
        .icon_name("object-select-symbolic")
        .pixel_size(14)
        .valign(gtk::Align::Start)
        .margin_top(2)
        .css_classes(["dim-label"])
        .build();
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .hexpand(true)
        .build();
    row.append(&icon);
    row.append(&label);
    row
}

fn detail_card(
    groups: &[crate::domain::features::Group],
) -> (gtk::Box, impl Fn(usize) + Clone + 'static) {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .hexpand(true)
        .css_classes(["card"])
        .build();
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(14)
        .margin_bottom(14)
        .margin_start(16)
        .margin_end(16)
        .build();
    card.append(&inner);

    let title = gtk::Label::builder()
        .xalign(0.0)
        .css_classes(["title-3"])
        .build();
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .height_request(180)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let frame = adw::Bin::builder()
        .css_classes(["feature-figure-frame"])
        .child(&picture)
        .build();
    let bullets = gtk::Box::new(gtk::Orientation::Vertical, 6);
    inner.append(&title);
    inner.append(&frame);
    inner.append(&bullets);

    let active_figure: Rc<RefCell<&'static str>> = Rc::new(RefCell::new(AREAS[0].1));
    let groups: Rc<Vec<crate::domain::features::Group>> = Rc::new(groups.to_vec());

    let refresh_picture = glib::clone!(
        #[weak]
        picture,
        #[strong]
        active_figure,
        move || {
            let dark = adw::StyleManager::default().is_dark();
            let fig = *active_figure.borrow();
            picture.set_file(Some(&gtk::gio::File::for_uri(&figure_resource(fig, dark))));
        }
    );
    on_style_change(&picture, refresh_picture.clone());

    let show = move |index: usize| {
        let Some((area_title, figure, _)) = AREAS.get(index) else {
            return;
        };
        title.set_label(area_title);
        *active_figure.borrow_mut() = figure;
        refresh_picture();
        crate::support::widgets::empty_box(&bullets);
        if let Some(group) = groups.iter().find(|g| g.title == *area_title) {
            for item in group.items.iter().take(3) {
                bullets.append(&bullet_row(item));
            }
        }
    };
    show(0);
    (card, show)
}

pub(super) fn features_page() -> gtk::Widget {
    let groups = crate::domain::features::groups();
    let sidebar = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["boxed-list"])
        .width_request(210)
        .valign(gtk::Align::Start)
        .build();
    let mut rows = Vec::with_capacity(AREAS.len());
    for (title, _, icon) in AREAS {
        let row = adw::ActionRow::builder()
            .title(title)
            .activatable(true)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        sidebar.append(&row);
        rows.push(row);
    }

    let (detail, show) = detail_card(&groups);
    let show = Rc::new(show);
    sidebar.connect_row_selected(move |_, row| {
        if let Some(row) = row {
            if let Ok(index) = usize::try_from(row.index()) {
                show(index);
            }
        }
    });
    if let Some(first) = rows.first() {
        sidebar.select_row(Some(first));
    }

    let split = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    split.append(&sidebar);
    split.append(&detail);

    let page = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(20)
        .margin_end(20)
        .valign(gtk::Align::Center)
        .build();
    page.append(&split);
    page.append(
        &gtk::Label::builder()
            .label(gettextrs::gettext("About, Features lists every feature."))
            .wrap(true)
            .justify(gtk::Justification::Center)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    clamp(&page, 760)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_area_is_feature_group() {
        let groups = crate::domain::features::groups();
        for (title, _, _) in AREAS {
            assert!(groups.iter().any(|group| group.title == title), "{title}");
        }
    }

    #[test]
    fn every_picture_in_bundle() {
        let bundle = include_str!("../../breve.gresource.xml");
        for (_, figure, _) in AREAS {
            assert!(
                bundle.contains(&format!("help/figures/{figure}.png")),
                "{figure}"
            );
            assert!(
                bundle.contains(&format!("help/figures/dark/{figure}.png")),
                "dark/{figure}"
            );
        }
    }
}
