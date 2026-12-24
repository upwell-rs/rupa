//! A sort key: resolving one against a query's tables, and the conditions
//! on a position by it.

use super::codec::{Fnv, type_code};
use super::{CursorError, SourceKeys};
use crate::column::StorageKind;
use crate::ir::{
    Aggregate, AggregateFn, BinOp, ColumnRef, Direction, ExprNode, FromClause, JoinKind, SourceId,
    UnOp,
};
use crate::value::{SqlType, Value};

/// A sort key, read from the rows by position.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Key {
    /// The column, or over groups the field's expression. Cloned into each
    /// condition on a position: an aggregate's is boxed, a column's isn't.
    pub(super) expr: ExprNode,
    /// The column's or field's name, for messages.
    pub(super) name: &'static str,
    pub(super) position: usize,
    pub(super) ty: SqlType,
    pub(super) nullable: bool,
    pub(super) direction: Direction,
}

impl Key {
    /// Rows strictly after `value` on this key, with PostgreSQL's `NULL`
    /// order; `None` when there are none (after a `NULL` ascending).
    pub(super) fn after(&self, value: Value) -> Option<ExprNode> {
        let column = || Box::new(self.expr.clone());
        let is_null = |op| ExprNode::Unary(op, column());

        match (self.direction, value.is_null()) {
            (Direction::Asc, true) => None,
            (Direction::Desc, true) => Some(is_null(UnOp::IsNotNull)),
            (Direction::Asc, false) => {
                let greater =
                    ExprNode::Binary(BinOp::Gt, column(), Box::new(ExprNode::Value(value)));

                Some(if self.nullable {
                    or(greater, is_null(UnOp::IsNull))
                } else {
                    greater
                })
            }
            (Direction::Desc, false) => Some(ExprNode::Binary(
                BinOp::Lt,
                column(),
                Box::new(ExprNode::Value(value)),
            )),
        }
    }

    /// Rows that tie with `value` on this key.
    pub(super) fn tie(&self, value: Value) -> ExprNode {
        let column = Box::new(self.expr.clone());

        if value.is_null() {
            ExprNode::Unary(UnOp::IsNull, column)
        } else {
            ExprNode::Binary(BinOp::Eq, column, Box::new(ExprNode::Value(value)))
        }
    }
}

pub(super) fn or(l: ExprNode, r: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::Or, Box::new(l), Box::new(r))
}

pub(super) fn and(l: ExprNode, r: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::And, Box::new(l), Box::new(r))
}

/// Where a sort key is read and how: its projection index, type, type code
/// and nullability.
pub(super) struct KeySpot {
    pub(super) position: usize,
    pub(super) ty: SqlType,
    pub(super) code: u8,
    pub(super) nullable: bool,
}

/// The sort key `column`, at `position`, of a source's columns; projected
/// after the rest when the projection lacks it.
pub(super) fn source_key(
    projection: &mut Vec<ExprNode>,
    from: &FromClause,
    sources: &[SourceKeys],
    column: &ColumnRef,
    position: usize,
    hash: &mut Fnv,
) -> Result<(KeySpot, &'static str), CursorError> {
    let meta = sources
        .get(usize::from(column.source.0))
        .and_then(|source| source.columns.iter().find(|c| c.name == column.name))
        .ok_or(CursorError::NotAColumn { position })?;
    let code = match meta.kind {
        StorageKind::Scalar => type_code(meta.sql_type)?,
        StorageKind::Json => return Err(CursorError::JsonKey),
    };

    let projected = projection.iter().position(
        |p| matches!(p, ExprNode::Column(c) if c.source == column.source && c.name == column.name),
    );
    let index = match projected {
        Some(index) => index,
        None => {
            projection.push(ExprNode::Column(*column));
            projection.len() - 1
        }
    };

    if matches!(from, FromClause::Join { .. }) {
        hash.write(&column.source.0.to_le_bytes());
    }

    let spot = KeySpot {
        position: index,
        ty: meta.sql_type,
        code,
        nullable: meta.nullable || outer(from, column.source),
    };

    Ok((spot, meta.name))
}

/// The sort key `aggregate`, at `position`, of a grouped select: one its
/// projection reads. Named by its function; its argument's column goes in
/// the hash.
pub(super) fn aggregate_key(
    projection: &[ExprNode],
    aggregate: &Aggregate,
    position: usize,
    hash: &mut Fnv,
) -> Result<(KeySpot, &'static str), CursorError> {
    let index = projection
        .iter()
        .position(|p| matches!(p, ExprNode::Aggregate(a) if **a == *aggregate))
        .ok_or(CursorError::NotAColumn { position })?;
    let code = type_code(aggregate.ty)?;

    if let Some(ExprNode::Column(column)) = aggregate.arg.expr() {
        hash.write(&column.source.0.to_le_bytes());
        hash.write(column.name.as_bytes());
    }

    let spot = KeySpot {
        position: index,
        ty: aggregate.ty,
        code,
        nullable: aggregate.function != AggregateFn::Count,
    };

    Ok((spot, aggregate.function.name()))
}

/// Hashes the tables `from` reads and how they are joined. A select of one
/// table hashes as before joins could be paged, so its cursors stay valid.
pub(super) fn shape(from: &FromClause) -> Fnv {
    let mut hash = Fnv::new();
    let (base, joins) = match from {
        FromClause::Table(table) => (table, &[][..]),
        FromClause::Join { base, joins } => (base, &joins[..]),
    };

    hash.write(base.schema.unwrap_or_default().as_bytes());
    hash.write(&[0]);
    hash.write(base.name.as_bytes());
    for join in joins {
        hash.write(&[1, join.kind as u8]);
        hash.write(join.table.schema.unwrap_or_default().as_bytes());
        hash.write(&[0]);
        hash.write(join.table.name.as_bytes());
    }

    hash
}

/// Whether source `source` of `from` is left-joined, its columns `NULL`
/// where nothing matched.
fn outer(from: &FromClause, source: SourceId) -> bool {
    match from {
        FromClause::Table(_) => false,
        FromClause::Join { joins, .. } => usize::from(source.0)
            .checked_sub(1)
            .and_then(|n| joins.get(n))
            .is_some_and(|join| join.kind == JoinKind::Left),
    }
}
