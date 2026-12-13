//! The cards of a walk: the offer, then one coach mark for each step whose widget is on screen.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use super::{next_on_screen, should_offer, WalkId};
use crate::onboarding::card::{self, CardSpec};
use crate::onboarding::{catalog, eligibility, state};

pub(crate) struct Step {
    /// The widget, looked up when the step shows: a sidebar rebuilds its rows.
    pub(crate) target: Rc<dyn Fn() -> Option<gtk::Widget>>,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) position: gtk::PositionType,
    /// Runs when the step shows, such as opening the page of its row.
    pub(crate) enter: Option<Rc<dyn Fn()>>,
}

type Steps = Rc<dyn Fn() -> Vec<Step>>;

type Open = (WalkId, glib::WeakRef<gtk::Widget>, Steps);

fn offer_position(id: WalkId) -> gtk::PositionType {
    match id {
        // The sidebar is on the left of its window, and the icon strip is on the left of the main
        // window.
        WalkId::RoomSettings | WalkId::Settings | WalkId::Requests | WalkId::Home => {
            gtk::PositionType::Right
        }
        WalkId::Conversation => gtk::PositionType::Bottom,
    }
}

thread_local! {
    // The walk that the menu requested before its part was on screen, and when it asked.
    static PENDING: Cell<Option<(WalkId, std::time::Instant)>> = const { Cell::new(None) };
    // Latest on-screen part of each walk. The menu uses it to start the walk of a part that is
    // open.
    static OPEN: RefCell<Vec<Open>> = const { RefCell::new(Vec::new()) };
    static CURRENT: RefCell<Option<gtk::Popover>> = const { RefCell::new(None) };
}

fn on_screen(widget: &gtk::Widget) -> bool {
    widget.is_mapped() && widget.width() > 0
}

/// Part `id` mapped at `anchor`. Call on each map: it runs its walk if the menu asked, else
/// offers it.
pub(crate) fn arrive(
    id: WalkId,
    anchor: &impl IsA<gtk::Widget>,
    steps: impl Fn() -> Vec<Step> + 'static,
) {
    let anchor = anchor.as_ref().clone();
    let steps: Steps = Rc::new(steps);
    OPEN.with(|open| {
        let mut open = open.borrow_mut();
        open.retain(|(other, widget, _)| *other != id && widget.upgrade().is_some());
        open.push((id, anchor.downgrade(), steps.clone()));
    });
    // Don't open a popover while its widget maps or before its first layout. An idle callback can
    // run earlier and read a size of zero.
    crate::support::laid_out::when_laid_out(&anchor, on_screen, move |anchor| {
        let asked = PENDING.with(|pending| {
            let mut slot = pending.get();
            let asked = take_pending(&mut slot, id, std::time::Instant::now());
            pending.set(slot);
            asked
        });
        if asked {
            start(steps());
        } else {
            offer(id, anchor, steps);
        }
    });
}

/// Runs walk `id` now if its part is on screen, and returns true. Otherwise keeps the request
/// until the part arrives and returns false. The caller then opens the part.
pub(crate) fn request(id: WalkId) -> bool {
    let open = OPEN.with(|open| {
        open.borrow()
            .iter()
            .find(|(other, _, _)| *other == id)
            .and_then(|(_, widget, steps)| Some((widget.upgrade()?, steps.clone())))
    });
    if let Some((anchor, steps)) = open.filter(|(anchor, _)| on_screen(anchor)) {
        PENDING.with(|pending| pending.set(None));
        // The request comes from Help. Raise the part's window, or its card waits for focus.
        if let Some(window) = anchor.root().and_downcast::<gtk::Window>() {
            window.present();
        }
        start(steps());
        return true;
    }
    PENDING.with(|pending| pending.set(Some((id, std::time::Instant::now()))));
    false
}

// A failed open can't start the walk later: a request waits only this long for its part.
const REQUEST_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

// Whether the request in `slot` is for walk `id` at `now`. The slot is cleared when the request
// is for `id` or is older than [`REQUEST_WAIT`].
fn take_pending(
    slot: &mut Option<(WalkId, std::time::Instant)>,
    id: WalkId,
    now: std::time::Instant,
) -> bool {
    let Some((asked, at)) = *slot else {
        return false;
    };
    let fresh = now.saturating_duration_since(at) <= REQUEST_WAIT;
    if !fresh || asked == id {
        *slot = None;
    }
    fresh && asked == id
}

