//! Typed statement builders. Each produces a dialect-free [`Query<R>`](crate::query::Query); no IO.

mod delete;
mod excluded;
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

use crate::column::ColumnMeta;
use crate::entity::{Entity, Relation};
use crate::ir::{BinOp, ColumnRef, ExprNode, Slot};
use crate::key::{IdArg, KeyError, key_values};
use crate::value::Value;

pub use delete::{DeleteBuilder, delete};
pub use excluded::{ExcludedJson, ExcludedKind, excluded};
pub(crate) use group::{counting, single};
pub use insert::{InsertBuilder, InsertRows, insert};
pub(crate) use paging::{cursor_page, paged};
pub use raw::{RawBuilder, raw};
#[doc(hidden)]
pub use select::get_slots;
pub use select::{SelectBuilder, get, select};
pub use update::{UpdateBuilder, update};
pub use upsert::{Assignment, ColumnSet, IntoAssignments, OnConflictBuilder, Upsert};
#[doc(hidden)]
pub use upsert::{UpsertEntity, upsert_entity};
pub use value::{InsertValue, UpdateValue};
#[doc(hidden)]
pub use value::{insert_all_nested, insert_nested, update_nested};

/// ANDs `cond` onto `filter`. An empty [filter](crate::filter)'s `TRUE`
/// adds nothing.
pub(crate) fn and_filter(filter: &mut Option<ExprNode>, cond: ExprNode) {
    if crate::filter::is_always(&cond) {
        return;
    }

    *filter = Some(match filter.take() {
        None => cond,
        Some(prev) => ExprNode::Binary(BinOp::And, Box::new(prev), Box::new(cond)),
    });
}

/// SQL LIMIT/OFFSET are signed 64-bit; anything larger means "no bound".
pub(crate) fn count_param(n: u64) -> ExprNode {
    ExprNode::Value(Value::I64(i64::try_from(n).unwrap_or(i64::MAX)))
}

/// `id_col_1 = $1 AND id_col_2 = $2 ...`
pub(crate) fn key_filter(columns: &[&'static str], values: Vec<Value>) -> ExprNode {
    debug_assert_eq!(
        columns.len(),
        values.len(),
        "key arity must match ID_COLUMNS"
    );

    columns_equal(columns, &[], values.into_iter().map(ExprNode::Value))
}

/// [`key_filter`] over `E`'s id columns with slot `first + n` for id
/// column `n`: a statement by id built once, whose call binds the key. A
/// slot has no value to tell its type by, so each column carries its own.
pub(crate) fn slot_filter<E: Relation>(first: usize) -> ExprNode {
    columns_equal(E::ID_COLUMNS, E::COLUMNS, slots(first, E::ID_COLUMNS.len()))
}

/// Slots `first..first + count`, where a statement built once takes a
/// call's values.
pub(crate) fn slots(first: usize, count: usize) -> impl Iterator<Item = ExprNode> {
    (first..first + count).map(|n| {
        let n = u16::try_from(n).expect("a statement binds fewer than 65536 values");

        ExprNode::Param(Slot(n))
    })
}

/// Each of `columns` equal to its node, ANDed. A column found in `metas`
/// compares as its type.
pub(crate) fn columns_equal(
    columns: &[&'static str],
    metas: &[ColumnMeta],
    nodes: impl Iterator<Item = ExprNode>,
) -> ExprNode {
    columns
        .iter()
        .zip(nodes)
        .map(|(c, node)| {
            let column = ExprNode::Column(ColumnRef::new(c));
            let column = match metas.iter().find(|meta| meta.name == *c) {
                Some(meta) => ExprNode::of_type(column, meta.sql_type),
                None => column,
            };

            ExprNode::Binary(BinOp::Eq, Box::new(column), Box::new(node))
        })
        .reduce(|a, b| ExprNode::Binary(BinOp::And, Box::new(a), Box::new(b)))
        .expect("an entity has at least one id column")
}

/// The filter matching the row of `E` that `key` identifies. A key that
/// identifies none filters on `FALSE`, so even a statement run without its
/// query's check matches no row; the error goes onto the query.
pub(crate) fn id_filter<E: Entity, K: IdArg<E::Id> + ?Sized>(
    key: &K,
) -> (ExprNode, Option<KeyError>) {
    keyed_filter(E::ID_COLUMNS, key_values(key, E::ID_COLUMNS.len()))
}

/// [`id_filter`] of the key values written for `columns`, or of why they
/// identify no row.
pub(crate) fn keyed_filter(
    columns: &[&'static str],
    values: Result<Vec<Value>, KeyError>,
) -> (ExprNode, Option<KeyError>) {
    match values {
        Ok(values) => (key_filter(columns, values), None),
        Err(error) => (ExprNode::Value(Value::Bool(false)), Some(error)),
    }
}
