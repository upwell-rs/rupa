//! Typed statement builders. Each produces a dialect-free [`Query<R>`](crate::query::Query); no IO.

mod delete;
mod group;
mod insert;
mod paging;
mod raw;
mod select;
mod update;
mod upsert;

use crate::entity::Entity;
use crate::ir::{BinOp, ColumnRef, ExprNode};
use crate::key::{IdArg, KeyError, key_values};
use crate::value::Value;

pub use delete::{DeleteBuilder, delete};
pub(crate) use group::{counting, single};
pub use insert::{InsertBuilder, InsertRows, insert};
pub(crate) use paging::{cursor_page, paged};
pub use raw::{RawBuilder, raw};
pub use select::{SelectBuilder, get, select};
pub use update::{UpdateBuilder, update};
pub use upsert::{Assignment, ColumnSet, IntoAssignments, OnConflictBuilder, Upsert, excluded};
#[doc(hidden)]
pub use upsert::{UpsertEntity, upsert_entity};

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
    ExprNode::Param(Value::I64(i64::try_from(n).unwrap_or(i64::MAX)))
}

/// `id_col_1 = $1 AND id_col_2 = $2 ...`
pub(crate) fn key_filter(columns: &[&'static str], values: Vec<Value>) -> ExprNode {
    debug_assert_eq!(
        columns.len(),
        values.len(),
        "key arity must match ID_COLUMNS"
    );
    columns
        .iter()
        .zip(values)
        .map(|(c, v)| {
            ExprNode::Binary(
                BinOp::Eq,
                Box::new(ExprNode::Column(ColumnRef::new(c))),
                Box::new(ExprNode::Param(v)),
            )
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
    match key_values(key, E::ID_COLUMNS.len()) {
        Ok(values) => (key_filter(E::ID_COLUMNS, values), None),
        Err(error) => (ExprNode::Param(Value::Bool(false)), Some(error)),
    }
}