/// Drops a request whose part can't open, such as room settings with no conversation.
pub(crate) fn cancel_request() {
    PENDING.with(|pending| pending.set(None));
}

/// Offers walk `id` each time the sidebar `list` maps, over `stack` in `split`. `help` replays it.
pub(crate) fn watch_sidebar(
    id: WalkId,
    list: &gtk::ListBox,
    stack: &adw::ViewStack,
    split: &adw::NavigationSplitView,
    help: &gtk::Button,
) {
    let (weak_stack, weak_split) = (stack.downgrade(), split.downgrade());
    list.connect_map(move |list| {
        let (weak_list, stack, split) = (list.downgrade(), weak_stack.clone(), weak_split.clone());
        arrive(id, list, move || {
            match (weak_list.upgrade(), stack.upgrade(), split.upgrade()) {
                (Some(list), Some(stack), Some(split)) => {
                    sidebar_steps(&list, &stack, &split, catalog::sidebar_pages(id))
                }
                _ => Vec::new(),
            }
        });
    });
    help.set_visible(true);
    let (list, stack, split) = (list.downgrade(), stack.downgrade(), split.downgrade());
    help.connect_clicked(move |_| {
        if let (Some(list), Some(stack), Some(split)) =
            (list.upgrade(), stack.upgrade(), split.upgrade())
        {
            replay_sidebar(id, &list, &stack, &split);
        }
    });
}

// How long a collapsed window takes to show its sidebar again, before the rows have a position.
const COLLAPSE_SETTLE: std::time::Duration = std::time::Duration::from_millis(120);

// Whether the sidebar must return before its walk can run. A collapsed window shows it or a page.
fn sidebar_hidden(collapsed: bool, shows_content: bool) -> bool {
    collapsed && shows_content
}

// Runs walk `id` again from the "?" button. The user asked and the offer is marked answered.
fn replay_sidebar(
    id: WalkId,
    list: &gtk::ListBox,
    stack: &adw::ViewStack,
    split: &adw::NavigationSplitView,
) {
    mark_walk_seen(id);
    if !sidebar_hidden(split.is_collapsed(), split.shows_content()) {
        start(sidebar_steps(
            list,
            stack,
            split,
            catalog::sidebar_pages(id),
        ));
        return;
    }
    split.set_show_content(false);
    let (list, stack, split) = (list.downgrade(), stack.downgrade(), split.downgrade());
    glib::timeout_add_local_once(COLLAPSE_SETTLE, move || {
        if let (Some(list), Some(stack), Some(split)) =
            (list.upgrade(), stack.upgrade(), split.upgrade())
        {
            start(sidebar_steps(
                &list,
                &stack,
                &split,
                catalog::sidebar_pages(id),
            ));
        }
    });
}

fn mark_walk_seen(id: WalkId) {
    let seen = state::decode_seen(&crate::settings::walks_seen());
    if let Some(next) = crate::onboarding::state::mark(&seen, id.as_key()) {
        crate::settings::set_walks_seen(&state::encode_seen(&next));
    }
}

fn offer(id: WalkId, anchor: &gtk::Widget, steps: Steps) {
    let seen = state::decode_seen(&crate::settings::walks_seen());
    if !should_offer(id, &seen, crate::onboarding::running()) {
        return;
    }
    let card = card::build(&CardSpec {
        title: catalog::walk_title(id),
        body: catalog::walk_offer(id),
        progress: None,
        dismiss: Some(gettextrs::gettext("Not Now")),
        back: false,
        forward: gettextrs::gettext("Show Me"),
        action: None,
    });
    if let Some(dismiss) = card.dismiss.as_ref() {
        dismiss.connect_clicked(move |_| {
            mark_walk_seen(id);
            finish();
        });
    }
    card.forward.connect_clicked(move |_| {
        mark_walk_seen(id);
        finish();
        start(steps());
    });
    show(&card, anchor, offer_position(id));
}

