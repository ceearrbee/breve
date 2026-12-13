//! Matrix widgets are web pages attached to a room as state or kept in `m.widgets` account data.
//! The code writes `io.element.widgets.layout` only with the required power level.

mod account;
pub(super) mod cache;
mod kind;
mod layout;
pub(super) mod lock;
mod parse;
pub(super) mod state;
mod url;
#[cfg(any(test, feature = "web-embed"))]
mod watch;

pub(crate) use account::{
    is_sticker_picker, load_account_widgets, remove_account_widget, save_account_widget,
    AccountWidget,
};
pub(crate) use layout::{can_edit_layout, set_pinned, Layout};
pub(crate) use parse::RoomWidget;
pub(crate) use state::{
    can_manage_widgets, load_room_layout, load_room_widgets, remove_widget, save_widget,
};
pub(crate) use url::{
    normalize_url, placeholders_in, template_url, TemplateFields, Tier, UrlProblem,
};
#[cfg(feature = "web-embed")]
pub(crate) use watch::watch_widget_state;
