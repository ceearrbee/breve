//! Poll card of a row: the question, a bar per answer, the total and the state.

use super::*;
use crate::chat::helpers::clip_text;
use crate::models::PollData;

// Remote text has no bound of its own, so the label shows at most this many characters.
const QUESTION_CHARS: usize = 500;
const ANSWER_CHARS: usize = 500;

/// What an answer shows of its votes. `None` while an undisclosed poll is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::chat) struct Share {
    pub count: usize,
    pub percent: u32,
}

/// The share of `count` in `total`, rounded. 0 for a poll with no votes.
pub(in crate::chat) fn share(count: usize, total: usize) -> Share {
    let percent = (count * 100 + total / 2)
        .checked_div(total)
        .map_or(0, |p| u32::try_from(p).unwrap_or(100));
    Share { count, percent }
}

pub(in crate::chat) fn footer_text(poll: &PollData, voters: usize) -> String {
    let mut parts = vec![crate::support::i18n::ngettext(
        "{n} vote",
        "{n} votes",
        voters,
    )];
    if poll.ended {
        parts.push(gettextrs::gettext("Ended"));
    } else if poll.undisclosed {
        parts.push(gettextrs::gettext("Results appear when the poll ends"));
    } else if poll.max_selections > 1 {
        parts.push(
            gettextrs::gettext("You can select {n} answers")
                .replace("{n}", &poll.max_selections.to_string()),
        );
    }
    parts.join(" · ")
}

/// Whether the counts show: at the end, or at once for a disclosed poll.
pub(in crate::chat) const fn counts_visible(poll: &PollData) -> bool {
    poll.ended || !poll.undisclosed
}

impl ChatRow {
    pub(in crate::chat::row) fn build_poll(&self, item: &TimelineItemObject) {
        let imp = self.imp();
        let card = self.extras().poll_box.get();
        crate::support::widgets::empty_box(&card);
        let Some(poll) = item.poll() else {
            return;
        };
        let own = imp.own_user_id.borrow().clone();
        // The creator, or a moderator (redact power) of an unstable poll, can close it.
        let can_end = can_end_poll(&own, &poll, imp.power.can_redact_others());
        let weak = self.downgrade();
        fill_poll(&card, &poll, &own, can_end, move |action| {
            if let Some(row) = weak.upgrade() {
                row.fire(action);
            }
        });
        cap_poll_width(&card, imp.poll_measure.get());
    }
}

pub(in crate::chat) fn fill_poll(
    card: &gtk::Box,
    poll: &PollData,
    own: &str,
    can_end: bool,
    fire: impl Fn(RowAction) + Clone + 'static,
) {
    let question = gtk::Label::builder()
        .label(&*clip_text(&poll.question, QUESTION_CHARS))
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .css_classes(["heading", "poll-question"])
        .build();
    card.append(&question);

    // A voter counts once, even with more than one answer.
    let mut people: Vec<&String> = poll.answers.iter().flat_map(|a| &a.voters).collect();
    people.sort_unstable();
    people.dedup();
    let voters = people.len();
    let picks: usize = poll.answers.iter().map(|a| a.voters.len()).sum();
    let mine: Vec<String> = poll
        .answers
        .iter()
        .filter(|a| a.voters.iter().any(|voter| voter == own))
        .map(|a| a.id.clone())
        .collect();
    // The choice after all clicks so far. A second click before the echo of the first builds on it,
    // not on the choice that the card shows.
    let picked = std::rc::Rc::new(std::cell::RefCell::new(mine.clone()));
    for answer in &poll.answers {
        let shown = counts_visible(poll).then(|| share(answer.voters.len(), picks));
        let button = answer_button(&answer.text, shown, mine.contains(&answer.id));
        button.set_sensitive(!poll.ended);
        let (picked, fire) = (picked.clone(), fire.clone());
        let (event_id, id, max, stable) = (
            poll.event_id.clone(),
            answer.id.clone(),
            poll.max_selections,
            poll.stable,
        );
        button.connect_clicked(move |_| {
            let next = crate::models::next_selection(&picked.borrow(), &id, max);
            picked.replace(next.clone());
            fire(RowAction::Vote(event_id.clone(), next, stable));
        });
        card.append(&button);
    }

    let footer = gtk::Label::builder()
        .label(footer_text(poll, voters))
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dimmed", "caption", "poll-footer"])
        .build();
    card.append(&footer);

    if can_end {
        let end = gtk::Button::builder()
            .label(gettextrs::gettext("End Poll"))
            .halign(gtk::Align::Start)
            .css_classes(["flat", "poll-end"])
            .build();
        let close = RowAction::EndPoll(poll.event_id.clone(), poll.stable);
        end.connect_clicked(move |_| fire(close.clone()));
        card.append(&end);
    }
}

