// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The review workflow for the strings of the application, as a library. The `breve-strings`
//! command and the string editor both use it.

pub mod annotate;
pub mod apply;
pub use ste::canonical;
pub mod changelog;
pub mod checks;
pub mod context;
pub mod draft;
pub mod help;
pub mod matcher;
pub mod order;
pub mod po;
pub mod prune;
pub mod replace;
pub mod review;
pub mod reviewed;
mod scan;
pub mod similar;
pub mod site;
pub mod wording;
pub mod write;
mod xml;
