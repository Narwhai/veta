//! Veta's library, with no user interface: folders scanned into items, their properties, and
//! views over them. See `docs/design.md` for how it fits together and why.

pub mod extract;
pub mod item;
mod library;
pub mod online;
pub mod property;
pub mod query;
pub mod scan;
pub mod value;

pub use library::{
    Artwork, Before, COLORS, Change, Error, KindPlan, Library, Marked, Merged, PARTS, Report, Result, Root, RootId,
    has_status,
};
pub use online::name_key;
