mod consent;
mod flow;
#[cfg(feature = "web-embed")]
mod widget;

pub(crate) use flow::{find_manager, manage};
#[cfg(feature = "web-embed")]
pub(crate) use widget::open_with_token;