/// Limits each text of the poll card to the reading measure `chars`, which keeps the card no wider
/// than the body. 0 leaves the card unchanged.
pub(in crate::chat) fn cap_poll_width(card: &gtk::Box, chars: i32) {
    fn walk(widget: &gtk::Widget, chars: i32) {
        let mut child = widget.first_child();
        while let Some(current) = child {
            if let Some(label) = current.downcast_ref::<gtk::Label>() {
                if label.wraps() {
                    label.set_max_width_chars(chars);
                }
            }
            walk(&current, chars);
            child = current.next_sibling();
        }
    }
    if chars > 0 {
        walk(card.upcast_ref(), chars);
    }
}

/// Accessible name of an answer with its votes and share. The numbers go in first so a placeholder
/// in the answer text stays as is. The answer is remote text and is cut at [`ANSWER_CHARS`].
pub(in crate::chat) fn answer_label(text: &str, share: Share) -> String {
    crate::support::i18n::ngettext(
        "{answer}, {n} vote, {percent}%",
        "{answer}, {n} votes, {percent}%",
        share.count,
    )
    .replace("{percent}", &share.percent.to_string())
    .replace("{answer}", &clip_text(text, ANSWER_CHARS))
}

/// Button that casts one vote: a check on your own choice, the answer, its count and share, and a
/// share bar. The label must wrap. A non-wrapping label sets the row's minimum width, `Adw.TabView`
/// measures every page, and one long answer would widen the window.
pub(in crate::chat) fn answer_button(
    text: &str,
    shown: Option<Share>,
    chosen: bool,
) -> gtk::Button {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let check = gtk::Image::from_icon_name("object-select-symbolic");
    check.add_css_class("poll-check");
    // Opacity rather than visibility keeps the space, which lines answers up with and without a check.
    check.set_opacity(if chosen { 1.0 } else { 0.0 });
    line.append(&check);
    let label = gtk::Label::builder()
        .label(&*clip_text(text, ANSWER_CHARS))
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        // A word longer than the pane, such as a URL, breaks inside itself.
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .build();
    line.append(&label);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.append(&line);
    let mut name = clip_text(text, ANSWER_CHARS).into_owned();
    if let Some(share) = shown {
        let count = gtk::Label::builder()
            .label(format!("{} · {}%", share.count, share.percent))
            .valign(gtk::Align::Start)
            .css_classes(["dimmed", "caption", "numeric"])
            .build();
        line.append(&count);
        let bar = gtk::ProgressBar::builder()
            .fraction(f64::from(share.percent) / 100.0)
            .css_classes(["poll-bar"])
            .build();
        column.append(&bar);
        name = answer_label(text, share);
    }
    let button = gtk::Button::builder()
        .child(&column)
        .css_classes(["flat", "poll-answer"])
        .build();
    if chosen {
        button.add_css_class("chosen");
    }
    button.update_property(&[gtk::accessible::Property::Label(&name)]);
    button.update_state(&[gtk::accessible::State::Pressed(if chosen {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    })]);
    button
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{PollAnswer, PollData};

    fn poll(ended: bool, undisclosed: bool, max_selections: u64) -> PollData {
        PollData {
            ended,
            undisclosed,
            max_selections,
            answers: vec![PollAnswer::default()],
            ..PollData::default()
        }
    }

    #[test]
    fn share_rounds_nobody_is_zero() {
        assert_eq!(share(0, 0).percent, 0);
        assert_eq!(share(1, 3).percent, 33);
        assert_eq!(share(2, 3).percent, 67);
        assert_eq!(share(3, 3).percent, 100);
    }

    #[test]
    fn footer_counts_votes_and_state() {
        assert_eq!(footer_text(&poll(false, false, 1), 1), "1 vote");
        assert_eq!(footer_text(&poll(true, false, 1), 2), "2 votes · Ended");
        assert_eq!(
            footer_text(&poll(false, true, 1), 0),
            "0 votes · Results appear when the poll ends"
        );
        assert_eq!(
            footer_text(&poll(false, false, 3), 4),
            "4 votes · You can select 3 answers"
        );
    }

    #[test]
    fn answer_label_has_literal_placeholders() {
        assert_eq!(
            answer_label(
                "Yes",
                Share {
                    count: 2,
                    percent: 40
                }
            ),
            "Yes, 2 votes, 40%"
        );
        assert_eq!(
            answer_label(
                "Pick {n} or {votes}",
                Share {
                    count: 1,
                    percent: 7
                }
            ),
            "Pick {n} or {votes}, 1 vote, 7%"
        );
    }

    // Remote text has no bound, and one event can hold 60 KB.
    #[test]
    fn long_answer_cut_with_ellipsis() {
        let share = Share {
            count: 1,
            percent: 50,
        };
        let name = answer_label(&"a".repeat(60_000), share);
        assert_eq!(name, format!("{}…, 1 vote, 50%", "a".repeat(ANSWER_CHARS)));
        let edge = "é".repeat(ANSWER_CHARS);
        assert_eq!(answer_label(&edge, share), format!("{edge}, 1 vote, 50%"));
    }

    #[test]
    fn poll_card_cuts_long_text() {
        skip_without_gtk!();
        let mut long = lunch(false, false);
        long.question = "q".repeat(60_000);
        long.answers[0].text = "a".repeat(60_000);
        for undisclosed in [false, true] {
            long.undisclosed = undisclosed;
            let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
            fill_poll(&card, &long, "@bob:example.org", false, |_| {});
            let labels = widgets_of::<gtk::Label>(card.upcast_ref());
            let longest = labels
                .iter()
                .map(|label| label.text().chars().count())
                .max()
                .unwrap_or_default();
            assert_eq!(longest, QUESTION_CHARS.max(ANSWER_CHARS) + 1);
            assert!(labels[0].text().ends_with('…'), "the question");
        }
    }

    #[test]
    fn vote_and_end_carry_kind() {
        skip_without_gtk!();
        let mut stable = lunch(false, false);
        stable.stable = true;
        let fired = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let sink = fired.clone();
        fill_poll(&card, &stable, "@bob:example.org", true, move |action| {
            sink.borrow_mut().push(action);
        });
        for button in widgets_of::<gtk::Button>(card.upcast_ref()) {
            button.emit_clicked();
        }
        let fired = fired.borrow();
        assert!(matches!(
            &fired[1],
            RowAction::Vote(id, answers, true) if id == "$poll" && answers == &["b".to_owned()]
        ));
        assert!(matches!(fired.last(), Some(RowAction::EndPoll(id, true)) if id == "$poll"));
    }

    #[test]
    fn second_quick_click_adds_to_first() {
        skip_without_gtk!();
        let mut more = lunch(false, false);
        more.max_selections = 3;
        let fired = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let sink = fired.clone();
        fill_poll(&card, &more, "@carol:example.org", false, move |action| {
            sink.borrow_mut().push(action);
        });
        let buttons = widgets_of::<gtk::Button>(card.upcast_ref());
        buttons[0].emit_clicked();
        buttons[2].emit_clicked();
        let fired = fired.borrow();
        assert!(matches!(
            &fired[1],
            RowAction::Vote(_, answers, _) if answers == &["b", "a", "c"].map(str::to_owned)
        ));
    }

    #[test]
    fn undisclosed_hides_counts_until_end() {
        assert!(counts_visible(&poll(false, false, 1)));
        assert!(!counts_visible(&poll(false, true, 1)));
        assert!(counts_visible(&poll(true, true, 1)));
    }

    fn lunch(ended: bool, undisclosed: bool) -> PollData {
        let answer = |id: &str, text: &str, voters: &[&str]| PollAnswer {
            id: id.into(),
            text: text.into(),
            voters: voters.iter().map(|v| (*v).to_owned()).collect(),
        };
        PollData {
            event_id: "$poll".into(),
            sender_id: "@alice:example.org".into(),
            question: "Where do we eat on Friday?".into(),
            ended,
            undisclosed,
            max_selections: 1,
            answers: vec![
                answer(
                    "a",
                    "The noodle place",
                    &[
                        "@alice:example.org",
                        "@bob:example.org",
                        "@dave:example.org",
                    ],
                ),
                answer(
                    "b",
                    "The new taco truck on the corner",
                    &["@carol:example.org"],
                ),
                answer("c", "Bring lunch from home", &[]),
            ],
            ..PollData::default()
        }
    }

    fn widgets_of<T: IsA<gtk::Widget>>(root: &gtk::Widget) -> Vec<T> {
        let mut found = Vec::new();
        let mut child = root.first_child();
        while let Some(current) = child {
            if let Some(hit) = current.downcast_ref::<T>() {
                found.push(hit.clone());
            }
            found.extend(widgets_of::<T>(&current));
            child = current.next_sibling();
        }
        found
    }

    #[test]
    fn card_bars_and_end_button() {
        skip_without_gtk!();
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        fill_poll(
            &card,
            &lunch(false, false),
            "@bob:example.org",
            true,
            |_| {},
        );
        let bars = widgets_of::<gtk::ProgressBar>(card.upcast_ref());
        assert_eq!(bars.len(), 3);
        assert!((bars[0].fraction() - 0.75).abs() < f64::EPSILON);
        let buttons = widgets_of::<gtk::Button>(card.upcast_ref());
        assert_eq!(buttons.len(), 4, "three answers and End Poll");
        assert!(
            buttons[0].has_css_class("chosen"),
            "Bob voted for the first"
        );
        assert!(!buttons[1].has_css_class("chosen"));
    }

    #[test]
    fn undisclosed_hides_bars_ended_votes() {
        skip_without_gtk!();
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        fill_poll(
            &card,
            &lunch(false, true),
            "@bob:example.org",
            false,
            |_| {},
        );
        assert!(widgets_of::<gtk::ProgressBar>(card.upcast_ref()).is_empty());
        let card = gtk::Box::new(gtk::Orientation::Vertical, 4);
        fill_poll(&card, &lunch(true, true), "@bob:example.org", false, |_| {});
        assert_eq!(widgets_of::<gtk::ProgressBar>(card.upcast_ref()).len(), 3);
        let buttons = widgets_of::<gtk::Button>(card.upcast_ref());
        assert!(
            buttons.iter().all(|b| !b.is_sensitive()),
            "ended poll disabled"
        );
    }

    #[test]
    #[ignore = "writes PNG files; run it to look at a poll"]
    fn render_poll_figures() {
        skip_without_gtk!();
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        crate::home::figures::load_style();
        let manager = adw::StyleManager::default();
        for (mode, scheme) in [
            ("light", adw::ColorScheme::ForceLight),
            ("dark", adw::ColorScheme::ForceDark),
        ] {
            manager.set_color_scheme(scheme);
            for (name, poll) in [
                ("open", lunch(false, false)),
                ("hidden", lunch(false, true)),
            ] {
                let card = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .spacing(4)
                    .css_classes(["card", "poll"])
                    .valign(gtk::Align::Start)
                    .build();
                fill_poll(&card, &poll, "@bob:example.org", true, |_| {});
                cap_poll_width(&card, 40);
                let frame = gtk::Box::builder()
                    .css_classes(["view", "message-list"])
                    .build();
                card.set_margin_top(12);
                card.set_margin_start(12);
                card.set_margin_end(12);
                frame.append(&card);
                crate::home::figures::render(
                    &frame,
                    420,
                    300,
                    &format!("{directory}/poll-{name}-{mode}.png"),
                );
            }
        }
    }
}
