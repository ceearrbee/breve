//! Most-recently-used room list (MRU) and fuzzy matcher. Both are GTK-free and feed the quick
//! switcher and the recents order of the roster.

mod fuzzy;
mod mru;

pub(crate) use fuzzy::rank;
pub(crate) use mru::MruList;
