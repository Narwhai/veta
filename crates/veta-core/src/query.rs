//! Saved views over the library: a filter, sorts and an optional grouping. With none of them a
//! view is every item in library order. Carried over from Peri, whose design follows Obsidian's
//! Bases; here a view lists one or more item types, and properties are looked up in the catalog.

mod filter;
mod view;

pub use filter::{Condition, Conjunction, Group, Node, Operator};
pub use view::{Direction, Evaluated, GroupBy, Layout, Section, Sort, View, ViewId, evaluate};
