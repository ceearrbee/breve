//! Emoji tab of the expression picker: a Recent row over a grid of all emoji.

use super::*;

// Shows the hint for the emoji under the pointer or focus. The flag is `true` on enter and
// `false` on leave.
type ShowHint = std::rc::Rc<dyn Fn(&str, bool)>;

// Base emoji with search key (name plus shortcodes). Skin tones collapse to the default.
static EMOJI: std::sync::LazyLock<Vec<(&'static emojis::Emoji, String)>> =
    std::sync::LazyLock::new(|| {
        emojis::Group::iter()
            .flat_map(|group| group.emojis())
            .filter(|emoji| {
                !emoji
                    .skin_tone()
                    .is_some_and(|tone| tone != emojis::SkinTone::Default)
            })
            .map(|emoji| {
                // A shortcode is already case-folded.
                let mut key = super::expression::search_key(emoji.name());
                for shortcode in emoji.shortcodes() {
                    key.push(' ');
                    key.push_str(shortcode);
                }
                (emoji, key)
            })
            .collect()
    });

const TONES: [emojis::SkinTone; 6] = [
    emojis::SkinTone::Default,
    emojis::SkinTone::Light,
    emojis::SkinTone::MediumLight,
    emojis::SkinTone::Medium,
    emojis::SkinTone::MediumDark,
    emojis::SkinTone::Dark,
];

/// `glyph` in each of the six skin tones, default first. Empty for an emoji with no tones. A
/// two-person emoji gets one tone on both.
pub(super) fn tone_variants(glyph: &str) -> Vec<&'static str> {
    let Some(emoji) = emojis::get(glyph).filter(|emoji| emoji.skin_tone().is_some()) else {
        return Vec::new();
    };
    TONES
        .iter()
        .filter_map(|tone| emoji.with_skin_tone(*tone))
        .map(emojis::Emoji::as_str)
        .collect()
}

impl super::ChatView {
    /// Picks go to the open picker's target.
    pub(super) fn emoji_grid(
        &self,
        hint: &gtk::Label,
        needle: std::rc::Rc<std::cell::RefCell<String>>,
    ) -> (gtk::GridView, gtk::CustomFilter) {
        emoji_grid_view(self.emoji_pick_handler(), hint_sink(hint), needle)
    }

    /// Sends a pick to the open picker's target and counts one use for the Recent row.
    pub(super) fn emoji_pick_handler(&self) -> std::rc::Rc<dyn Fn(&str)> {
        let view = self.downgrade();
        std::rc::Rc::new(move |glyph: &str| {
            let Some(view) = view.upgrade() else {
                return;
            };
            crate::domain::recent_emoji::record(glyph);
            match view.imp().picker.target() {
                PickTarget::Send => view.insert_into_composer(glyph),
                PickTarget::React(id) => {
                    view.send_command(TimelineCommand::ToggleReaction(id, glyph.to_owned()));
                }
            }
        })
    }

    /// Fills the Recent section each time the tab shows. It stays hidden while the search has text
    /// or there are no recents.
    pub(super) fn setup_recent_emoji(
        &self,
        tab: &gtk::Box,
        hint: &gtk::Label,
        search: &gtk::SearchEntry,
    ) {
        let flow = Self::make_picker_flow(7, 9);
        flow.set_column_spacing(0);
        flow.set_row_spacing(0);
        flow.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Recent",
        ))]);
        let heading = gtk::Label::builder()
            .label(gettextrs::gettext("Recent"))
            .xalign(0.0)
            .margin_start(8)
            .css_classes(["dimmed", "caption-heading"])
            .build();
        let section = gtk::Box::new(gtk::Orientation::Vertical, 2);
        section.append(&heading);
        section.append(&flow);
        section.set_visible(false);
        tab.prepend(&section);

        let (on_pick, on_show) = (self.emoji_pick_handler(), hint_sink(hint));
        let sync = std::rc::Rc::new(glib::clone!(
            #[weak]
            section,
            #[weak]
            flow,
            #[weak]
            search,
            move || {
                section.set_visible(flow.first_child().is_some() && search.text().is_empty());
            }
        ));
        tab.connect_map(glib::clone!(
            #[strong]
            sync,
            #[weak]
            flow,
            move |_| {
                flow.remove_all();
                for glyph in crate::domain::recent_emoji::shown() {
                    let cell = emoji_cell(on_pick.clone(), on_show.clone());
                    show_emoji(&cell, &glyph);
                    flow.append(&cell);
                }
                sync();
            }
        ));
        search.connect_search_changed(move |_| sync());
    }
}

/// Returns the label and its holder. Popover width follows its content, so a long name could
/// shift the grid. The holder requests no width and the label ellipsizes to what it gets.
pub(super) fn hint_line() -> (gtk::Label, gtk::ScrolledWindow) {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dimmed", "caption"])
        .build();
    let holder = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .focusable(false)
        .margin_start(8)
        .margin_end(8)
        .margin_bottom(4)
        .child(&label)
        .build();
    (label, holder)
}

