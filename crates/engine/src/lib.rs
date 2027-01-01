//! Reads the names of every file on a drive into memory and searches them.

mod fold;
mod folder;
mod index;
mod journal;
mod kind;
mod rules;
mod saved;
mod scan;
mod search;
mod update;

pub use index::{Id, Index};
pub use kind::Kind;
pub use rules::{Place, Rule};
pub use scan::scan;
pub use search::{Query, Sort, highlights};
pub use update::{Changes, LostTrack};
