//! Typed statement builders. Each produces a dialect-free [`Query<R>`](crate::query::Query); no IO.

mod delete;
mod excluded;
mod filters;
mod group;
mod insert;
mod paging;
mod raw;
mod select;
#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
mod update;
mod upsert;
mod value;

use crate::ir::ExprNode;
use crate::value::Value;

pub use delete::{DeleteBuilder, delete};
pub use excluded::{ExcludedJson, ExcludedKind, excluded};
pub(crate) use filters::{and_filter, columns_equal, id_filter, keyed_filter, slot_filter, slots};
pub(crate) use group::{counting, single};
pub use insert::{InsertBuilder, InsertRows, insert};
pub(crate) use paging::{cursor_page, paged};
pub use raw::{RawBuilder, raw};
#[doc(hidden)]
pub use select::get_slots;
pub use select::{SelectBuilder, get, select};
pub use update::{Fresh, Started, UpdateBuilder, update};
pub use upsert::{Assignment, ColumnSet, IntoAssignments, OnConflictBuilder, Upsert};
#[doc(hidden)]
pub use upsert::{UpsertEntity, upsert_entity};
pub use value::{InsertValue, IntoInsertable, IntoUpdatable, UpdateValue};
#[doc(hidden)]
pub use value::{insert_all_nested, insert_nested, update_all_nested, update_nested};

/// SQL LIMIT/OFFSET are signed 64-bit; anything larger means "no bound".
pub(crate) fn count_param(n: u64) -> ExprNode {
    ExprNode::Value(Value::I64(i64::try_from(n).unwrap_or(i64::MAX)))
}