// Clears only its own line: a leave can arrive after the next enter.
fn hint_sink(hint: &gtk::Label) -> ShowHint {
    std::rc::Rc::new(weak!(hint, move |text: &str, on: bool| {
        if on {
            hint.set_label(text);
        } else if hint.label() == text {
            hint.set_label("");
        }
    }))
}

// Builds only the visible cells (grid view), not a button for each of ~2000 emoji.
fn emoji_grid_view(
    on_pick: std::rc::Rc<dyn Fn(&str)>,
    on_show: ShowHint,
    needle: std::rc::Rc<std::cell::RefCell<String>>,
) -> (gtk::GridView, gtk::CustomFilter) {
    let glyphs: Vec<&str> = EMOJI.iter().map(|(emoji, _)| emoji.as_str()).collect();
    let keys: std::collections::HashMap<&'static str, &'static str> = EMOJI
        .iter()
        .map(|(emoji, key)| (emoji.as_str(), key.as_str()))
        .collect();
    let filter = gtk::CustomFilter::new(move |item| {
        let needle = needle.borrow();
        needle.is_empty()
            || item
                .downcast_ref::<gtk::StringObject>()
                .and_then(|glyph| keys.get(glyph.string().as_str()).copied())
                .is_some_and(|key| key.contains(needle.as_str()))
    });
    let model =
        gtk::FilterListModel::new(Some(gtk::StringList::new(&glyphs)), Some(filter.clone()));
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        // The button takes focus, but the cell around it doesn't.
        item.set_focusable(false);
        item.set_activatable(false);
        item.set_child(Some(&emoji_cell(on_pick.clone(), on_show.clone())));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let glyph = item.item().and_downcast::<gtk::StringObject>();
        if let (Some(button), Some(glyph)) = (item.child().and_downcast::<gtk::Button>(), glyph) {
            show_emoji(&button, &glyph.string());
        }
    });
    let grid = gtk::GridView::new(Some(gtk::NoSelection::new(Some(model))), Some(factory));
    grid.set_min_columns(7);
    grid.set_max_columns(9);
    grid.add_css_class("emoji-grid");
    (grid, filter)
}

// Hover and focus arrive as one signal, so keyboard and pointer get the same hint.
fn plain_cell(on_pick: std::rc::Rc<dyn Fn(&str)>, on_show: ShowHint) -> gtk::Button {
    let button = gtk::Button::new();
    button.set_has_frame(false);
    button.add_css_class("emoji-button");
    button.connect_state_flags_changed(move |button, _| {
        let flags = button.state_flags();
        let on =
            flags.contains(gtk::StateFlags::PRELIGHT) || flags.contains(gtk::StateFlags::FOCUSED);
        if let Some(hint) = button.tooltip_text() {
            on_show(&hint, on);
        }
    });
    button.connect_clicked(move |button| {
        if let Some(glyph) = button.label() {
            on_pick(&glyph);
        }
        super::ChatView::close_containing_popover(button);
    });
    button
}

// [`plain_cell`] plus skin tones on right-click, touch long press, Menu key or Shift+F10.
fn emoji_cell(on_pick: std::rc::Rc<dyn Fn(&str)>, on_show: ShowHint) -> gtk::Button {
    let button = plain_cell(on_pick.clone(), on_show.clone());
    let open: std::rc::Rc<dyn Fn(&gtk::Button)> =
        std::rc::Rc::new(move |button| show_tones(button, &on_pick, &on_show));
    let click = gtk::GestureClick::builder().button(3).build();
    click.connect_pressed(glib::clone!(
        #[weak]
        button,
        #[strong]
        open,
        move |_, _, _, _| open(&button)
    ));
    button.add_controller(click);
    crate::support::platform::on_long_press(
        &button,
        glib::clone!(
            #[weak]
            button,
            #[strong]
            open,
            move |_, _| open(&button)
        ),
    );
    let keys = gtk::ShortcutController::new();
    for key in ["Menu", "<Shift>F10"] {
        keys.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(key),
            Some(gtk::CallbackAction::new(glib::clone!(
                #[weak]
                button,
                #[strong]
                open,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _| {
                    open(&button);
                    glib::Propagation::Stop
                }
            ))),
        ));
    }
    button.add_controller(keys);
    button
}

