//! Text for onboarding, one `gettext` call per string: `xgettext` can't follow variables.
//! A text says what a thing is and one thing to do, never a shortcut.

mod checklist;
mod coach;
mod tips;
mod tour;
mod walks;

pub(crate) use checklist::{
    checklist_done_label, checklist_label, checklist_progress, checklist_title,
};
pub(crate) use coach::coach_copy;
pub(crate) use tips::{tip_copy, tip_title};
pub(crate) use tour::{pages, PageAction, TourPage, TourSection};
pub(crate) use walks::{sidebar_pages, walk_offer, walk_summary, walk_title};