// The card goes away with its widget, and the walk ends with it.
fn show(card: &card::Card, target: &gtk::Widget, position: gtk::PositionType) {
    card::attach(card, target, position);
    card.popover.popup();
    crate::onboarding::set_running(Some(state::Surface::Walk));
    let popover = card.popover.downgrade();
    let handler = Rc::new(Cell::new(None));
    let on_unmap = handler.clone();
    handler.set(Some(target.connect_unmap(move |target| {
        if let Some(id) = on_unmap.take() {
            target.disconnect(id);
        }
        let current = CURRENT.with(|current| current.borrow().clone());
        if current.is_some() && current == popover.upgrade() {
            finish();
        }
    })));
    let weak_target = target.downgrade();
    card.popover.connect_destroy(move |_| {
        if let (Some(target), Some(id)) = (weak_target.upgrade(), handler.take()) {
            target.disconnect(id);
        }
    });
    CURRENT.with(|current| current.replace(Some(card.popover.clone())));
}

fn close_card() {
    if let Some(popover) = CURRENT.with(RefCell::take) {
        card::release(&popover);
    }
}

fn finish() {
    close_card();
    if crate::onboarding::running() == Some(state::Surface::Walk) {
        crate::onboarding::set_running(None);
    }
}

fn start(steps: Vec<Step>) {
    if steps.is_empty() {
        return;
    }
    close_card();
    Rc::new(Walk { steps }).show_from(0);
}

struct Walk {
    steps: Vec<Step>,
}

impl Walk {
    fn on_screen(&self) -> Vec<bool> {
        self.steps
            .iter()
            .map(|step| (step.target)().is_some_and(|widget| on_screen(&widget)))
            .collect()
    }

    fn show_from(self: &Rc<Self>, from: usize) {
        close_card();
        let flags = self.on_screen();
        let Some(index) = next_on_screen(&flags, from) else {
            finish();
            return;
        };
        let step = &self.steps[index];
        if let Some(enter) = step.enter.as_ref() {
            enter();
        }
        let Some(target) = (step.target)() else {
            finish();
            return;
        };
        let (position, total) = eligibility::progress(&flags, index);
        let back = eligibility::retreat(&flags, index);
        let last = next_on_screen(&flags, index + 1).is_none();
        let card = card::build(&CardSpec {
            title: step.title.clone(),
            body: step.body.clone(),
            progress: (total > 1).then(|| card::progress_label(position, total)),
            dismiss: Some(gettextrs::gettext("Skip")),
            back: back.is_some(),
            forward: if last {
                gettextrs::gettext("Done")
            } else {
                gettextrs::gettext("Next")
            },
            action: None,
        });
        if let Some(dismiss) = card.dismiss.as_ref() {
            dismiss.connect_clicked(|_| finish());
        }
        if let (Some(button), Some(previous)) = (card.back.as_ref(), back) {
            let walk = Rc::clone(self);
            button.connect_clicked(move |_| walk.show_from(previous));
        }
        let walk = Rc::clone(self);
        card.forward
            .connect_clicked(move |_| walk.show_from(index + 1));
        show(&card, &target, step.position);
    }
}