// Nothing opens for an emoji with no tones, and a pick goes where a cell pick goes.
fn show_tones(button: &gtk::Button, on_pick: &std::rc::Rc<dyn Fn(&str)>, on_show: &ShowHint) {
    let Some(glyph) = button.label() else {
        return;
    };
    let variants = tone_variants(&glyph);
    if variants.is_empty() || tones_open(button) {
        return;
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    for variant in variants {
        let cell = plain_cell(on_pick.clone(), on_show.clone());
        show_emoji(&cell, variant);
        row.append(&cell);
    }
    let popover = gtk::Popover::new();
    popover.set_child(Some(&row));
    popover.set_parent(button);
    crate::support::widgets::unparent_when_closed(&popover);
    popover.popup();
}

fn tones_open(button: &gtk::Button) -> bool {
    let mut child = button.first_child();
    while let Some(widget) = child {
        if widget.is::<gtk::Popover>() && widget.is_visible() {
            return true;
        }
        child = widget.next_sibling();
    }
    false
}

// Name and shortcode go in the tooltip and to screen readers.
fn show_emoji(button: &gtk::Button, glyph: &str) {
    button.set_label(glyph);
    let hint = emojis::get(glyph).map_or_else(String::new, |emoji| {
        emoji_hint(emoji.name(), emoji.shortcodes().next())
    });
    button.set_tooltip_text(Some(&hint));
    button.update_property(&[gtk::accessible::Property::Label(&hint)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_right_click_opens_one_popover() {
        skip_without_gtk!();
        let window = gtk::Window::new();
        let button = gtk::Button::with_label("👍");
        window.set_child(Some(&button));
        window.present();
        crate::test_support::pump();
        let on_pick: std::rc::Rc<dyn Fn(&str)> = std::rc::Rc::new(|_| {});
        let on_show: ShowHint = std::rc::Rc::new(|_, _| {});
        show_tones(&button, &on_pick, &on_show);
        show_tones(&button, &on_pick, &on_show);
        crate::test_support::pump();
        let mut popovers = 0;
        let mut child = button.first_child();
        while let Some(widget) = child {
            popovers += usize::from(widget.is::<gtk::Popover>());
            child = widget.next_sibling();
        }
        assert_eq!(popovers, 1);
        window.destroy();
    }

    #[test]
    fn hover_and_focus_name_emoji() {
        skip_without_gtk!();
        let hint = gtk::Label::new(None);
        let button = emoji_cell(std::rc::Rc::new(|_| {}), hint_sink(&hint));
        show_emoji(&button, "😀");

        assert_eq!(hint.label(), "", "the line starts empty");
        button.set_state_flags(gtk::StateFlags::PRELIGHT, false);
        let pointed = hint.label().to_string();
        assert!(pointed.contains(':'), "hint has shortcode: {pointed}");
        assert_eq!(
            pointed,
            button.tooltip_text().unwrap_or_default(),
            "hint matches tooltip"
        );
        button.unset_state_flags(gtk::StateFlags::PRELIGHT);
        assert_eq!(hint.label(), "", "line empties");

        button.set_state_flags(gtk::StateFlags::FOCUSED, false);
        assert_eq!(hint.label(), pointed);
    }

    #[test]
    fn hint_line_size_ignores_text() {
        skip_without_gtk!();
        let (hint, holder) = hint_line();
        let size = || {
            (
                holder.measure(gtk::Orientation::Horizontal, -1).1,
                holder.measure(gtk::Orientation::Vertical, -1).1,
            )
        };
        let empty = size();
        hint.set_label("smiling face with open hands and three hearts: :smiling_face_with_hearts:");
        assert_eq!(size(), empty);
        assert!(empty.1 > 0, "empty line height");
        assert!(!holder.is_focusable(), "line skips Tab");
    }

    #[test]
    fn tone_variants_six_or_none() {
        let wave = tone_variants("👋");
        assert_eq!(wave.len(), 6);
        assert_eq!(wave[0], "👋");
        assert_eq!(wave[5], "👋🏿");
        assert_eq!(tone_variants("👋🏽"), wave, "family lookup");
        let couple = tone_variants("🧑‍🤝‍🧑");
        assert_eq!(couple.len(), 6, "couple tones");
        assert!(tone_variants("😀").is_empty());
        assert!(tone_variants("not an emoji").is_empty());
    }

    #[test]
    fn search_filters_emoji_grid() {
        skip_without_gtk!();
        let needle = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let (grid, filter) = emoji_grid_view(
            std::rc::Rc::new(|_| {}),
            std::rc::Rc::new(|_, _| {}),
            needle.clone(),
        );
        let shown = || grid.model().map_or(0, |model| model.n_items());
        let all = shown();
        assert!(all > 1000, "every base emoji: {all}");

        *needle.borrow_mut() = super::super::expression::search_key("grinning");
        filter.changed(gtk::FilterChange::MoreStrict);
        let found = shown();
        assert!(found > 0 && found < 20, "a few grinning faces: {found}");

        needle.borrow_mut().clear();
        filter.changed(gtk::FilterChange::LessStrict);
        assert_eq!(shown(), all);
    }

    #[test]
    fn stale_leave_leaves_other_hint() {
        skip_without_gtk!();
        let hint = gtk::Label::new(None);
        let sink = hint_sink(&hint);
        sink("grinning face  :grinning:", true);
        sink("winking face  :wink:", true);
        sink("grinning face  :grinning:", false);
        assert_eq!(hint.label(), "winking face  :wink:");
    }
}
