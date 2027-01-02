//! Reads the names of every file on a drive into memory and searches them.

mod fold;
mod index;
mod kind;
mod scan;
mod search;

pub use index::{Id, Index};
pub use kind::Kind;
pub use scan::scan;
pub use search::{Query, Sort, highlights};