// One step per page in `pages`, found by icon and in the same order. Each step points at the
// page's row and opens the page, except in a collapsed window, where the row goes away.
fn sidebar_steps(
    list: &gtk::ListBox,
    stack: &adw::ViewStack,
    split: &adw::NavigationSplitView,
    pages: Vec<(&'static str, String, String)>,
) -> Vec<Step> {
    pages
        .into_iter()
        .map(|(icon, title, body)| {
            let row = {
                let (list, stack) = (list.downgrade(), stack.downgrade());
                Rc::new(move || -> Option<gtk::ListBoxRow> {
                    let (list, stack) = (list.upgrade()?, stack.upgrade()?);
                    let index = crate::dialogs::sidebar_window::visible_pages(&stack)
                        .iter()
                        .position(|page| page.icon_name().as_deref() == Some(icon))?;
                    list.row_at_index(i32::try_from(index).ok()?)
                })
            };
            let target = {
                let row = row.clone();
                Rc::new(move || row().map(Cast::upcast)) as Rc<dyn Fn() -> Option<gtk::Widget>>
            };
            let (list, split) = (list.downgrade(), split.downgrade());
            let enter = Rc::new(move || {
                let (Some(list), Some(split)) = (list.upgrade(), split.upgrade()) else {
                    return;
                };
                if !split.is_collapsed() {
                    list.select_row(row().as_ref());
                }
            }) as Rc<dyn Fn()>;
            Step {
                target,
                title,
                body,
                position: gtk::PositionType::Right,
                enter: Some(enter),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn request_waits_for_its_part() {
        skip_without_gtk!();
        PENDING.with(|pending| pending.set(None));
        assert!(!request(WalkId::Requests), "nothing to walk");
        let held = || PENDING.with(Cell::get).map(|(id, _)| id);
        assert_eq!(held(), Some(WalkId::Requests));
        let anchor = gtk::Button::new();
        arrive(WalkId::Requests, &anchor, Vec::new);
        assert_eq!(held(), Some(WalkId::Requests));
        PENDING.with(|pending| pending.set(None));
    }

    #[test]
    fn old_request_is_dropped() {
        let t0 = std::time::Instant::now();
        let mut slot = Some((WalkId::Requests, t0));
        assert!(take_pending(
            &mut slot,
            WalkId::Requests,
            t0 + std::time::Duration::from_secs(1)
        ));
        assert!(slot.is_none());
        let mut old = Some((WalkId::Requests, t0));
        assert!(!take_pending(
            &mut old,
            WalkId::Requests,
            t0 + std::time::Duration::from_secs(10)
        ));
        assert!(old.is_none());
        let mut other = Some((WalkId::Requests, t0));
        assert!(!take_pending(&mut other, WalkId::Conversation, t0));
        assert!(other.is_some(), "other part waits");
    }

    #[gtk::test]
    fn latest_part_is_recorded() {
        skip_without_gtk!();
        let (first, second) = (gtk::Button::new(), gtk::Button::new());
        arrive(WalkId::Conversation, &first, Vec::new);
        arrive(WalkId::Conversation, &second, Vec::new);
        let on_record: Vec<gtk::Widget> = OPEN.with(|open| {
            open.borrow()
                .iter()
                .filter(|(id, _, _)| *id == WalkId::Conversation)
                .filter_map(|(_, widget, _)| widget.upgrade())
                .collect()
        });
        assert_eq!(on_record, vec![second.upcast::<gtk::Widget>()]);
    }

    #[test]
    fn sidebar_hidden_collapsed_on_page() {
        assert!(sidebar_hidden(true, true));
        assert!(!sidebar_hidden(true, false), "the sidebar shows already");
        assert!(!sidebar_hidden(false, true), "wide shows both");
        assert!(!sidebar_hidden(false, false));
    }

    #[gtk::test]
    fn watched_sidebar_shows_help_button() {
        skip_without_gtk!();
        let shell = crate::dialogs::sidebar_window::build("Test");
        // Read the property. `is_visible` checks every ancestor, up to a window that isn't on
        // screen.
        let shown = |shell: &crate::dialogs::sidebar_window::SidebarWindow| {
            shell.walk_button.property::<bool>("visible")
        };
        assert!(!shown(&shell), "no ? without walk");
        watch_sidebar(
            WalkId::Requests,
            &shell.sidebar_list,
            &shell.stack,
            &shell.split,
            &shell.walk_button,
        );
        assert!(shown(&shell));
        shell.window.destroy();
    }

    // Rows are found by icon, which doesn't change with the language.
    #[gtk::test]
    fn sidebar_step_finds_page_row() {
        skip_without_gtk!();
        let shell = crate::dialogs::sidebar_window::build("Test");
        shell.add_page(&gtk::Label::new(None), "One", "avatar-default-symbolic");
        shell.add_page(&gtk::Label::new(None), "Two", "help-about-symbolic");
        shell.refresh_sidebar();
        let steps = sidebar_steps(
            &shell.sidebar_list,
            &shell.stack,
            &shell.split,
            vec![
                (
                    "help-about-symbolic",
                    "Two".into(),
                    "The second page.".into(),
                ),
                ("no-such-icon", "None".into(), "No page.".into()),
            ],
        );
        let second = shell
            .sidebar_list
            .row_at_index(1)
            .map(Cast::upcast::<gtk::Widget>);
        assert_eq!((steps[0].target)(), second);
        assert!((steps[1].target)().is_none(), "absent page, no row");
        shell.window.destroy();
    }
}
